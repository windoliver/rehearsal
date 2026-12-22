//! The one envelope of section 10, carried by a kernel [`Event`], and the content keys
//! that give a record its identity whatever route it came by.
//!
//! An event already has the envelope's `id`, `content_key`, `supersedes`, `type`,
//! `source_ts` (as `at`), `recorded_at` and `deleted`. Every other envelope field goes in
//! the event's `fields` under its envelope name. A field that holds a list or a map
//! (`seen_via`, `recipients`, `attendees`, `responses`, `exdates`) is stored as JSON text,
//! so the kernel's three value types carry it without loss.
//!
//! A message a machine sent carries `automated: true` and `automated_by`, the reason in
//! words ([`automated`](super::automated), issue #128). The mark is not part of the content
//! key: the same message is one record whichever route it came by.

use std::collections::BTreeMap;

use kernel::nouns::{EntityId, Event, EventId, EventType, Time, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::automated;
use super::decimal;
use super::time;

/// How every record from a file arrived.
pub const METHOD: &str = "export";

/// One route by which a record arrived.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenVia {
    pub source: String,
    pub account_id: String,
    pub native_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipients {
    pub to: Vec<String>,
    pub cc: Vec<String>,
}

/// One item an importer read from a file, before it is put in the envelope.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// The source time: when it was sent, posted, changed or written.
    pub source_ts: Time,
    /// The account or mailbox the file belongs to, if the file says.
    pub account_id: String,
    /// The file's own id for the item, or where in the file it is.
    pub native_id: String,
    pub edited_at: Option<Time>,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Message(Message),
    Event(CalendarEvent),
    Transaction(Transaction),
    Document(Document),
    /// A row read through a pack's column mapping.
    Mapped(Mapped),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub thread_id: String,
    pub sender_id: String,
    /// The name the message gives its sender, "Maya Lin" in `Maya Lin <maya@example.org>`.
    pub sender_name: Option<String>,
    pub recipients: Recipients,
    pub subject: Option<String>,
    pub body_text: String,
    pub is_from_self: bool,
    /// Why the reader takes it for a machine's: a header, a bot id, the agent's mark. The
    /// envelope also marks a no-reply or bot sender address by itself.
    pub automated: Option<String>,
    /// The chat channel a message's thread is in, when a source says (#130).
    pub channel_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CalendarEvent {
    pub organiser: String,
    pub start: Time,
    pub end: Option<Time>,
    /// A date with no time of day; `start` is its midnight, UTC.
    pub all_day: bool,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub attendees: Vec<String>,
    /// Each attendee's answer, as the file states it.
    pub responses: BTreeMap<String, String>,
    pub recurrence: Option<String>,
    /// The sittings taken out of a repeating event, each a time, or a date alone. None
    /// when the source does not say which are off, or what it says cannot be read: an
    /// empty list says that none is.
    pub exdates: Option<Vec<String>>,
    /// The time zone (IANA) a repeating event repeats in.
    pub time_zone: Option<String>,
    /// Set when this is one sitting of a repeating event, changed or cancelled.
    pub sitting: Option<Sitting>,
    pub status: Option<String>,
}

/// Which sitting of a repeating event a record is.
#[derive(Clone, Debug, PartialEq)]
pub struct Sitting {
    /// The source's own id for the repeating event.
    pub series_id: String,
    /// When it would start by the event's rule: a time, or a date alone.
    pub original_start: String,
}

impl Sitting {
    pub(crate) fn put(&self, fields: &mut BTreeMap<String, Value>) {
        for (name, value) in [
            ("series_id", &self.series_id),
            ("original_start", &self.original_start),
        ] {
            fields.insert(name.into(), Value::Text(value.clone()));
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transaction {
    pub account: String,
    /// The date the account shows, `YYYY-MM-DD`.
    pub date: String,
    /// Signed, as a decimal string; never a float.
    pub amount: String,
    pub currency: Option<String>,
    pub counterparty: String,
    pub memo: Option<String>,
    pub pending: bool,
    /// The line of the file it was read from.
    pub source_line: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// The hash of the file's bytes.
    pub sha256: String,
    pub media_type: String,
    pub title: Option<String>,
    pub body_text: String,
    pub pages: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mapped {
    pub event_type: String,
    pub entities: Vec<EntityId>,
    pub fields: BTreeMap<String, Value>,
    /// The values that identify the row, in the order the mapping names them.
    pub key: Vec<String>,
}

impl Record {
    /// The record's type in the envelope.
    pub fn kind(&self) -> &str {
        match &self.body {
            Body::Message(_) => "message",
            Body::Event(_) => "event",
            Body::Transaction(_) => "transaction",
            Body::Document(_) => "document",
            Body::Mapped(m) => &m.event_type,
        }
    }

    /// The content key as section 10 defines it.
    pub fn content_key(&self) -> String {
        match &self.body {
            Body::Message(m) => {
                message_key(&m.sender_id, &m.recipients, self.source_ts, &m.body_text)
            }
            Body::Event(e) => event_key(&e.organiser, e.start, e.all_day, &e.title),
            Body::Transaction(t) => {
                transaction_key(&t.account, &t.date, &t.amount, &t.counterparty)
            }
            Body::Document(d) => document_key(&d.sha256),
            Body::Mapped(m) => {
                let mut parts = vec![serde_json::Value::from(m.event_type.as_str())];
                parts.extend(m.key.iter().map(|v| serde_json::Value::from(v.as_str())));
                key_text(parts)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Content keys (section 10). A key is a JSON array: the record type, then its parts.

fn key_text(parts: Vec<serde_json::Value>) -> String {
    serde_json::Value::Array(parts).to_string()
}

/// A content key with one more part after its own: what tells two records with the same
/// parts apart.
pub(crate) fn key_with(key: &str, part: &str) -> String {
    let mut parts: Vec<serde_json::Value> =
        serde_json::from_str(key).expect("a content key is a JSON array");
    parts.push(part.into());
    key_text(parts)
}

/// A message: sender, recipients, sent time to the minute and normalised body.
pub fn message_key(sender: &str, recipients: &Recipients, sent: Time, body: &str) -> String {
    let mut to: Vec<String> = recipients
        .to
        .iter()
        .chain(&recipients.cc)
        .map(|r| handle(r))
        .filter(|r| !r.is_empty())
        .collect();
    to.sort();
    to.dedup();
    key_text(vec![
        "message".into(),
        handle(sender).into(),
        to.into(),
        time::minute(sent).into(),
        normalise_body(body).into(),
    ])
}

/// A transaction: account, date, signed amount and counterparty.
pub fn transaction_key(account: &str, date: &str, amount: &str, counterparty: &str) -> String {
    key_text(vec![
        "transaction".into(),
        handle(account).into(),
        date.into(),
        decimal::canonical(amount).into(),
        handle(counterparty).into(),
    ])
}

/// A calendar event: organiser, start and title.
pub fn event_key(organiser: &str, start: Time, all_day: bool, title: &str) -> String {
    let start = if all_day {
        time::date(start)
    } else {
        time::minute(start)
    };
    key_text(vec![
        "event".into(),
        handle(organiser).into(),
        start.into(),
        handle(title).into(),
    ])
}

/// A document: the hash of its bytes.
pub fn document_key(sha256: &str) -> String {
    key_text(vec!["document".into(), sha256.into()])
}

/// The id of a record: the hash of its content key.
pub fn id_of(content_key: &str) -> String {
    hex(&Sha256::digest(content_key.as_bytes()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An address, a name, an account or a title, as a key part: lower case, with runs of
/// space made one.
pub fn handle(text: &str) -> String {
    squash(text).to_lowercase()
}

/// A body as a key part: marks that do not print are dropped, every run of space (line
/// breaks too) is one space, and the ends are trimmed. Case is kept.
pub fn normalise_body(text: &str) -> String {
    squash(text)
}

fn squash(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text
        .chars()
        .filter(|c| !is_format_mark(*c))
        .collect::<String>()
        .split(|c: char| c.is_whitespace())
        .filter(|w| !w.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Direction marks, zero-width spaces and the byte-order mark: exporters add them, and
/// they change nothing a reader sees.
fn is_format_mark(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}' | '\u{feff}'
    )
}

// ---------------------------------------------------------------------------
// Into the envelope

/// What a file adds to every record read from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub source: String,
    pub fetched_at: Time,
    /// `blob://<sha256 of the file>`.
    pub raw_ref: String,
}

/// Put a record in the envelope. `occurrence` counts earlier records of the same file
/// with the same key: the second identical coffee of a day is a second record.
pub fn envelope(record: Record, occurrence: usize, origin: &Origin) -> Event {
    let mut key = record.content_key();
    if occurrence > 0 {
        let mut parts: Vec<serde_json::Value> =
            serde_json::from_str(&key).expect("a content key is a JSON array");
        parts.push((occurrence + 1).into());
        key = key_text(parts);
    }
    let kind = record.kind().to_owned();
    let mut fields: BTreeMap<String, Value> = BTreeMap::new();
    let text = |s: &str| Value::Text(s.to_owned());
    let json = |v: serde_json::Value| Value::Text(v.to_string());
    fields.insert("version".into(), Value::Number(1.0));
    fields.insert("method".into(), text(METHOD));
    fields.insert("untrusted_content".into(), Value::Bool(true));
    fields.insert(
        "seen_via".into(),
        json(serde_json::json!([SeenVia {
            source: origin.source.clone(),
            account_id: record.account_id.clone(),
            native_id: record.native_id.clone(),
        }])),
    );
    fields.insert("fetched_at".into(), text(&origin.fetched_at.to_string()));
    fields.insert("raw_ref".into(), text(&origin.raw_ref));
    if let Some(edited) = record.edited_at {
        fields.insert("edited_at".into(), text(&edited.to_string()));
    }
    let mut entities = Vec::new();
    match record.body {
        Body::Message(m) => {
            fields.insert("thread_id".into(), text(&m.thread_id));
            fields.insert("sender_id".into(), text(&m.sender_id));
            let named = m.sender_name.as_deref().map(str::trim);
            if let Some(name) = named.filter(|n| !n.is_empty() && handle(n) != handle(&m.sender_id))
            {
                fields.insert("sender_name".into(), text(name));
            }
            fields.insert(
                "recipients".into(),
                json(serde_json::to_value(&m.recipients).expect("recipients serialise")),
            );
            fields.insert("body_text".into(), text(&m.body_text));
            fields.insert("is_from_self".into(), Value::Bool(m.is_from_self));
            if let Some(s) = &m.subject {
                fields.insert("subject".into(), text(s));
            }
            let why = m
                .automated
                .clone()
                .or_else(|| automated::by_address(&m.sender_id).map(str::to_owned))
                .or_else(|| automated::by_subject(m.subject.as_deref()?).map(str::to_owned));
            if let Some(why) = why {
                fields.insert("automated".into(), Value::Bool(true));
                fields.insert("automated_by".into(), text(&why));
            }
            if let Some(c) = &m.channel_id {
                fields.insert("channel_id".into(), text(c));
            }
        }
        Body::Event(e) => {
            fields.insert("sender_id".into(), text(&e.organiser));
            fields.insert("title".into(), text(&e.title));
            let at = |t: Time| {
                if e.all_day {
                    time::date(t)
                } else {
                    t.to_string()
                }
            };
            fields.insert("start".into(), text(&at(e.start)));
            if let Some(end) = e.end {
                fields.insert("end".into(), text(&at(end)));
            }
            fields.insert("all_day".into(), Value::Bool(e.all_day));
            fields.insert("attendees".into(), json(serde_json::json!(e.attendees)));
            fields.insert("responses".into(), json(serde_json::json!(e.responses)));
            for (name, value) in [
                ("body_text", &e.description),
                ("location", &e.location),
                ("recurrence", &e.recurrence),
                ("time_zone", &e.time_zone),
                ("status", &e.status),
            ] {
                if let Some(v) = value {
                    fields.insert(name.into(), text(v));
                }
            }
            if let Some(off) = &e.exdates {
                fields.insert("exdates".into(), json(serde_json::json!(off)));
            }
            if let Some(sitting) = &e.sitting {
                sitting.put(&mut fields);
            }
        }
        Body::Transaction(t) => {
            fields.insert("account".into(), text(&t.account));
            fields.insert("date".into(), text(&t.date));
            fields.insert("amount".into(), text(&t.amount));
            fields.insert("counterparty".into(), text(&t.counterparty));
            fields.insert("pending".into(), Value::Bool(t.pending));
            fields.insert("source_line".into(), Value::Number(t.source_line as f64));
            if let Some(c) = &t.currency {
                fields.insert("currency".into(), text(c));
            }
            if let Some(m) = &t.memo {
                fields.insert("memo".into(), text(m));
            }
        }
        Body::Document(d) => {
            fields.insert("sha256".into(), text(&d.sha256));
            fields.insert("media_type".into(), text(&d.media_type));
            fields.insert("body_text".into(), text(&d.body_text));
            fields.insert("pages".into(), Value::Number(f64::from(d.pages)));
            if let Some(t) = &d.title {
                fields.insert("title".into(), text(t));
            }
        }
        Body::Mapped(m) => {
            entities = m.entities;
            for (name, value) in m.fields {
                fields.insert(name, value);
            }
        }
    }
    Event {
        id: EventId::new(id_of(&key)),
        kind: EventType::new(kind),
        at: record.source_ts,
        recorded_at: Time::EARLIEST,
        entities,
        fields,
        content_key: Some(key),
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_that_differ_only_in_spacing_and_marks_have_one_key() {
        let r = Recipients {
            to: vec!["Sam@Example.com".into()],
            cc: vec![],
        };
        let t = Time::parse("2026-12-08T10:43:12Z").unwrap();
        let later_same_minute = Time::parse("2026-12-08T10:43:59Z").unwrap();
        let a = message_key("ada@example.org", &r, t, "Hi Sam,\r\n\r\nThursday?\r\n");
        let b = message_key(
            " ADA@example.org",
            &r,
            later_same_minute,
            "\u{feff}Hi Sam,\n Thursday? ",
        );
        assert_eq!(a, b);
        let next_minute = Time::parse("2026-12-08T10:44:00Z").unwrap();
        assert_ne!(
            a,
            message_key("ada@example.org", &r, next_minute, "Hi Sam, Thursday?")
        );
        assert_ne!(
            a,
            message_key("ada@example.org", &r, t, "hi sam, thursday?")
        );
    }

    #[test]
    fn a_transaction_key_reads_the_amount_as_a_number_written_in_decimal() {
        let a = transaction_key("00001234", "2026-12-08", "-12.50", "CORNER  BAKERY");
        let b = transaction_key("00001234", "2026-12-08", "-12.5", "Corner Bakery");
        assert_eq!(a, b);
        assert_ne!(
            a,
            transaction_key("00001234", "2026-12-08", "12.50", "Corner Bakery")
        );
        assert_ne!(
            a,
            transaction_key("00001234", "2026-12-09", "-12.50", "Corner Bakery")
        );
    }
}
