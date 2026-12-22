//! Order inside one sync (design §08): stage everything, sort by source time, then per
//! record: commit the forecasts it opens, make it visible, settle what it answers. One
//! transaction per record, cursor included.
//!
//! [`Ingest::plan`] decides what each staged record is and lists the durable writes;
//! [`Ingest::step`] makes the next one. The writes of one record, in order:
//!
//! 1. `Side`: its `seen_via` lines, its episode, a gap, and the raw item to keep. These
//!    are idempotent and read only through a stored record, so one written before a
//!    crash is invisible until the record is stored on the next run.
//! 2. `Open`: the forecasts it opens ([`Hooks::open`]), before it is visible.
//! 3. `Record`: the record (with the records read from its attachments) and its source's
//!    cursor and watermark, in one transaction.
//! 4. `Keep`: its raw item into `blobs/`, by hash.
//! 5. `Settle`: what it answers ([`Hooks::settle`]). It says how far the batch has got: a
//!    record still to store may hold an answer, so until then there is no silence.
//!
//! A cursor written with a record that is not its source's last in the batch keeps the
//! position the sync started from, so a crash re-reads the batch; its watermark moves to
//! just before the source's next record, since everything earlier is stored.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use kernel::api::{Cursor, LogId, Row, Store};
use kernel::nouns::{Event, EventId, EventType, SourceId, Time, Value};
use kernel::schema::records::EVENT;
use privacy::{Book, Route, Verdict};
use sha2::{Digest, Sha256};
use sources::files::envelope::{hex, id_of};
use store::rusqlite::{OptionalExtension, params};

use crate::episodes::{self, EpisodeId};
use crate::stage::{Part, Raw, Staged, first_line, place_based};
use crate::{Hooks, Ingest, IngestError, Line, Result};

/// What became of one staged record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// A new record.
    Added,
    /// A record already held, by another route: a line was added to its `seen_via`.
    Linked,
    /// Already held by this route: nothing new.
    Unchanged,
    /// An edit at the source: the next version.
    Version,
    /// A delete at the source: a tombstone version.
    Tombstone,
    /// A delete of something never stored: nothing to do.
    Dropped,
    /// Outside the source's allow-list: never stored.
    OutOfScope,
    /// Matched a block rule: never stored.
    Blocked,
}

/// Records by what became of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Counts {
    pub added: usize,
    pub linked: usize,
    pub unchanged: usize,
    pub versions: usize,
    pub tombstones: usize,
    pub dropped: usize,
    pub out_of_scope: usize,
    pub blocked: usize,
}

impl Counts {
    pub(crate) fn count(&mut self, outcome: Outcome) {
        let n = match outcome {
            Outcome::Added => &mut self.added,
            Outcome::Linked => &mut self.linked,
            Outcome::Unchanged => &mut self.unchanged,
            Outcome::Version => &mut self.versions,
            Outcome::Tombstone => &mut self.tombstones,
            Outcome::Dropped => &mut self.dropped,
            Outcome::OutOfScope => &mut self.out_of_scope,
            Outcome::Blocked => &mut self.blocked,
        };
        *n += 1;
    }
}

/// One staged record, planned: where it was staged, and what it became.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    /// The part of the batch, and the record's place in it.
    pub part: usize,
    pub index: usize,
    pub source: SourceId,
    pub line: Line,
    /// The record it is now, or `None` if nothing was stored.
    pub id: Option<EventId>,
    pub outcome: Outcome,
    /// The records read from its attachments.
    pub children: Vec<EventId>,
}

/// What a whole batch did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Committed {
    /// Every staged record, by part and place.
    pub done: Vec<Done>,
    pub counts: BTreeMap<SourceId, Counts>,
}

struct Head {
    source: SourceId,
    start: Cursor,
    end: Option<Cursor>,
}

struct Item {
    part: usize,
    index: usize,
    staged: Staged,
    verdict: Verdict,
}

/// Everything staged in one sync, sorted by source time and judged against each
/// source's scope.
pub struct Batch {
    /// Whether every source permits retention of the original file, even
    /// for a replay with no newly staged records.
    pub(crate) may_keep_archive: bool,
    heads: Vec<Head>,
    items: Vec<Item>,
}

impl Batch {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[derive(Default)]
struct Side {
    lines: Vec<(EventId, Line)>,
    episodes: Vec<(EventId, EpisodeId, &'static str, Time)>,
    gap: Option<(EpisodeId, String, Time)>,
    keeps: Vec<Keep>,
}

impl Side {
    fn is_empty(&self) -> bool {
        self.lines.is_empty()
            && self.episodes.is_empty()
            && self.gap.is_none()
            && self.keeps.is_empty()
    }
}

struct Keep {
    record: EventId,
    source: SourceId,
    hash: String,
    path: Option<PathBuf>,
    bytes: Option<Vec<u8>>,
}

enum Write {
    Side(Side),
    Open(Box<Event>),
    Record {
        rows: Vec<Event>,
        cursor: Option<Cursor>,
    },
    Keep(Vec<EventId>),
    /// The source time of the earliest record still to store after it.
    Settle(Option<Time>),
}

/// The durable writes still to make for one batch, in order.
pub struct Pending {
    writes: VecDeque<Write>,
    committed: Committed,
    /// Hold only the last append across Keep, until its Settle step.
    appended: Option<(Vec<Row>, Option<Cursor>)>,
    /// The time of this batch's last append: later writes are never before it.
    floor: Time,
}

/// Appends to the observed log, one at a time in this process: each is made at its
/// caller's time or the log's last, whichever is later. The store refuses an append
/// before the last one, and a long sync started earlier must not fail because a
/// hand-off of another source was stored meanwhile.
static APPENDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Pending {
    /// How many writes are left.
    pub fn left(&self) -> usize {
        self.writes.len()
    }

    /// What the batch will have done once every write is made.
    pub fn committed(&self) -> &Committed {
        &self.committed
    }
}

/// The latest version of an item at its source.
#[derive(Clone, Debug)]
struct Latest {
    id: EventId,
    version: f64,
    deleted: bool,
    erased: bool,
    kind: EventType,
    /// The route that brought this version in.
    line: Option<Line>,
    /// What it says, for a calendar event.
    said: Option<Said>,
    /// It is a repeating event.
    repeats: bool,
}

impl Latest {
    fn of(e: &Event) -> Latest {
        Latest {
            id: e.id.clone(),
            version: version_of(e),
            deleted: e.deleted,
            erased: e.erased,
            kind: e.kind.clone(),
            line: first_line(e),
            said: Said::of(e),
            repeats: e.fields.contains_key(RULE),
        }
    }

    /// Whether `now`, which came by `line`, is an edit of this version. The route that
    /// brought this version in may change any of it. Another source words the same event
    /// its own way, so from it only a cancellation is. Neither is when it was changed at
    /// its source before this version was: an older export, added late.
    fn edited_by(&self, line: &Line, now: &Said) -> bool {
        let Some(was) = &self.said else {
            return false;
        };
        now.changed >= was.changed
            && (self.line.as_ref() == Some(line) || (now.cancelled && !was.cancelled))
    }
}

/// What a calendar event says. Its content key is only its organiser, start and title, so
/// a meeting cancelled, or its attendees changed, keeps the key it had; this tells the
/// same event read again from one changed at its source.
#[derive(Clone, Debug, PartialEq)]
struct Said {
    /// When it was last changed at its source.
    changed: Time,
    /// Cancelled, or deleted at its source.
    cancelled: bool,
    /// The hash of its fields, without the envelope's own.
    hash: String,
}

/// The envelope's own fields: how a record arrived, not what it says.
const ENVELOPE: [&str; 7] = [
    "version",
    "method",
    "untrusted_content",
    "seen_via",
    "fetched_at",
    "raw_ref",
    "edited_at",
];

impl Said {
    /// `None` for a record of another type: its content key holds what it says.
    fn of(e: &Event) -> Option<Said> {
        if e.kind.as_str() != EVENT {
            return None;
        }
        let fields: BTreeMap<&String, &Value> = e
            .fields
            .iter()
            .filter(|(name, _)| !ENVELOPE.contains(&name.as_str()))
            .collect();
        let edited = Time::parse(text(e, "edited_at")).unwrap_or(e.at);
        Some(Said {
            changed: edited.max(e.at),
            cancelled: e.deleted
                || ["cancelled", "canceled"].contains(&text(e, "status").to_lowercase().as_str()),
            hash: sha256(&serde_json::to_vec(&fields).expect("fields are JSON")),
        })
    }

    /// The key of the version that says this, when the record `held` has its content key:
    /// the same event sent again finds the version it made.
    fn version_key(&self, held: &EventId) -> String {
        serde_json::json!([
            "version",
            held.as_str(),
            self.changed.to_string(),
            self.hash
        ])
        .to_string()
    }
}

/// The field of a repeating event's rule, and the one of a sitting's series.
const RULE: &str = "recurrence";
const SERIES: &str = "series_id";

type LineKey = (String, String, String);

fn line_key(line: &Line) -> LineKey {
    (
        line.source.clone(),
        line.account_id.clone(),
        line.native_id.clone(),
    )
}

/// What the writes planned so far will have stored: the batch sees its own records.
#[derive(Default)]
struct Known {
    keys: HashMap<String, EventId>,
    latest_by_id: HashMap<EventId, Latest>,
    lines: HashSet<(EventId, LineKey)>,
    latest: HashMap<LineKey, EventId>,
    /// Each record a planned version replaces, and that version.
    replaced: HashMap<EventId, EventId>,
    episodes: HashMap<EventId, EpisodeId>,
    files: HashSet<String>,
}

/// What one staged record is, before it is written.
enum Class {
    Added,
    Linked(EventId),
    Unchanged(EventId),
    /// The next version, and the key it is stored under when its content key is held.
    Version(Latest, Option<String>),
    Tombstone(Latest),
    /// A sitting of a repeating event that is held, cancelled before it was held itself.
    Cancelled,
    Dropped,
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// In a restricted export, the evidence for an allowed record is just its
/// own imported envelope. Do not link to the original, even if the importer
/// skipped everything else or the other records were seen on an earlier page.
/// An event read out of the record (#131) has its own evidence the same way.
fn keep_record_only(staged: &mut Staged) -> Result<()> {
    let Raw::File { path, .. } = &staged.raw else {
        return Ok(());
    };
    staged.record.fields.remove("raw_ref");
    let bytes = serde_json::to_vec(&staged.record)
        .map_err(|e| IngestError::Invalid(format!("record evidence: {e}")))?;
    staged.record.fields.insert(
        "raw_ref".into(),
        Value::Text(format!("blob://{}", sha256(&bytes))),
    );
    staged.raw = Raw::Envelope {
        path: path.clone(),
        bytes,
    };
    Ok(())
}

fn version_of(e: &Event) -> f64 {
    e.number("version").unwrap_or(1.0)
}

fn text<'e>(e: &'e Event, field: &str) -> &'e str {
    e.fields
        .get(field)
        .and_then(Value::as_text)
        .unwrap_or_default()
}

impl Ingest<'_> {
    /// Put what was staged into one batch: every record judged against its source's
    /// scope, then sorted by source time. A source that is not added or is off is
    /// refused, and nothing of the batch is written.
    pub fn batch(&self, parts: Vec<Part>) -> Result<Batch> {
        let book = Book::open(self.db)?;
        let mut may_keep_archive = true;
        let mut heads = Vec::new();
        let mut items = Vec::new();
        for (p, part) in parts.into_iter().enumerate() {
            if heads.iter().any(|h: &Head| h.source == part.source) {
                return Err(IngestError::Invalid(format!(
                    "{} appears twice in one batch",
                    part.source
                )));
            }
            let scope = book.get(&part.source)?.ok_or_else(|| {
                IngestError::Refused(format!("there is no source {}; add it first", part.source))
            })?;
            scope
                .may_read(Route::Direct)
                .map_err(IngestError::Refused)?;
            // A file that holds something you had erased is not kept whole: each record that
            // may be read keeps its own evidence, as from a restricted source.
            let keep_archive = scope.may_keep_archive() && !self.holds_erased(&part.staged)?;
            may_keep_archive &= keep_archive;
            for (index, mut staged) in part.staged.into_iter().enumerate() {
                let verdict = if staged.delete {
                    Verdict::Read
                } else {
                    scope.judge(&staged.record)
                };
                if !keep_archive && verdict == Verdict::Read {
                    keep_record_only(&mut staged)?;
                    for child in &mut staged.children {
                        keep_record_only(child)?;
                    }
                }
                items.push(Item {
                    part: p,
                    index,
                    staged,
                    verdict,
                });
            }
            heads.push(Head {
                source: part.source,
                start: part.start,
                end: part.end,
            });
        }
        items.sort_by(|a, b| {
            (a.staged.record.at, &heads[a.part].source, a.index).cmp(&(
                b.staged.record.at,
                &heads[b.part].source,
                b.index,
            ))
        });
        Ok(Batch {
            heads,
            items,
            may_keep_archive,
        })
    }

    /// Whether any record read from a file is one you had erased.
    fn holds_erased(&self, staged: &[Staged]) -> Result<bool> {
        let ids: Vec<String> = staged
            .iter()
            .filter(|s| matches!(s.raw, Raw::File { .. }))
            .filter_map(|s| s.record.content_key.as_deref().map(id_of))
            .collect();
        if ids.is_empty() {
            return Ok(false);
        }
        let ids = serde_json::to_string(&ids).expect("ids are JSON");
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT EXISTS (SELECT 1 FROM observed WHERE erased = 1
                                AND id IN (SELECT value FROM json_each(?1)))",
                [ids],
                |r| r.get(0),
            )
        })?)
    }

    /// Decide what each record of the batch is, and list the writes, in order. First
    /// finishes keeping raw items a crash left behind for the batch's sources.
    pub fn plan(&self, batch: &Batch) -> Result<Pending> {
        let sources: Vec<&SourceId> = batch.heads.iter().map(|h| &h.source).collect();
        self.recover(&sources)?;

        let n = batch.items.len();
        let mut next_time: Vec<Option<Time>> = vec![None; n];
        let mut later: Vec<Option<Time>> = vec![None; batch.heads.len()];
        for k in (0..n).rev() {
            let item = &batch.items[k];
            next_time[k] = later[item.part];
            later[item.part] = Some(item.staged.record.at);
        }
        let read_threads: HashSet<EpisodeId> = batch
            .items
            .iter()
            .filter(|i| matches!(i.verdict, Verdict::Read) && !i.staged.delete)
            .filter_map(|i| episodes::thread_of(&i.staged.record, &i.staged.line))
            .collect();

        let mut last: Vec<Cursor> = batch.heads.iter().map(|h| h.start.clone()).collect();
        let mut known = Known::default();
        let mut writes = VecDeque::new();
        let mut committed = Committed::default();
        for (k, item) in batch.items.iter().enumerate() {
            let head = &batch.heads[item.part];
            let cursor = item_cursor(head, &mut last[item.part], next_time[k]);
            let planned = match item.verdict {
                Verdict::Read => self.plan_read(head, item, &mut known)?,
                Verdict::OutOfScope | Verdict::Blocked => {
                    self.plan_unread(head, item, &read_threads)?
                }
            };
            let Planned {
                side,
                opens,
                rows,
                keeps,
                done,
            } = planned;
            let record = !rows.is_empty() || cursor.is_some();
            if self.wording.cursor_first && cursor.is_some() {
                writes.push_back(Write::Record {
                    rows: Vec::new(),
                    cursor: cursor.clone(),
                });
            }
            if !side.is_empty() {
                writes.push_back(Write::Side(side));
            }
            for e in opens {
                writes.push_back(Write::Open(Box::new(e)));
            }
            if self.wording.cursor_first {
                if !rows.is_empty() {
                    writes.push_back(Write::Record { rows, cursor: None });
                }
            } else if record {
                writes.push_back(Write::Record { rows, cursor });
            }
            if !keeps.is_empty() {
                writes.push_back(Write::Keep(keeps));
            }
            if record {
                writes.push_back(Write::Settle(None));
            }
            committed
                .counts
                .entry(head.source.clone())
                .or_default()
                .count(done.outcome);
            committed.done.push(done);
        }
        // A source whose cursor moved with nothing staged: the cursor alone.
        for (p, head) in batch.heads.iter().enumerate() {
            committed.counts.entry(head.source.clone()).or_default();
            if batch.items.iter().any(|i| i.part == p) {
                continue;
            }
            if let Some(cursor) = item_cursor(head, &mut last[p], None) {
                writes.push_back(Write::Record {
                    rows: Vec::new(),
                    cursor: Some(cursor),
                });
                writes.push_back(Write::Settle(None));
            }
        }
        // A retry after a crash between Record and Settle may have nothing
        // left to append, even though a committed answer still needs settling.
        if !writes.iter().any(|w| matches!(w, Write::Settle(_))) {
            writes.push_back(Write::Settle(None));
        }
        let mut earliest: Option<Time> = None;
        for write in writes.iter_mut().rev() {
            match write {
                Write::Record { rows, .. } => {
                    earliest = rows.iter().map(|e| e.at).chain(earliest).min();
                }
                Write::Settle(coming) => *coming = earliest,
                _ => {}
            }
        }
        committed.done.sort_by_key(|d| (d.part, d.index));
        Ok(Pending {
            writes,
            committed,
            appended: None,
            floor: Time::EARLIEST,
        })
    }

    /// Make the next durable write. Returns whether any are left. After an error, drop
    /// the pending writes: the next sync starts again from what is stored.
    pub fn step(&self, pending: &mut Pending, hooks: &dyn Hooks, now: Time) -> Result<bool> {
        let Some(write) = pending.writes.pop_front() else {
            return Ok(false);
        };
        let now = now.max(pending.floor);
        match write {
            Write::Side(side) => self.write_side(&side)?,
            Write::Open(mut record) => {
                record.recorded_at = now;
                hooks
                    .open(self.db, &record, now)
                    .map_err(IngestError::Hook)?;
            }
            Write::Record { mut rows, cursor } => {
                let _one = APPENDS.lock().unwrap_or_else(|e| e.into_inner());
                let at = now.max(self.last_append()?);
                for row in &mut rows {
                    row.recorded_at = at;
                }
                let rows: Vec<Row> = rows.into_iter().map(Row::Event).collect();
                let result = self
                    .db
                    .append(LogId::Observed, at, &rows, cursor.as_ref())?;
                // A link found at append time means another writer got there
                // first. Then the settle is told of no append, and finds the log moved.
                pending.appended = (result.linked == 0).then_some((rows, cursor));
                pending.floor = at;
            }
            Write::Keep(records) => {
                for record in records {
                    let rows = self.keeps_of(&record)?;
                    self.keep_rows(rows)?;
                }
            }
            Write::Settle(coming) => {
                let (rows, cursor) = pending.appended.take().unwrap_or_default();
                hooks
                    .settle_after(self.db, now, &rows, cursor.as_ref(), coming)
                    .map_err(IngestError::Hook)?;
            }
        }
        Ok(!pending.writes.is_empty())
    }

    /// Plan and make every write of a batch.
    pub fn commit(&self, batch: &Batch, hooks: &dyn Hooks, now: Time) -> Result<Committed> {
        let mut pending = self.plan(batch)?;
        while self.step(&mut pending, hooks, now)? {}
        Ok(pending.committed)
    }

    /// When the observed log was last appended to.
    fn last_append(&self) -> Result<Time> {
        let last: Option<i64> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT max(t) FROM (SELECT max(recorded_at) t FROM observed
                 UNION ALL SELECT max(recorded_at) FROM cursors)",
                [],
                |r| r.get(0),
            )
        })?;
        Ok(last.map_or(Time::EARLIEST, Time))
    }

    fn plan_unread(
        &self,
        head: &Head,
        item: &Item,
        read_threads: &HashSet<EpisodeId>,
    ) -> Result<Planned> {
        let s = &item.staged;
        let mut side = Side::default();
        if let Some(thread) = episodes::thread_of(&s.record, &s.line)
            && (read_threads.contains(&thread) || self.episode_has_records(&thread)?)
        {
            let line = serde_json::to_string(&s.line).expect("a line is JSON");
            side.gap = Some((thread, sha256(line.as_bytes()), s.record.at));
        }
        let outcome = match item.verdict {
            Verdict::Blocked => Outcome::Blocked,
            _ => Outcome::OutOfScope,
        };
        Ok(Planned {
            side,
            opens: Vec::new(),
            rows: Vec::new(),
            keeps: Vec::new(),
            done: done(head, item, None, outcome),
        })
    }

    fn plan_read(&self, head: &Head, item: &Item, known: &mut Known) -> Result<Planned> {
        let s = &item.staged;
        let mut planned = Planned {
            side: Side::default(),
            opens: Vec::new(),
            rows: Vec::new(),
            keeps: Vec::new(),
            done: done(head, item, None, Outcome::Dropped),
        };
        let class = match self.said_again(s, known)? {
            Some(class) => class,
            None => self.classify(s, known)?,
        };
        let (record, outcome) = match class {
            Class::Dropped => return Ok(planned),
            Class::Unchanged(id) => (self.held(&id, known)?, Outcome::Unchanged),
            Class::Linked(id) => (self.held(&id, known)?, Outcome::Linked),
            Class::Added => (s.record.clone(), Outcome::Added),
            Class::Version(of, key) => {
                let mut e = s.record.clone();
                if let Some(key) = key {
                    e.id = EventId::new(id_of(&key));
                    e.content_key = Some(key);
                }
                e.supersedes = Some(of.id.clone());
                e.fields
                    .insert("version".into(), Value::Number(of.version + 1.0));
                (e, Outcome::Version)
            }
            Class::Tombstone(of) => (tombstone(Some(&of), s), Outcome::Tombstone),
            Class::Cancelled => (tombstone(None, s), Outcome::Tombstone),
        };
        let id = record.id.clone();
        planned.done.id = Some(id.clone());
        planned.done.outcome = outcome;
        let new = matches!(
            outcome,
            Outcome::Added | Outcome::Version | Outcome::Tombstone
        );
        if outcome != Outcome::Unchanged {
            planned.side.lines.push((id.clone(), s.line.clone()));
            known.lines.insert((id.clone(), line_key(&s.line)));
        }
        let episode = if new {
            self.episode_for(&record, &s.line, known)?
        } else {
            None
        };
        if new {
            if let Some((ep, kind)) = &episode {
                planned
                    .side
                    .episodes
                    .push((id.clone(), ep.clone(), kind, record.at));
                known.episodes.insert(id.clone(), ep.clone());
            }
            if let Some(key) = &record.content_key {
                known.keys.insert(key.clone(), id.clone());
            }
            if let Some(of) = &record.supersedes {
                known.replaced.insert(of.clone(), id.clone());
            }
            known.latest_by_id.insert(id.clone(), Latest::of(&record));
        }
        known.latest.insert(line_key(&s.line), id.clone());
        if outcome != Outcome::Tombstone {
            self.plan_raw(head, s, &id, new, known, &mut planned)?;
        }
        if matches!(outcome, Outcome::Added | Outcome::Version) {
            planned.opens.push(record.clone());
        }
        if new {
            planned.rows.push(record);
        }
        // Attachments read into records: they follow this record's scope and episode.
        if outcome != Outcome::Tombstone {
            for child in &s.children {
                let class = self.classify(child, known)?;
                let (child_id, child_new) = match class {
                    Class::Added | Class::Version(..) | Class::Tombstone(_) => {
                        (child.record.id.clone(), true)
                    }
                    Class::Linked(id) => (id, false),
                    Class::Unchanged(id) => {
                        planned.done.children.push(id);
                        continue;
                    }
                    Class::Cancelled | Class::Dropped => continue,
                };
                planned
                    .side
                    .lines
                    .push((child_id.clone(), child.line.clone()));
                known
                    .lines
                    .insert((child_id.clone(), line_key(&child.line)));
                planned.done.children.push(child_id.clone());
                if !child_new {
                    continue;
                }
                let ep = known.episodes.get(&id).cloned().or(match &episode {
                    Some((ep, _)) => Some(ep.clone()),
                    None => self.episode_of(&id)?,
                });
                if let Some(ep) = ep {
                    let kind = episodes::kind_of(&ep);
                    planned.side.episodes.push((
                        child_id.clone(),
                        ep.clone(),
                        kind,
                        child.record.at,
                    ));
                    known.episodes.insert(child_id.clone(), ep);
                }
                if let Some(key) = &child.record.content_key {
                    known.keys.insert(key.clone(), child_id.clone());
                }
                known
                    .latest_by_id
                    .insert(child_id.clone(), Latest::of(&child.record));
                self.plan_raw(head, child, &child_id, true, known, &mut planned)?;
                planned.opens.push(child.record.clone());
                planned.rows.push(child.record.clone());
            }
        }
        Ok(planned)
    }

    /// The raw item to keep for a record. Bytes are kept with each new record that
    /// carries them; a file once per batch, with the first record read from it, and only
    /// if it is not kept already.
    fn plan_raw(
        &self,
        head: &Head,
        s: &Staged,
        id: &EventId,
        new: bool,
        known: &mut Known,
        planned: &mut Planned,
    ) -> Result<()> {
        let keep = match &s.raw {
            Raw::None => None,
            Raw::Bytes(bytes) | Raw::Envelope { bytes, .. } if new => Some(Keep {
                record: id.clone(),
                source: head.source.clone(),
                hash: sha256(bytes),
                path: match &s.raw {
                    Raw::Envelope { path, .. } => Some(path.clone()),
                    _ => None,
                },
                bytes: Some(bytes.clone()),
            }),
            Raw::Bytes(_) | Raw::Envelope { .. } => None,
            Raw::File { path, hash } => {
                if known.files.contains(hash) || self.blob_kept(hash) {
                    None
                } else {
                    known.files.insert(hash.clone());
                    Some(Keep {
                        record: id.clone(),
                        source: head.source.clone(),
                        hash: hash.clone(),
                        path: Some(path.clone()),
                        bytes: None,
                    })
                }
            }
        };
        if let Some(keep) = keep {
            if !planned.keeps.contains(id) {
                planned.keeps.push(id.clone());
            }
            planned.side.keeps.push(keep);
        }
        Ok(())
    }

    /// What a calendar event is when the event is held and its content key alone does not
    /// tell: the version that says the same, or an edit that kept its organiser, start and
    /// title. `None` leaves it to [`Self::classify`]. An event you had erased is never an
    /// edit: it would come back.
    fn said_again(&self, s: &Staged, known: &Known) -> Result<Option<Class>> {
        if s.delete || place_based(&s.line.native_id) {
            return Ok(None);
        }
        let (Some(now), Some(key)) = (Said::of(&s.record), &s.record.content_key) else {
            return Ok(None);
        };
        let held = self.held_key(key, known)?;
        let latest = match (self.latest(&s.line, known)?, &held) {
            (Some(latest), _) => Some(latest),
            (None, Some(held)) => self.newest(held, known)?,
            (None, None) => None,
        };
        let Some(latest) = latest.filter(|l| !l.erased) else {
            return Ok(None);
        };
        if latest.said.as_ref().is_some_and(|l| l.hash == now.hash) {
            return self.already(latest.id, s, known).map(Some);
        }
        let Some(held) = held else {
            return Ok(None);
        };
        let version = now.version_key(&held);
        if let Some(id) = self.held_key(&version, known)? {
            return self.already(id, s, known).map(Some);
        }
        // Sent again as it first was: not a change back.
        let first = self.latest_by_id(&held, known)?.and_then(|l| l.said);
        if first.as_ref() == Some(&now)
            || !latest.edited_by(&s.line, &now)
            || self.names_another(&s.line, &latest, &held, known)?
        {
            return Ok(None);
        }
        Ok(Some(Class::Version(latest, Some(version))))
    }

    /// Whether the line's account already names this event by another id of its own. Then
    /// the line names a second event that only shares the key, as a repeating meeting and
    /// its one changed sitting do.
    fn names_another(
        &self,
        line: &Line,
        latest: &Latest,
        held: &EventId,
        known: &Known,
    ) -> Result<bool> {
        if latest.line.as_ref() == Some(line) {
            return Ok(false);
        }
        if known
            .lines
            .iter()
            .any(|(record, (source, account, native))| {
                (record == held || *record == latest.id)
                    && (source, account) == (&line.source, &line.account_id)
                    && *native != line.native_id
            })
        {
            return Ok(true);
        }
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT count(*) > 0 FROM ingest_lines
                 WHERE record IN (?1, ?2) AND source = ?3 AND account = ?4 AND native <> ?5",
                params![
                    held.as_str(),
                    latest.id.as_str(),
                    line.source,
                    line.account_id,
                    line.native_id
                ],
                |r| r.get(0),
            )
        })?)
    }

    /// A record already held: by this route, or by another until now.
    fn already(&self, id: EventId, s: &Staged, known: &Known) -> Result<Class> {
        Ok(if self.has_line(&id, &s.line, known)? {
            Class::Unchanged(id)
        } else {
            Class::Linked(id)
        })
    }

    fn classify(&self, s: &Staged, known: &Known) -> Result<Class> {
        // A sitting changed but not moved can have been taken for its series, as they have
        // one content key. What happens to it next does not happen to the series.
        let sitting = s.record.fields.contains_key(SERIES);
        let latest = |line: &Line| -> Result<Option<Latest>> {
            Ok(self
                .latest(line, known)?
                .filter(|l| !(sitting && l.repeats)))
        };
        if s.delete {
            return Ok(match latest(&s.line)? {
                None if sitting && self.series_held(s, known)? => Class::Cancelled,
                None => Class::Dropped,
                Some(l) if l.deleted => self.already(l.id, s, known)?,
                Some(l) => Class::Tombstone(l),
            });
        }
        if let Some(key) = &s.record.content_key
            && let Some(id) = self.held_key(key, known)?
        {
            return self.already(id, s, known);
        }
        if !place_based(&s.line.native_id)
            && let Some(latest) = latest(&s.line)?
        {
            // One you had erased would come back with its new words.
            if latest.erased {
                return self.already(latest.id, s, known);
            }
            return Ok(Class::Version(latest, None));
        }
        Ok(Class::Added)
    }

    /// Whether the series a sitting names is held. Nothing is stored for one that is not:
    /// it may be out of scope.
    fn series_held(&self, s: &Staged, known: &Known) -> Result<bool> {
        let series = Line {
            native_id: text(&s.record, SERIES).to_owned(),
            ..s.line.clone()
        };
        Ok(self.latest(&series, known)?.is_some_and(|l| !l.deleted))
    }

    fn held_key(&self, key: &str, known: &Known) -> Result<Option<EventId>> {
        if let Some(id) = known.keys.get(key) {
            return Ok(Some(id.clone()));
        }
        let id: Option<String> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT id FROM observed WHERE content_key = ?1 OR id = ?2",
                params![key, id_of(key)],
                |r| r.get(0),
            )
            .optional()
        })?;
        Ok(id.map(EventId::new))
    }

    fn has_line(&self, id: &EventId, line: &Line, known: &Known) -> Result<bool> {
        if known.lines.contains(&(id.clone(), line_key(line))) {
            return Ok(true);
        }
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT count(*) > 0 FROM ingest_lines
                 WHERE record = ?1 AND source = ?2 AND account = ?3 AND native = ?4",
                params![id.as_str(), line.source, line.account_id, line.native_id],
                |r| r.get(0),
            )
        })?)
    }

    /// The stored record `id`, or the one this batch adds.
    fn held(&self, id: &EventId, known: &Known) -> Result<Event> {
        let rows = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT type, at, fields, content_key, supersedes, deleted FROM observed
                 WHERE id = ?1",
            )?;
            q.query_row([id.as_str()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, bool>(5)?,
                ))
            })
            .optional()
        })?;
        match rows {
            Some((kind, at, fields, content_key, supersedes, deleted)) => Ok(Event {
                id: id.clone(),
                kind: EventType::new(kind),
                at: Time(at),
                recorded_at: Time::EARLIEST,
                entities: Vec::new(),
                fields: serde_json::from_str(&fields).unwrap_or_default(),
                content_key,
                supersedes: supersedes.map(EventId::new),
                deleted,
                erased: false,
            }),
            None => {
                let latest = known.latest_by_id.get(id).ok_or_else(|| {
                    IngestError::Store(format!("record {id} is neither stored nor planned"))
                })?;
                let mut e = Event::draft(
                    latest.kind.as_str(),
                    Time::EARLIEST,
                    vec![],
                    BTreeMap::new(),
                );
                e.id = id.clone();
                e.deleted = latest.deleted;
                Ok(e)
            }
        }
    }

    fn latest_by_id(&self, id: &EventId, known: &Known) -> Result<Option<Latest>> {
        if let Some(l) = known.latest_by_id.get(id) {
            return Ok(Some(l.clone()));
        }
        let found: Option<(String, i64, String, bool, bool)> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT type, at, fields, deleted, erased FROM observed WHERE id = ?1",
                [id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
        })?;
        Ok(found.map(|(kind, at, fields, deleted, erased)| {
            let fields = serde_json::from_str(&fields).unwrap_or_default();
            let mut e = Event::draft(&kind, Time(at), Vec::new(), fields);
            e.id = id.clone();
            e.deleted = deleted;
            e.erased = erased;
            Latest::of(&e)
        }))
    }

    /// The latest version of the item a line names: a record that came by it, followed
    /// through the versions that replace it.
    fn latest(&self, line: &Line, known: &Known) -> Result<Option<Latest>> {
        let start: Option<String> = match known.latest.get(&line_key(line)) {
            Some(id) => Some(id.to_string()),
            None => self.db.read_sql(|c| {
                c.query_row(
                    "SELECT l.record FROM ingest_lines l JOIN observed o ON o.id = l.record
                     WHERE l.source = ?1 AND l.account = ?2 AND l.native = ?3
                     ORDER BY o.seq DESC LIMIT 1",
                    params![line.source, line.account_id, line.native_id],
                    |r| r.get(0),
                )
                .optional()
            })?,
        };
        match start {
            Some(id) => self.newest(&EventId::new(id), known),
            None => Ok(None),
        }
    }

    /// The version that replaced record `id`, and the one that replaced that, to the last.
    fn newest(&self, id: &EventId, known: &Known) -> Result<Option<Latest>> {
        let mut id = id.clone();
        loop {
            let next: Option<EventId> = match known.replaced.get(&id) {
                Some(by) => Some(by.clone()),
                None => self
                    .db
                    .read_sql(|c| {
                        c.query_row(
                            "SELECT id FROM observed WHERE supersedes = ?1
                             ORDER BY seq DESC LIMIT 1",
                            [id.as_str()],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()
                    })?
                    .map(EventId::new),
            };
            match next {
                Some(n) => id = n,
                None => return self.latest_by_id(&id, known),
            }
        }
    }

    fn episode_for(
        &self,
        record: &Event,
        line: &Line,
        known: &Known,
    ) -> Result<Option<(EpisodeId, &'static str)>> {
        if let Some(prev) = &record.supersedes {
            let ep = match known.episodes.get(prev) {
                Some(ep) => Some(ep.clone()),
                None => self.episode_of(prev)?,
            };
            if let Some(ep) = ep {
                let kind = episodes::kind_of(&ep);
                return Ok(Some((ep, kind)));
            }
        }
        Ok(episodes::assign(record, line))
    }

    fn episode_of(&self, record: &EventId) -> Result<Option<EpisodeId>> {
        let ep: Option<String> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT episode FROM ingest_episodes WHERE record = ?1",
                [record.as_str()],
                |r| r.get(0),
            )
            .optional()
        })?;
        Ok(ep.map(EpisodeId))
    }

    fn episode_has_records(&self, episode: &EpisodeId) -> Result<bool> {
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT count(*) > 0 FROM ingest_episodes e JOIN observed o ON o.id = e.record
                 WHERE e.episode = ?1",
                [episode.as_str()],
                |r| r.get(0),
            )
        })?)
    }

    fn blob_kept(&self, hash: &str) -> bool {
        self.db
            .root()
            .join(store::folder::BLOBS)
            .join(hash)
            .is_file()
    }

    fn write_side(&self, side: &Side) -> Result<()> {
        self.db.write_sql(|tx| {
            for (record, line) in &side.lines {
                tx.execute(
                    "INSERT OR IGNORE INTO ingest_lines (record, source, account, native)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        record.as_str(),
                        line.source,
                        line.account_id,
                        line.native_id
                    ],
                )?;
            }
            for (record, episode, kind, at) in &side.episodes {
                tx.execute(
                    "INSERT OR IGNORE INTO ingest_episodes (record, episode, kind, at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![record.as_str(), episode.as_str(), kind, at.0],
                )?;
            }
            if let Some((episode, item, at)) = &side.gap {
                tx.execute(
                    "INSERT OR IGNORE INTO ingest_gaps (episode, item, at) VALUES (?1, ?2, ?3)",
                    params![episode.as_str(), item, at.0],
                )?;
            }
            for k in &side.keeps {
                tx.execute(
                    "INSERT OR REPLACE INTO ingest_keeps (record, source, hash, path, bytes)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        k.record.as_str(),
                        k.source.as_str(),
                        k.hash,
                        k.path.as_ref().map(|p| p.display().to_string()),
                        k.bytes,
                    ],
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    fn keeps_of(&self, record: &EventId) -> Result<Vec<KeepRow>> {
        Ok(self.db.read_sql(|c| {
            let mut q =
                c.prepare("SELECT record, hash, path, bytes FROM ingest_keeps WHERE record = ?1")?;
            let rows = q.query_map([record.as_str()], keep_row)?;
            rows.collect()
        })?)
    }

    /// Keep each raw item in `blobs/` for its stored record, then forget the row. A row
    /// whose record is not stored, or whose file changed, is forgotten without keeping.
    fn keep_rows(&self, rows: Vec<KeepRow>) -> Result<()> {
        for row in rows {
            let stored: bool = self.db.read_sql(|c| {
                c.query_row(
                    "SELECT count(*) > 0 FROM observed WHERE id = ?1 AND erased = 0",
                    [&row.record],
                    |r| r.get(0),
                )
            })?;
            let bytes = match (&row.bytes, &row.path) {
                (Some(b), _) => Some(b.clone()),
                (None, Some(path)) => std::fs::read(path).ok().filter(|b| sha256(b) == row.hash),
                (None, None) => None,
            };
            if stored && let Some(bytes) = bytes {
                self.db.attach(&EventId::new(row.record.as_str()), &bytes)?;
            }
            self.db.write_sql(|tx| {
                tx.execute(
                    "DELETE FROM ingest_keeps WHERE record = ?1 AND hash = ?2",
                    params![row.record, row.hash],
                )
            })?;
        }
        Ok(())
    }

    /// Called under the server folder lock before accepting another upload.
    /// Finish a committed record's Keep step before discarding its staging file.
    /// Restricted imports stage only individual envelopes in the database.
    pub fn resume_upload(&self, source: &SourceId, path: &std::path::Path) -> Result<()> {
        let rows = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT record, hash, path, bytes FROM ingest_keeps
                 WHERE source = ?1 AND path = ?2",
            )?;
            q.query_map(
                params![source.as_str(), path.display().to_string()],
                keep_row,
            )?
            .collect()
        })?;
        self.keep_rows(rows)
    }

    /// Finish what a crash left for these sources: raw items of stored records are kept,
    /// and those of records never stored are forgotten. A source syncs one job at a
    /// time, so nothing else is writing them.
    fn recover(&self, sources: &[&SourceId]) -> Result<()> {
        for source in sources {
            let rows: Vec<KeepRow> = self.db.read_sql(|c| {
                let mut q = c.prepare(
                    "SELECT record, hash, path, bytes FROM ingest_keeps WHERE source = ?1",
                )?;
                let rows = q.query_map([source.as_str()], keep_row)?;
                rows.collect()
            })?;
            self.keep_rows(rows)?;
        }
        Ok(())
    }
}

struct KeepRow {
    record: String,
    hash: String,
    path: Option<String>,
    bytes: Option<Vec<u8>>,
}

fn keep_row(r: &store::rusqlite::Row) -> store::rusqlite::Result<KeepRow> {
    Ok(KeepRow {
        record: r.get(0)?,
        hash: r.get(1)?,
        path: r.get(2)?,
        bytes: r.get(3)?,
    })
}

struct Planned {
    side: Side,
    opens: Vec<Event>,
    rows: Vec<Event>,
    keeps: Vec<EventId>,
    done: Done,
}

fn done(head: &Head, item: &Item, id: Option<EventId>, outcome: Outcome) -> Done {
    Done {
        part: item.part,
        index: item.index,
        source: head.source.clone(),
        line: item.staged.line.clone(),
        id,
        outcome,
        children: Vec::new(),
    }
}

/// The cursor to write with a record: the end cursor with the source's last record;
/// before it, the start position with the watermark just before the source's next
/// record. `None` when nothing would change.
fn item_cursor(head: &Head, last: &mut Cursor, next: Option<Time>) -> Option<Cursor> {
    let end = head.end.as_ref()?;
    let watermark = match next {
        None => end.watermark,
        Some(t) => end.watermark.min(Time(t.0 - 1)),
    }
    .max(last.watermark);
    let position = match next {
        None => end.position.clone(),
        Some(_) => head.start.position.clone(),
    };
    let want = Cursor {
        source: head.source.clone(),
        position,
        watermark,
    };
    if want == *last {
        return None;
    }
    *last = want.clone();
    Some(want)
}

/// A delete at the source: the next version, with no content. For a sitting cancelled
/// before it was held there is no earlier one, and the route it came by names it. A
/// sitting keeps which one it was, so its series does not count it as on.
fn tombstone(of: Option<&Latest>, s: &Staged) -> Event {
    let key = match of {
        Some(of) => serde_json::json!(["tombstone", of.id.as_str()]),
        None => {
            let l = &s.line;
            serde_json::json!(["tombstone", l.source, l.account_id, l.native_id])
        }
    }
    .to_string();
    let mut fields = BTreeMap::new();
    let version = of.map_or(0.0, |of| of.version) + 1.0;
    fields.insert("version".into(), Value::Number(version));
    fields.insert(
        "seen_via".into(),
        Value::Text(serde_json::json!([s.line]).to_string()),
    );
    for name in ["fetched_at", "method", SERIES, "original_start"] {
        let value = text(&s.record, name);
        if !value.is_empty() {
            fields.insert(name.into(), Value::Text(value.to_owned()));
        }
    }
    fields.insert("untrusted_content".into(), Value::Bool(true));
    Event {
        id: EventId::new(id_of(&key)),
        kind: of.map_or(&s.record.kind, |of| &of.kind).clone(),
        at: s.record.at,
        recorded_at: Time::EARLIEST,
        entities: Vec::new(),
        fields,
        content_key: Some(key),
        supersedes: of.map(|of| of.id.clone()),
        deleted: true,
        erased: false,
    }
}
