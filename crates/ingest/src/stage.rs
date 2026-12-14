//! Staging: what a reader or an agent hands over, checked and put in the envelope's
//! shape, before anything is written.

use std::path::PathBuf;

use kernel::api::{Cursor, Source};
use kernel::nouns::{Event, EventId, SourceId, Time, Value};
use kernel::schema::records::is_record_type;
use sources::files::envelope::{self, Body, Mapped, Origin, Record, id_of};

use crate::{Hooks, Ingest, IngestError, Line, Result, credentials};

/// The raw item a record points at with `raw_ref`, to keep in `blobs/` under its hash.
#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    /// Nothing to keep here: the reader keeps no raw item, or keeps it itself.
    None,
    /// A file handed in, read again from its path when it is kept.
    File { path: PathBuf, hash: String },
    /// One permitted record. The path identifies the upload for recovery.
    /// Its contents must never be used as the evidence.
    Envelope { path: PathBuf, bytes: Vec<u8> },
    /// Bytes handed in: a hand-off item or an attachment.
    Bytes(Vec<u8>),
}

/// One staged record.
#[derive(Clone, Debug, PartialEq)]
pub struct Staged {
    /// The record in the envelope. Its `id` is the hash of its content key.
    pub record: Event,
    /// The route it came by.
    pub line: Line,
    pub raw: Raw,
    /// A delete at the source. The record carries only the time and the line.
    pub delete: bool,
    /// Attachments read into records of their own, and the rows a pack's layouts read
    /// out of it. They follow this record's scope.
    pub children: Vec<Staged>,
}

/// What one source handed over in one sync: the records, and the cursor before and
/// after. `end` is `None` when the source gives no cursor (a hand-off page without one).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub source: SourceId,
    pub staged: Vec<Staged>,
    pub start: Cursor,
    pub end: Option<Cursor>,
}

impl Ingest<'_> {
    /// Read one page after `from` and stage it.
    pub fn read_page(
        &self,
        source: &SourceId,
        reader: &dyn Source,
        from: &Cursor,
        now: Time,
    ) -> Result<Part> {
        let page = reader
            .read(from)
            .map_err(|e| IngestError::Source(source.clone(), e.0))?;
        if page.next.source != *source {
            return Err(IngestError::Source(
                source.clone(),
                format!("the reader's cursor is for {}", page.next.source),
            ));
        }
        let staged = page
            .events
            .into_iter()
            .enumerate()
            .map(|(n, e)| self.stage_read(source, e, now, n))
            .collect::<Result<Vec<_>>>()?;
        Ok(Part {
            source: source.clone(),
            staged,
            start: from.clone(),
            end: Some(page.next),
        })
    }

    /// Read every page after the source's stored cursor and stage them.
    pub fn read(&self, source: &SourceId, reader: &dyn Source, now: Time) -> Result<Part> {
        let start = self.cursor(source)?;
        let mut at = start.clone();
        let mut staged = Vec::new();
        loop {
            let part = self.read_page(source, reader, &at, now)?;
            let next = part.end.expect("a page read has a next cursor");
            let empty = part.staged.is_empty();
            let moved = next != at;
            staged.extend(part.staged);
            at = next;
            if empty || !moved {
                break;
            }
        }
        Ok(Part {
            source: source.clone(),
            staged,
            start,
            end: Some(at),
        })
    }

    /// Check one record a reader handed over and stage it.
    fn stage_read(&self, source: &SourceId, mut e: Event, now: Time, n: usize) -> Result<Staged> {
        let bad =
            |why: &str| IngestError::Source(source.clone(), format!("record {}: {why}", n + 1));
        if e.content_key.is_none() {
            return Err(bad("it has no content key"));
        }
        let line = first_line(&e).ok_or_else(|| bad("it has no seen_via line"))?;
        if line.source != source.as_str() {
            return Err(bad("its seen_via line names another source"));
        }
        e.fields
            .entry("fetched_at".into())
            .or_insert_with(|| Value::Text(now.to_string()));
        let delete = e.deleted;
        Ok(self.staged(e, line, Raw::None, delete))
    }

    /// Stage beside each record of `part` the rows the hooks read out of it (#131): a
    /// code host's notice in a mailbox or a hand-off page, read into a work event. Each
    /// is a record of its own, at the record's time, by the record's route with the
    /// layout's name after it, pointing at the record's raw item.
    pub fn derive(&self, part: &mut Part, hooks: &dyn Hooks, now: Time) {
        for s in part.staged.iter_mut().filter(|s| !s.delete) {
            let rows = hooks.derive(&s.record);
            for (layout, mapped) in rows {
                let child = self.derived(s, &layout, mapped, now);
                s.children.push(child);
            }
        }
    }

    fn derived(&self, parent: &Staged, layout: &str, mapped: Mapped, now: Time) -> Staged {
        let line = Line {
            source: parent.line.source.clone(),
            account_id: parent.line.account_id.clone(),
            native_id: format!("{}#{layout}", parent.line.native_id),
        };
        let text = |name: &str| {
            parent
                .record
                .fields
                .get(name)
                .and_then(Value::as_text)
                .map(str::to_owned)
        };
        let fetched_at = text("fetched_at")
            .and_then(|t| Time::parse(&t).ok())
            .unwrap_or(now);
        let mut e = envelope::envelope(
            Record {
                source_ts: parent.record.at,
                account_id: line.account_id.clone(),
                native_id: line.native_id.clone(),
                edited_at: None,
                body: Body::Mapped(mapped),
            },
            0,
            &Origin {
                source: line.source.clone(),
                fetched_at,
                raw_ref: text("raw_ref").unwrap_or_default(),
            },
        );
        if let Some(method) = parent.record.fields.get("method") {
            e.fields.insert("method".into(), method.clone());
        }
        // The file it came from, so that a restricted one leaves it evidence of its own
        // too. Any other raw item is kept with the record itself.
        let raw = match &parent.raw {
            file @ Raw::File { .. } => file.clone(),
            _ => Raw::None,
        };
        self.staged(e, line, raw, false)
    }

    /// A staged record with its credentials masked (#129) and its identity set as the
    /// wording says: the hash of its masked content key, or (as first worded) of the
    /// route it came by. Every route in stages here, so nothing is stored unmasked; the
    /// raw item keeps the original.
    pub(crate) fn staged(&self, mut record: Event, line: Line, raw: Raw, delete: bool) -> Staged {
        if self.wording.route_key {
            let key = serde_json::json!(["route", line.source, line.account_id, line.native_id]);
            record.content_key = Some(key.to_string());
        }
        credentials::mask_record(&mut record);
        if let Some(key) = &record.content_key {
            record.id = EventId::new(id_of(key));
        }
        Staged {
            record,
            line,
            raw,
            delete,
            children: Vec::new(),
        }
    }
}

/// The first `seen_via` line a record carries.
pub(crate) fn first_line(e: &Event) -> Option<Line> {
    let text = e.fields.get("seen_via").and_then(Value::as_text)?;
    let lines: Vec<Line> = serde_json::from_str(text).ok()?;
    lines.into_iter().next()
}

/// The line of the message an event was read out of (#131, [`Ingest::derive`]), from the
/// event's own. None for a message, or for an event that came by a line of its own.
pub(crate) fn message_line(e: &Event) -> Option<Line> {
    if is_record_type(&e.kind) {
        return None;
    }
    let line = first_line(e)?;
    let (native, _layout) = line.native_id.rsplit_once('#')?;
    Some(Line {
        native_id: native.to_owned(),
        ..line
    })
}

/// A place in a file rather than an id the source gives: a chat export's line, a mail
/// with no Message-ID, a row of a sheet. Two different texts at one place are two
/// records, never an edit.
pub(crate) fn place_based(native: &str) -> bool {
    ["line ", "row ", "page ", "folder ", "sheet "]
        .iter()
        .any(|p| native.starts_with(p))
        || (native.starts_with("message ") && native.contains("(line "))
}
