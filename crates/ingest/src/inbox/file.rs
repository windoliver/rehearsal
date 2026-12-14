//! Records the inbox makes itself, a document or a meeting, stored as one sync of their
//! source, the way `add_file` stores a file's records.

use std::collections::HashMap;

use kernel::api::{Cursor, Page, Source, SourceError};
use kernel::nouns::{Event, EventId, SourceId, Time};
use privacy::{Book, Route};
use sources::files::envelope::{Origin, Record, envelope};
use store::Db;

use super::Item;
use crate::commit::Counts;
use crate::job::{self, Claim};
use crate::stage::Raw;
use crate::{Hooks, Ingest, IngestError, Result};

/// What storing an item's records did.
pub(super) struct Filed {
    /// The first record stored: a meeting's event.
    pub first: Option<EventId>,
    /// Whether the item's bytes were kept with its records.
    pub kept: bool,
    #[allow(dead_code)]
    pub counts: Counts,
}

/// The records, as one page.
struct Made {
    id: SourceId,
    sha256: String,
    events: Vec<Event>,
}

impl Source for Made {
    fn read(&self, cursor: &Cursor) -> std::result::Result<Page, SourceError> {
        let read_to = self.events.iter().map(|e| e.at).max();
        Ok(Page {
            events: self.events.clone(),
            next: Cursor {
                source: self.id.clone(),
                // The position a file source writes, so a later file of the same source
                // reads from its own start.
                position: format!("sha256:{}@{}", self.sha256, self.events.len()),
                watermark: read_to.map_or(cursor.watermark, |t| cursor.watermark.max(t)),
            },
        })
    }
}

/// Store `records` of `item` under `source`, adding the source if it is new. With
/// `keep_raw` the item's held bytes are kept with them, as a file's are.
pub(super) fn records(
    db: &Db,
    source: &SourceId,
    item: &Item,
    records: Vec<Record>,
    keep_raw: bool,
    hooks: &dyn Hooks,
    now: Time,
) -> Result<Filed> {
    let ingest = Ingest::open(db)?;
    let book = Book::open(db)?;
    match book.get(source)? {
        Some(scope) => scope
            .may_read(Route::Direct)
            .map_err(IngestError::Refused)?,
        None => {
            book.add_export(source, now)?;
        }
    }
    let origin = Origin {
        source: source.to_string(),
        fetched_at: now,
        raw_ref: format!("blob://{}", item.sha256),
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    let events = records
        .into_iter()
        .map(|r| {
            let n = seen.entry(r.content_key()).or_insert(0);
            let e = envelope(r, *n, &origin);
            *n += 1;
            e
        })
        .collect();
    let reader = Made {
        id: source.clone(),
        sha256: item.sha256.clone(),
        events,
    };
    let lease = match job::claim(db, source, now)? {
        Claim::Taken(lease) => lease,
        Claim::Busy => {
            return Err(IngestError::Refused(format!(
                "a sync of {source} is running; the item is filed at the next try"
            )));
        }
    };
    let held = super::Inbox { db }.held(&item.sha256);
    let result = (|| {
        let cursor = ingest.cursor(source)?;
        let mut part = ingest.read_page(source, &reader, &cursor, now)?;
        let first = part.staged.first().map(|s| s.record.id.clone());
        if keep_raw {
            for s in &mut part.staged {
                s.raw = Raw::File {
                    path: held.clone(),
                    hash: item.sha256.clone(),
                };
            }
        }
        ingest.derive(&mut part, hooks, now);
        let batch = ingest.batch(vec![part])?;
        let committed = ingest.commit(&batch, hooks, now)?;
        Ok::<_, IngestError>((committed, first))
    })();
    job::finish(
        db,
        lease,
        result.as_ref().map(|_| ()).map_err(ToString::to_string),
        now,
    )?;
    let (committed, first) = result?;
    Ok(Filed {
        first,
        kept: keep_raw,
        counts: committed.counts.get(source).copied().unwrap_or_default(),
    })
}

/// Your own addresses and handles, as the records already stored mark them.
pub(super) fn me(db: &Db) -> Result<Vec<String>> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT DISTINCT json_extract(fields, '$.sender_id') FROM observed
             WHERE erased = 0 AND json_extract(fields, '$.is_from_self') = 1
               AND json_extract(fields, '$.sender_id') IS NOT NULL",
        )?;
        q.query_map([], |r| r.get::<_, String>(0))?.collect()
    })?)
}
