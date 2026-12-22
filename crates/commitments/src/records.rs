//! Reading records from the observed log: new messages to extract from, the later
//! messages of an item's thread, how far a source has been read, and the text the judge
//! reads. Transcripts are filed as a meeting whose turns are messages (design §10), so a
//! turn is read like any message, and a speaker named only "speaker 3" is unnamed.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use kernel::nouns::{Event, EventId, EventType, SourceId, Time, Value};
use scoring::observe::{Automated, handle, is_from_self, recipients, sources_of, thread_of};
use store::Db;
use store::rusqlite::{self, Connection, OptionalExtension, params};

use crate::Result;

/// The record type extraction reads.
pub const MESSAGE: &str = "message";

/// Who wrote or said a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Author {
    You,
    Person(String),
    /// No name: a transcript's "speaker 3", or a record with no sender.
    Unnamed(String),
}

/// A message as extraction and the reading of later records see it.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub seq: i64,
    pub event: Event,
    pub source: String,
    pub thread: Option<String>,
    pub author: Author,
    /// The handles it was sent to.
    pub to: Vec<String>,
    pub text: String,
}

impl Record {
    pub fn of(seq: i64, event: Event) -> Record {
        let source = sources_of(&event)
            .into_iter()
            .next()
            .unwrap_or_else(|| "unknown".into());
        let thread = thread_of(&event).map(str::to_owned);
        let text_of = |f: &str| {
            event
                .fields
                .get(f)
                .and_then(Value::as_text)
                .unwrap_or_default()
                .to_owned()
        };
        let sender = text_of("sender_id");
        let author = if is_from_self(&event) {
            Author::You
        } else if sender.trim().is_empty() {
            Author::Unnamed("no sender".into())
        } else if is_speaker_label(&sender) {
            Author::Unnamed(handle(&sender))
        } else {
            Author::Person(handle(&sender))
        };
        Record {
            seq,
            to: recipients(&event),
            text: text_of("body_text"),
            source,
            thread,
            author,
            event,
        }
    }

    pub fn id(&self) -> &EventId {
        &self.event.id
    }

    pub fn at(&self) -> Time {
        self.event.at
    }
}

/// "speaker 3", "Speaker 12": a transcript's label for a voice no one has named.
pub fn is_speaker_label(text: &str) -> bool {
    let t = handle(text);
    t.strip_prefix("speaker ")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

const SELECT: &str = "SELECT o.seq, o.id, o.type, o.at, o.recorded_at, o.entities, o.fields, \
    o.content_key, o.supersedes, o.deleted, o.erased FROM observed o";

/// Current messages only: not deleted, not erased, and not replaced by an edit.
const CURRENT: &str = "o.type = 'message' AND o.deleted = 0 AND o.erased = 0 \
    AND NOT EXISTS (SELECT 1 FROM observed n WHERE n.supersedes = o.id)";

fn decode(r: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, Event)> {
    let entities: String = r.get(5)?;
    let fields: String = r.get(6)?;
    let bad = |e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    };
    Ok((
        r.get(0)?,
        Event {
            id: EventId::new(r.get::<_, String>(1)?),
            kind: EventType::new(r.get::<_, String>(2)?),
            at: Time(r.get(3)?),
            recorded_at: Time(r.get(4)?),
            entities: serde_json::from_str(&entities).map_err(bad)?,
            fields: serde_json::from_str(&fields).map_err(bad)?,
            content_key: r.get(7)?,
            supersedes: r.get::<_, Option<String>>(8)?.map(EventId::new),
            deleted: r.get(9)?,
            erased: r.get(10)?,
        },
    ))
}

fn records(
    c: &Connection,
    condition: &str,
    args: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<Vec<Record>> {
    let mut q = c.prepare(&format!("{SELECT} WHERE {CURRENT} AND {condition}"))?;
    let rows = q.query_map(args, decode)?;
    rows.map(|r| r.map(|(seq, e)| Record::of(seq, e))).collect()
}

/// Messages stored after `seq`, in the order they were stored, at most `limit`.
pub(crate) fn after(db: &Db, seq: i64, limit: i64) -> Result<Vec<Record>> {
    Ok(db.read_sql(|c| records(c, "o.seq > ?1 ORDER BY o.seq LIMIT ?2", &[&seq, &limit]))?)
}

/// The messages extraction passed over with `outcome` that `senders` sent, in the order
/// they were stored.
pub(crate) fn passed_over(db: &Db, senders: &[&str], outcome: &str) -> Result<Vec<Record>> {
    let senders = serde_json::to_string(senders).expect("handles are JSON");
    Ok(db.read_sql(|c| {
        records(
            c,
            "EXISTS (SELECT 1 FROM commitments_records r WHERE r.record = o.id AND r.outcome = ?1)
             AND lower(trim(json_extract(o.fields, '$.sender_id')))
                 IN (SELECT value FROM json_each(?2))
             ORDER BY o.seq",
            &[&outcome, &senders],
        )
    })?)
}

/// Which records a machine sent: the mark ingest put on each, with the overrules per
/// sender that ingest keeps (`ingest_senders`, issue #128), read as intake reads its
/// merges. None while the data folder has no such table.
pub fn automated(db: &Db) -> Result<Automated> {
    Ok(db.read_sql(|c| {
        let made: bool = c.query_row(
            "SELECT count(*) > 0 FROM sqlite_schema WHERE name = 'ingest_senders'",
            [],
            |r| r.get(0),
        )?;
        if !made {
            return Ok(Automated::default());
        }
        let mut q = c.prepare(
            "SELECT s.sender, s.automated FROM ingest_senders s
             WHERE s.automated IS NOT NULL
               AND s.version = (SELECT max(version) FROM ingest_senders WHERE sender = s.sender)",
        )?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?;
        Ok(Automated::new(rows.collect::<rusqlite::Result<Vec<_>>>()?))
    })?)
}

/// Which threads are one conversation: a thread, those above it and those below, as the
/// reply observer follows them. A chat files a reply written under a message in a thread
/// of its own, apart from the chat that message is in.
#[derive(Default)]
pub(crate) struct Conversations(BTreeMap<String, BTreeSet<String>>);

impl Conversations {
    pub(crate) fn read(db: &Db) -> Result<Conversations> {
        let lines: Vec<(String, Option<String>)> = db.read_sql(|c| {
            let mut q = c.prepare(&format!(
                "SELECT json_extract(o.fields, '$.thread_id'), json_extract(o.fields, '$.seen_via')
                 FROM observed o
                 WHERE {CURRENT} AND ifnull(json_extract(o.fields, '$.thread_id'), '') != ''"
            ))?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })?;
        let threads: HashSet<&str> = lines.iter().map(|(t, _)| t.as_str()).collect();
        let mut joined = Conversations::default();
        for (thread, seen_via) in &lines {
            let via: Vec<serde_json::Value> = seen_via
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok())
                .unwrap_or_default();
            for id in via.iter().filter_map(|v| v["native_id"].as_str()) {
                if id != thread && threads.contains(id) {
                    for (a, b) in [(id, thread.as_str()), (thread.as_str(), id)] {
                        joined.0.entry(a.into()).or_default().insert(b.into());
                    }
                }
            }
        }
        Ok(joined)
    }

    /// This thread and each one of the same conversation.
    fn of(&self, thread: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut next = vec![thread.to_owned()];
        while let Some(t) = next.pop() {
            if found.insert(t.clone()) {
                next.extend(self.0.get(&t).into_iter().flatten().cloned());
            }
        }
        found
    }
}

/// The messages of a thread's conversation made after `from` and by `to`, earliest first.
pub(crate) fn in_conversation(
    db: &Db,
    joined: &Conversations,
    thread: &str,
    from: Time,
    to: Time,
) -> Result<Vec<Record>> {
    let threads = serde_json::to_string(&joined.of(thread)).expect("ids are JSON");
    Ok(db.read_sql(|c| {
        records(
            c,
            "json_extract(o.fields, '$.thread_id') IN (SELECT value FROM json_each(?1))
             AND o.at > ?2 AND o.at <= ?3
             ORDER BY o.at, o.seq",
            &[&threads, &from.0, &to.0],
        )
    })?)
}

/// Your decisions in coding-agent sessions made after `from` and by `to`, earliest
/// first: what you typed in answer to a question the session asked (issue 135). The
/// session importer marks them; nothing else said in a session is among them.
pub(crate) fn decisions(db: &Db, from: Time, to: Time) -> Result<Vec<Record>> {
    Ok(db.read_sql(|c| {
        records(
            c,
            "json_extract(o.fields, '$.decision') = 1
             AND json_extract(o.fields, '$.is_from_self') = 1
             AND o.at > ?1 AND o.at <= ?2
             ORDER BY o.at, o.seq",
            &[&from.0, &to.0],
        )
    })?)
}

/// The coding-agent sessions that wait for your answer (#274), earliest first: of each
/// session, its latest current record, when that is the agent's question to you. The
/// session importer keeps the question a session waits on and withdraws it once you
/// answer; a question stored before it did so is followed by your answer.
pub(crate) fn waiting(db: &Db) -> Result<Vec<Record>> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(&format!(
            "{SELECT} WHERE o.seq IN (
                 SELECT seq FROM (
                     SELECT o.seq, o.fields, row_number() OVER (
                         PARTITION BY json_extract(o.fields, '$.thread_id')
                         ORDER BY o.at DESC, o.seq DESC
                     ) AS latest
                     FROM observed o
                     WHERE {CURRENT} AND json_extract(o.fields, '$.agent') IS NOT NULL
                 )
                 WHERE latest = 1
                   AND json_extract(fields, '$.is_from_self') = 0
                   AND ifnull(json_extract(fields, '$.asks'), '') != ''
             )
             ORDER BY o.at, o.seq"
        ))?;
        let rows = q.query_map([], decode)?;
        rows.map(|r| r.map(|(seq, e)| Record::of(seq, e))).collect()
    })?)
}

/// A record from a coding-agent session: the session importer names the agent.
pub(crate) fn is_session(r: &Record) -> bool {
    r.event.fields.contains_key("agent")
}

/// The messages made after `from` and by `to` that are from one of two parties to the
/// other, for an item whose record names no thread.
pub(crate) fn exchanged(
    db: &Db,
    a: &crate::item::Party,
    b: &crate::item::Party,
    from: Time,
    to: Time,
) -> Result<Vec<Record>> {
    let all = db.read_sql(|c| {
        records(
            c,
            "o.at > ?1 AND o.at <= ?2 ORDER BY o.at, o.seq",
            &[&from.0, &to.0],
        )
    })?;
    Ok(all
        .into_iter()
        .filter(|r| {
            let (from_a, to_b) = (wrote(r, a), sent_to(r, b));
            let (from_b, to_a) = (wrote(r, b), sent_to(r, a));
            (from_a && to_b) || (from_b && to_a)
        })
        .collect())
}

/// One message by id, if it is current.
pub(crate) fn one(db: &Db, id: &EventId) -> Result<Option<Record>> {
    Ok(db
        .read_sql(|c| {
            c.query_row(&format!("{SELECT} WHERE o.id = ?1"), [id.as_str()], decode)
                .optional()
        })?
        .map(|(seq, e)| Record::of(seq, e)))
}

/// The record was written or said by this party.
pub(crate) fn wrote(r: &Record, party: &crate::item::Party) -> bool {
    use crate::item::Party;
    match (&r.author, party) {
        (Author::You, Party::You) => true,
        (Author::Person(h), Party::Person { handle, .. }) => h == handle,
        (Author::Unnamed(l), Party::Unnamed { label }) => l == label,
        _ => false,
    }
}

/// The record was sent to this party. A record someone else wrote reached you.
pub(crate) fn sent_to(r: &Record, party: &crate::item::Party) -> bool {
    use crate::item::Party;
    match party {
        Party::You => r.author != Author::You,
        Party::Person { handle, .. } => r.to.iter().any(|h| h == handle),
        Party::Unnamed { .. } => false,
    }
}

/// How far a source has been read: its watermark, if it was ever read.
pub(crate) fn watermark(db: &Db, source: &str) -> Result<Option<Time>> {
    Ok(db
        .read_sql(|c| {
            c.query_row(
                "SELECT watermark FROM watermarks WHERE source = ?1",
                [source],
                |r| r.get::<_, i64>(0),
            )
            .optional()
        })?
        .map(Time))
}

/// The id the judge keeps its reading of one record for one item under, so that a
/// record read for one promise is never taken as read for another in the same thread.
pub(crate) fn for_item(record: &EventId, item: &str) -> EventId {
    EventId::new(format!("{record}~{item}"))
}

/// The id of the record a promise was made in, as the judge is given it.
pub(crate) fn promise_of(record: &EventId, item: &str) -> EventId {
    EventId::new(format!("{record}~{item}~promise"))
}

/// The texts the judge reads: a later record, and the record the promise was made in
/// with the promise's sentence first.
pub struct Texts<'a> {
    pub db: &'a Db,
}

impl judge::Texts for Texts<'_> {
    fn text(&self, record: &EventId) -> Option<(SourceId, String)> {
        let mut parts = record.as_str().splitn(3, '~');
        let id = EventId::new(parts.next()?);
        let item = parts.next()?;
        let promise = parts.next() == Some("promise");
        let found = one(self.db, &id).ok()??;
        let source = SourceId::new(found.source.clone());
        if !promise {
            return Some((source, found.text));
        }
        let sentence: String = self
            .db
            .read_sql(|c| {
                c.query_row(
                    "SELECT sentence FROM commitments_items WHERE id = ?1",
                    params![item],
                    |r| r.get(0),
                )
            })
            .ok()?;
        Some((
            source,
            format!(
                "The promise: \"{sentence}\"\n\nThe message it was made in:\n{}",
                found.text
            ),
        ))
    }
}
