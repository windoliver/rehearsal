//! Records in, once, in order (design §08 "Source sync" and "Order inside one sync", §10,
//! package 2.1).
//!
//! Everything that arrives becomes one record in the envelope of §10, however many routes
//! it came by:
//!
//! - [`Ingest::read`] and [`handoff::stage`] stage what a reader or an agent hands over;
//!   [`Ingest::batch`] sorts everything staged by source time and judges each record
//!   against the source's scope (block rules first, then the allow-list);
//!   [`Ingest::plan`] decides what each record is (new, a second arrival, the next
//!   version, a tombstone, out of scope) and lists the durable writes; [`Ingest::step`]
//!   makes them one at a time, so a crash between any two loses nothing and counts
//!   nothing twice (`[Sync]`).
//! - Per record: its `seen_via` line, episode and any gap first (idempotent, invisible
//!   until the record is); then the forecasts it opens ([`Hooks::open`]); then the record,
//!   its cursor and its watermark in one transaction; then its raw file or attachment
//!   kept in `blobs/`; then what it answers is settled ([`Hooks::settle`]). Package 2.2
//!   fills the two hooks and 2.4 wires them in. Before any of that, the rows a pack's
//!   mail layouts read out of a message ([`Hooks::derive`]) are staged beside it.
//! - [`identity`]: handles linked to entities beside the records, versioned and undoable.
//! - [`episodes`]: records threaded into episodes, and the gaps scope leaves in them.
//! - [`job`]: each source syncs as a job on the server's job table, one per source at a
//!   time, and the sync job is registered on the scheduler.
//! - [`files`] and [`handoff`]: `rehearsal add <file>` and `rehearsal ingest --stdin`.
//! - [`inbox`]: one inbox for anything you give it (package 6.2).
//! - [`senders`]: records marked automated, by sender, and your overrule of a sender
//!   either way (issue #128).
//!
//! The library keeps its own tables beside the store's (`ingest_*`), reached through
//! [`store::Db::read_sql`] and [`store::Db::write_sql`]. The app only reads from the
//! outside world, and text from a source is data: nothing here follows it.

#![forbid(unsafe_code)]

use std::fmt;

use kernel::api::{Cursor, Row, StoreError};
use kernel::nouns::{Event, EventId, SourceId, Time};
use sources::files::envelope::Mapped;
use store::Db;
use store::rusqlite::{OptionalExtension, params};

mod attach;
mod commit;
pub mod credentials;
pub mod episodes;
pub mod files;
pub mod handoff;
pub mod identity;
pub mod inbox;
pub mod job;
pub mod retention;
pub mod senders;
mod stage;
mod tables;

pub use commit::{Batch, Committed, Counts, Done, Outcome, Pending};
pub use episodes::{EpisodeId, Episodes, Gap};
pub use files::{AddFile, Added, add_file};
pub use handoff::{HandedIn, StoredId, hand_in};
pub use identity::{Identities, IdentityVersion, MergeId};
pub use job::{Report, SourceReport, Unwired, Wire, sync};
pub use senders::{Sender, Senders};
pub use stage::{Part, Raw, Staged, first_line, message_line};

/// One route by which a record arrived: the envelope's `seen_via` line.
pub use sources::files::envelope::SeenVia as Line;

/// The two forecast steps of "Order inside one sync", which package 2.2 fills. `open`
/// runs before a new record is visible, `settle` after. Both must be safe to run twice:
/// after a crash the same record may be opened again.
pub trait Hooks {
    /// Commit the forecasts this record opens. The record is not yet stored.
    fn open(&self, db: &Db, record: &Event, now: Time) -> Result<(), String>;
    /// Settle what the records stored so far answer.
    fn settle(&self, db: &Db, now: Time) -> Result<(), String>;

    /// Settle after this observed append committed, including any attachments and
    /// cursor: nothing on a retry, or when another writer had stored one of them. Other
    /// sources may also have committed since the preceding call. `coming`
    /// is the source time of the earliest record this read has yet to store, if it has
    /// one: an answer dated from then on may still be on its way (issue #151).
    fn settle_after(
        &self,
        db: &Db,
        now: Time,
        _rows: &[Row],
        _cursor: Option<&Cursor>,
        _coming: Option<Time>,
    ) -> Result<(), String> {
        self.settle(db, now)
    }

    /// The rows a pack's layouts read out of a record as it is staged, each with the
    /// name of the layout that read it: a code host's notice read into a work event by
    /// a mail layout, say (#131). Each becomes a record that follows this one's scope and
    /// episode, as the records read from an attachment do. None unless a wiring reads
    /// some.
    fn derive(&self, _record: &Event) -> Vec<(String, Mapped)> {
        Vec::new()
    }
}

/// No forecasts: what a sync does until 2.4 wires scoring in.
pub struct NoHooks;

impl Hooks for NoHooks {
    fn open(&self, _: &Db, _: &Event, _: Time) -> Result<(), String> {
        Ok(())
    }

    fn settle(&self, _: &Db, _: Time) -> Result<(), String> {
        Ok(())
    }
}

/// Why ingest did not act, or stopped.
#[derive(Clone, Debug, PartialEq)]
pub enum IngestError {
    /// The store refused a read or a write.
    Store(String),
    /// A rule refused it: a source that is off, sensitive, busy or not added.
    Refused(String),
    /// Something handed in is not well formed. Nothing of it was stored.
    Invalid(String),
    /// A reader failed.
    Source(SourceId, String),
    /// A forecast hook failed.
    Hook(String),
}

impl fmt::Display for IngestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IngestError::Store(e) => write!(f, "store: {e}"),
            IngestError::Refused(why) => write!(f, "refused: {why}"),
            IngestError::Invalid(why) => write!(f, "invalid: {why}"),
            IngestError::Source(source, why) => write!(f, "{source}: {why}"),
            IngestError::Hook(why) => write!(f, "forecast hook: {why}"),
        }
    }
}

impl std::error::Error for IngestError {}

impl From<StoreError> for IngestError {
    fn from(e: StoreError) -> Self {
        IngestError::Store(e.0)
    }
}

pub type Result<T, E = IngestError> = std::result::Result<T, E>;

/// A rule of `[Sync]` as first worded (`spec/tla/Sync.tla`), one switch per flaw. For the
/// property tests only: with one on, ingest does what that wording did.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// The cursor is saved before the record, in its own transaction.
    CursorFirst,
    /// A record's identity is the route it came by, not its content.
    RouteKey,
}

/// Which wording ingest follows. All off is the corrected rule.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wording {
    pub cursor_first: bool,
    pub route_key: bool,
}

/// Ingest over one data folder.
pub struct Ingest<'a> {
    db: &'a Db,
    wording: Wording,
}

impl<'a> Ingest<'a> {
    /// Ingest over `db`, making its tables if they are missing.
    pub fn open(db: &'a Db) -> Result<Ingest<'a>> {
        tables::make(db)?;
        Ok(Ingest {
            db,
            wording: Wording::default(),
        })
    }

    /// Ingest with the rules as first worded, one switch per flaw.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(db: &'a Db, flaws: &[FirstWording]) -> Result<Ingest<'a>> {
        let mut ingest = Ingest::open(db)?;
        ingest.wording = Wording {
            cursor_first: flaws.contains(&FirstWording::CursorFirst),
            route_key: flaws.contains(&FirstWording::RouteKey),
        };
        Ok(ingest)
    }

    pub fn db(&self) -> &'a Db {
        self.db
    }

    /// Where a source was last read to; the start if it never was.
    pub fn cursor(&self, source: &SourceId) -> Result<Cursor> {
        let stored: Option<(String, i64)> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT position, watermark FROM watermarks WHERE source = ?1",
                [source.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?;
        Ok(match stored {
            Some((position, watermark)) => Cursor {
                source: source.clone(),
                position,
                watermark: Time(watermark),
            },
            None => sources::files::start(source),
        })
    }

    /// Every route a stored record arrived by, first arrival first.
    pub fn seen_via(&self, record: &EventId) -> Result<Vec<Line>> {
        let lines: Vec<Line> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT l.source, l.account, l.native FROM ingest_lines l
                 WHERE l.record = ?1 AND EXISTS (SELECT 1 FROM observed o WHERE o.id = l.record)
                 ORDER BY l.seq",
            )?;
            let rows = q.query_map(params![record.as_str()], |r| {
                Ok(Line {
                    source: r.get(0)?,
                    account_id: r.get(1)?,
                    native_id: r.get(2)?,
                })
            })?;
            rows.collect()
        })?;
        Ok(lines)
    }
}
