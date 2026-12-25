//! Hand-off (sentence 9; design §11, the `/sync` skill): pages of records an agent read
//! through its own connectors. `rehearsal ingest --stdin` and the `ingest_records` tool
//! call [`hand_in`]; it returns the ids it stored, so the agent resends only what is
//! missing. A page is checked whole before anything is written: one malformed record
//! refuses the page.
//!
//! ```json
//! {"source": "chat", "account_id": "me@example.com",
//!  "cursor": {"position": "…", "watermark": "2026-12-08T10:00:00Z"},
//!  "records": [{"type": "message", "native_id": "…", "source_ts": "…", …,
//!               "attachments": [{"name": "…", "media_type": "…", "data": "<base64>"}]}]}
//! ```
//!
//! Record types and their fields are those of section 10: `message` (`thread_id`,
//! `sender_id`, `sender_name` when the source gives one, `recipients {to, cc}`, `subject`,
//! `body_text`, `is_from_self`, `automated` when a machine sent it, #128, and for a chat
//! message `channel_id`, #130; beside the records, a page's `people` says who each of a
//! chat's user IDs is, `{"U0MAYA": {"name": "Maya Lin", "email": "maya@example.com"}}`,
//! and its `channels` what each channel is called, `{"C0CEDAR": "cedar-survey"}`),
//! `event` (`organiser`, `start`, `end`, `all_day`, `title`, `description`, `location`,
//! `attendees`, `responses`, `recurrence`, `status`), `transaction` (`account`, `date`,
//! `amount`, `currency`, `counterparty`, `memo`, `pending`) and `document` (`title`,
//! `media_type`, `body_text`, `pages`). A document that somebody made, such as a page, a
//! merge request or a ticket, also says who: `author`, `author_name`, the `people` it
//! involves, its `link`, the `container` it is in (a repository, a folder, a space), its
//! `state` and, in words, `what` it is. Every record has `native_id` and `source_ts`, and
//! may have `edited_at`; `"deleted": true` with only those is a delete at the source.
//! An `event` sent again under its `native_id` with other details, such as another
//! `status`, is its next version. Its `start` and `end` may be local times beside its
//! `time_zone`. A page that holds every event of a calendar from one time until another
//! says so in `calendar`: an event held for that time which it leaves out was taken off.
//!
//! An agent marks a message `"automated": true` when its connector shows a machine sent
//! it: an `Auto-Submitted`, `List-Id`, `List-Unsubscribe` or `Precedence: bulk` header, or
//! a bot id. The server checks the sender's address again whatever the agent says.

use std::collections::{BTreeMap, HashMap};

use base64::Engine;
use kernel::api::Cursor;
use kernel::nouns::{Event, EventId, EventType, SourceId, Time, Value};
use privacy::{Book, On, Route, SourceScope};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sources::files::envelope::{
    self, Body, CalendarEvent, Document, Message, Origin, Recipients, Record, Transaction, hex,
};
use sources::files::{automated, quoted, time::written};

use crate::attach::{self, Attachment};
use crate::commit::{Counts, Outcome};
use crate::job::{self, Claim};
use crate::stage::{Part, Raw, Staged};
use crate::{Hooks, Identities, Ingest, IngestError, Line, Result};

/// How records handed in by an agent arrived.
pub const METHOD: &str = "agent";

/// One page handed in.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Page {
    pub source: String,
    #[serde(default)]
    pub account_id: String,
    /// Where the agent read to, if the source has a cursor.
    #[serde(default)]
    pub cursor: Option<PageCursor>,
    /// Who each user ID in a chat's records is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub people: BTreeMap<String, Profile>,
    /// What each channel in a chat's records is called.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channels: BTreeMap<String, String>,
    /// The time for which the page holds the whole calendar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<Whole>,
    pub records: Vec<serde_json::Value>,
}

/// Every event in scope that starts from `from` until `to` is on the page.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Whole {
    pub from: String,
    pub to: String,
}

/// What the connector's user lookup says of a chat's user ID.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Profile {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct PageCursor {
    pub position: String,
    pub watermark: String,
}

/// What became of one record of the page, in page order.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StoredId {
    pub native_id: String,
    /// The record it is now; `None` if nothing was stored.
    pub id: Option<EventId>,
    pub outcome: Outcome,
    /// The records read from its attachments.
    pub children: Vec<EventId>,
}

/// What a page did.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HandedIn {
    pub source: SourceId,
    pub stored: Vec<StoredId>,
    pub counts: Counts,
}

/// Check a page and stage it. Nothing is written.
pub fn stage(ingest: &Ingest, page: &Page, now: Time) -> Result<Part> {
    let source = SourceId::new(page.source.as_str());
    let scope = may_hand_in(ingest, &source)?;
    let addresses = addresses(ingest, page, &scope)?;
    let start = ingest.cursor(&source)?;
    let end = match &page.cursor {
        None => None,
        Some(c) => Some(Cursor {
            source: source.clone(),
            position: c.position.clone(),
            watermark: Time::parse(&c.watermark)
                .map_err(|e| IngestError::Invalid(format!("the page's cursor: {e}")))?,
        }),
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut staged = Vec::with_capacity(page.records.len());
    for (n, item) in page.records.iter().enumerate() {
        let s = stage_item(ingest, page, &addresses, item, now, &mut seen)
            .map_err(|why| IngestError::Invalid(format!("record {}: {why}", n + 1)))?;
        staged.push(s);
    }
    if let Some(whole) = &page.calendar {
        taken_off(ingest, page, whole, now, &mut staged)?;
    }
    Ok(Part {
        source,
        staged,
        start,
        end,
    })
}

/// Stage what a page with the whole calendar says of the events it leaves out: they were
/// taken off it. One that is on it again after that was put back.
fn taken_off(
    ingest: &Ingest,
    page: &Page,
    whole: &Whole,
    now: Time,
    staged: &mut Vec<Staged>,
) -> Result<()> {
    let bound = |text: &str| {
        written(text, None).map_err(|e| IngestError::Invalid(format!("the page's calendar: {e}")))
    };
    let (from, to) = (bound(&whole.from)?, bound(&whole.to)?);
    // A whole day has no time, so its date tells.
    let date = |text: &str| text.get(..10).unwrap_or_default().to_owned();
    let (first, end) = (date(&whole.from), date(&whole.to));
    let covers = |start: &str| match Time::parse(start) {
        Ok(at) => from <= at && at < to,
        Err(_) => first.as_str() <= start && start < end.as_str(),
    };
    let held: Vec<(String, Option<String>, bool)> = ingest.db.read_sql(|c| {
        c.prepare(
            "SELECT l.native, json_extract(o.fields, '$.start'), o.deleted
             FROM ingest_lines l JOIN observed o ON o.id = l.record
             WHERE l.source = ?1 AND l.account = ?2 AND o.type = 'event' AND o.erased = 0
             AND NOT EXISTS (SELECT 1 FROM observed v WHERE v.supersedes = o.id)",
        )?
        .query_map([&page.source, &page.account_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect()
    })?;
    let on_page: HashMap<String, usize> = staged
        .iter()
        .enumerate()
        .map(|(n, s)| (s.line.native_id.clone(), n))
        .collect();
    for (native_id, start, deleted) in held {
        match on_page.get(&native_id) {
            // Put back now, whatever it says of when it last changed.
            Some(n) if deleted => staged[*n].record.at = now,
            None if !deleted && start.is_some_and(|start| covers(&start)) => {
                staged.push(gone(ingest, page, "event", native_id, now, now));
            }
            _ => {}
        }
    }
    Ok(())
}

/// A record that is no longer at its source.
fn gone(
    ingest: &Ingest,
    page: &Page,
    kind: &str,
    native_id: String,
    at: Time,
    now: Time,
) -> Staged {
    let line = Line {
        source: page.source.clone(),
        account_id: page.account_id.clone(),
        native_id,
    };
    let fields = [
        ("seen_via", serde_json::json!([line]).to_string()),
        ("fetched_at", now.to_string()),
        ("method", METHOD.into()),
    ];
    let record = Event {
        id: EventId::new(""),
        kind: EventType::new(kind),
        at,
        recorded_at: Time::EARLIEST,
        entities: Vec::new(),
        fields: fields
            .into_iter()
            .map(|(name, value)| (name.into(), Value::Text(value)))
            .collect(),
        content_key: None,
        supersedes: None,
        deleted: true,
        erased: false,
    };
    ingest.staged(record, line, Raw::None, true)
}

/// Hand in one page: check it, then store it as one sync of its source. Returns what
/// became of each record, in page order.
pub fn hand_in(db: &store::Db, page: &Page, hooks: &dyn Hooks, now: Time) -> Result<HandedIn> {
    let ingest = Ingest::open(db)?;
    let mut part = stage(&ingest, page, now)?;
    ingest.derive(&mut part, hooks, now);
    let source = part.source.clone();
    let lease = match job::claim(db, &source, now)? {
        Claim::Taken(lease) => lease,
        Claim::Busy => {
            return Err(IngestError::Refused(format!(
                "a sync of {source} is running; hand the page in again when it ends"
            )));
        }
    };
    let result = ingest
        .batch(vec![part])
        .and_then(|batch| ingest.commit(&batch, hooks, now));
    job::finish(
        db,
        lease,
        result.as_ref().map(|_| ()).map_err(ToString::to_string),
        now,
    )?;
    let committed = result?;
    let counts = committed.counts.get(&source).copied().unwrap_or_default();
    Ok(HandedIn {
        source,
        stored: committed
            .done
            .into_iter()
            .map(|d| StoredId {
                native_id: d.line.native_id,
                id: d.id,
                outcome: d.outcome,
                children: d.children,
            })
            .collect(),
        counts,
    })
}

fn may_hand_in(ingest: &Ingest, source: &SourceId) -> Result<SourceScope> {
    let scope = Book::open(ingest.db())?.get(source)?.ok_or_else(|| {
        IngestError::Refused(format!(
            "there is no source {source}; add it first: rehearsal scope add {source}"
        ))
    })?;
    scope
        .may_read(Route::Handoff)
        .map_err(IngestError::Refused)?;
    Ok(scope)
}

/// The email address to keep in place of each user ID the page says one for, so that a
/// person's chat and their mail are one person. An ID your scope or a card already names
/// stays as it is, and so does your own.
fn addresses(
    ingest: &Ingest,
    page: &Page,
    scope: &SourceScope,
) -> Result<BTreeMap<String, String>> {
    if page.people.is_empty() {
        return Ok(BTreeMap::new());
    }
    let links = Identities::open(ingest.db())?.links()?;
    let named = |id: &str| {
        let mut rules = scope.allow.iter().chain(&scope.block);
        id == privacy::handle(&page.account_id)
            || rules.any(|r| r.on == On::Person && r.value == id)
            || links.iter().any(|(h, e)| h == id && e.is_some())
    };
    let people = page.people.iter().filter_map(|(id, p)| {
        let email = privacy::handle(p.email.as_deref()?);
        let whole = email.contains('@') && !email.contains(' ');
        (whole && !named(&privacy::handle(id))).then(|| (id.clone(), email))
    });
    Ok(people.collect())
}

/// Name the people of a message as the page's `people` does, and its channel as
/// `channels` does. It runs on the finished envelope, so a record keeps the key its user
/// IDs give and is the one the app's own reader stores.
fn name_people(e: &mut Event, page: &Page, addresses: &BTreeMap<String, String>) {
    let held = |e: &Event, field: &str| -> Option<String> {
        e.fields.get(field)?.as_text().map(str::to_owned)
    };
    let name = |id: &str| {
        let name = page.people.get(id)?.name.as_deref()?.trim();
        (!name.is_empty()).then_some(name)
    };
    if let Some(sender) = held(e, "sender_id") {
        if let Some(name) = name(&sender) {
            e.fields
                .entry("sender_name".into())
                .or_insert_with(|| Value::Text(name.into()));
        }
        if let Some(address) = addresses.get(&sender) {
            e.fields
                .insert("sender_id".into(), Value::Text(address.clone()));
        }
    }
    if let Some(mut to) =
        held(e, "recipients").and_then(|json| serde_json::from_str::<Recipients>(&json).ok())
    {
        for id in to.to.iter_mut().chain(&mut to.cc) {
            if let Some(address) = addresses.get(id) {
                id.clone_from(address);
            }
        }
        let json = serde_json::json!(to).to_string();
        e.fields.insert("recipients".into(), Value::Text(json));
    }
    let channel = held(e, "channel_id").and_then(|id| page.channels.get(&id));
    if let Some(name) = channel.map(|n| n.trim()).filter(|n| !n.is_empty()) {
        e.fields
            .insert("channel_name".into(), Value::Text(name.into()));
    }
    let body = held(e, "body_text").unwrap_or_default();
    let mentions: BTreeMap<&str, &str> = page
        .people
        .keys()
        .filter(|id| body.contains(&format!("<@{id}>")))
        .filter_map(|id| Some((id.as_str(), name(id)?)))
        .collect();
    if !mentions.is_empty() {
        let json = serde_json::json!(mentions).to_string();
        e.fields.insert(quoted::MENTIONS.into(), Value::Text(json));
    }
}

type Fields<'a> = &'a serde_json::Map<String, serde_json::Value>;

fn string(item: Fields, name: &str) -> Result<String, String> {
    match item.get(name) {
        Some(serde_json::Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(format!("`{name}` is not text")),
        None => Err(format!("`{name}` is missing")),
    }
}

fn optional(item: Fields, name: &str) -> Result<Option<String>, String> {
    match item.get(name) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(_) => string(item, name).map(Some),
    }
}

fn flag(item: Fields, name: &str) -> Result<bool, String> {
    match item.get(name) {
        None | Some(serde_json::Value::Null) => Ok(false),
        Some(serde_json::Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("`{name}` is not true or false")),
    }
}

fn time(item: Fields, name: &str) -> Result<Time, String> {
    let text = string(item, name)?;
    Time::parse(&text).map_err(|e| format!("`{name}`: {e}"))
}

fn list(item: Fields, name: &str) -> Result<Vec<String>, String> {
    match item.get(name) {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(xs)) => xs
            .iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("`{name}` holds something that is not text"))
            })
            .collect(),
        Some(_) => Err(format!("`{name}` is not a list")),
    }
}

fn body(kind: &str, item: Fields) -> Result<Body, String> {
    Ok(match kind {
        "message" => {
            let recipients = match item.get("recipients") {
                None | Some(serde_json::Value::Null) => Recipients::default(),
                Some(serde_json::Value::Object(r)) => Recipients {
                    to: list(r, "to")?,
                    cc: list(r, "cc")?,
                },
                Some(_) => return Err("`recipients` is not {to, cc}".into()),
            };
            Body::Message(Message {
                thread_id: optional(item, "thread_id")?.unwrap_or_default(),
                sender_id: string(item, "sender_id")?,
                sender_name: optional(item, "sender_name")?,
                recipients,
                subject: optional(item, "subject")?,
                body_text: string(item, "body_text")?,
                is_from_self: flag(item, "is_from_self")?,
                automated: flag(item, "automated")?.then(|| automated::AGENT.to_owned()),
                channel_id: optional(item, "channel_id")?,
            })
        }
        "event" => {
            let responses: BTreeMap<String, String> = match item.get("responses") {
                None | Some(serde_json::Value::Null) => BTreeMap::new(),
                Some(serde_json::Value::Object(r)) => r
                    .iter()
                    .map(|(k, v)| {
                        v.as_str()
                            .map(|s| (k.clone(), s.to_owned()))
                            .ok_or_else(|| {
                                "`responses` holds something that is not text".to_owned()
                            })
                    })
                    .collect::<Result<_, _>>()?,
                Some(_) => return Err("`responses` is not a map".into()),
            };
            let all_day = flag(item, "all_day")?;
            let zone = optional(item, "time_zone")?;
            let at = |name: &str| -> Result<Option<Time>, String> {
                let Some(text) = optional(item, name)? else {
                    return Ok(None);
                };
                let read = match text.get(..10) {
                    // Its day, whatever the zone.
                    Some(day) if all_day => Time::parse(&format!("{day}T00:00:00Z")),
                    _ => written(&text, zone.as_deref()),
                };
                read.map(Some).map_err(|e| format!("`{name}`: {e}"))
            };
            let title = string(item, "title")?;
            // Outlook writes a cancelled meeting so, and its lists often give no status.
            let called_off = ["canceled:", "cancelled:"]
                .iter()
                .any(|c| title.to_lowercase().starts_with(c));
            let status =
                optional(item, "status")?.or_else(|| called_off.then(|| "cancelled".to_owned()));
            Body::Event(CalendarEvent {
                organiser: string(item, "organiser")?,
                start: at("start")?.ok_or("`start` is missing")?,
                end: at("end")?,
                all_day,
                title,
                description: optional(item, "description")?,
                location: optional(item, "location")?,
                attendees: list(item, "attendees")?,
                responses,
                recurrence: optional(item, "recurrence")?,
                // A page does not say which sittings of a repeating event are off.
                exdates: None,
                time_zone: None,
                sitting: None,
                status,
            })
        }
        "transaction" => {
            let amount = sources::files::decimal::parse(&string(item, "amount")?, false)
                .map_err(|e| format!("`amount`: {e}"))?;
            Body::Transaction(Transaction {
                account: string(item, "account")?,
                date: string(item, "date")?,
                amount,
                currency: optional(item, "currency")?,
                counterparty: string(item, "counterparty")?,
                memo: optional(item, "memo")?,
                pending: flag(item, "pending")?,
                source_line: 0,
            })
        }
        "document" => {
            let text = string(item, "body_text")?;
            Body::Document(Document {
                sha256: hex(&Sha256::digest(said(item, &text)?.as_bytes())),
                media_type: optional(item, "media_type")?.unwrap_or_else(|| "text/plain".into()),
                title: optional(item, "title")?,
                body_text: text,
                pages: item
                    .get("pages")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32,
            })
        }
        other => {
            return Err(format!(
                "`type` is `{other}`; a record is a message, event, transaction or document"
            ));
        }
    })
}

/// What tells one document from another. A file is its bytes. Two merge requests can have
/// the same few words, and one says something new when only its state changes.
fn said(item: Fields, text: &str) -> Result<String, String> {
    let Some(author) = optional(item, "author")? else {
        return Ok(text.to_owned());
    };
    let mut parts = vec![string(item, "native_id")?, author, text.to_owned()];
    for name in ["title", "container", "state"] {
        parts.push(optional(item, name)?.unwrap_or_default());
    }
    Ok(serde_json::json!(parts).to_string())
}

/// Who made a document and what it is, for one that names its author. The fields have the
/// names a message has, so scope, people and erasing read them as they do a message's.
fn made_by(e: &mut Event, item: Fields, account: &str) -> Result<(), String> {
    let people = list(item, "people")?;
    let mut keep = |field: &str, value: Option<String>| {
        if let Some(value) = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
            e.fields.insert(field.into(), Value::Text(value));
        }
    };
    keep("link", optional(item, "link")?);
    keep("container", optional(item, "container")?);
    keep("status", optional(item, "state")?);
    keep("what", optional(item, "what")?);
    let Some(author) = optional(item, "author")? else {
        return Ok(());
    };
    let author = privacy::handle(&author);
    if author.is_empty() {
        return Err("`author` is empty".into());
    }
    keep("sender_name", optional(item, "author_name")?);
    let to: Vec<String> = people
        .iter()
        .map(|p| privacy::handle(p))
        .filter(|p| !p.is_empty() && *p != author)
        .collect();
    let to = serde_json::json!(Recipients { to, cc: vec![] }).to_string();
    e.fields.insert("recipients".into(), Value::Text(to));
    let mine = author == privacy::handle(account);
    e.fields.insert("is_from_self".into(), Value::Bool(mine));
    e.fields.insert("sender_id".into(), Value::Text(author));
    Ok(())
}

fn stage_item(
    ingest: &Ingest,
    page: &Page,
    addresses: &BTreeMap<String, String>,
    item: &serde_json::Value,
    now: Time,
    seen: &mut HashMap<String, usize>,
) -> Result<Staged, String> {
    let fields = item.as_object().ok_or("it is not an object")?;
    let kind = string(fields, "type")?;
    let native_id = string(fields, "native_id")?;
    if native_id.is_empty() {
        return Err("`native_id` is empty".into());
    }
    let source_ts = time(fields, "source_ts")?;
    let line = Line {
        source: page.source.clone(),
        account_id: page.account_id.clone(),
        native_id: native_id.clone(),
    };
    if flag(fields, "deleted")? {
        return Ok(gone(ingest, page, &kind, native_id, source_ts, now));
    }

    let edited_at = match fields.get("edited_at") {
        None | Some(serde_json::Value::Null) => None,
        Some(_) => Some(time(fields, "edited_at")?),
    };
    let attachments = match fields.get("attachments") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(serde_json::Value::Array(xs)) => xs
            .iter()
            .map(|a| {
                let a = a.as_object().ok_or("an attachment is not an object")?;
                let data = string(a, "data")?;
                Ok(Attachment {
                    name: string(a, "name")?,
                    media_type: optional(a, "media_type")?.unwrap_or_default(),
                    data: base64::engine::general_purpose::STANDARD
                        .decode(data.as_bytes())
                        .map_err(|e| format!("attachment data is not base64: {e}"))?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
        Some(_) => return Err("`attachments` is not a list".into()),
    };
    // The raw item: the record as handed in, without its attachments, which are kept
    // one by one.
    let mut raw_item = fields.clone();
    raw_item.remove("attachments");
    let raw = serde_json::to_vec(&raw_item).expect("JSON writes");
    let record = Record {
        source_ts,
        account_id: page.account_id.clone(),
        native_id,
        edited_at,
        body: body(&kind, fields)?,
    };
    let n = seen.entry(record.content_key()).or_insert(0);
    let occurrence = *n;
    *n += 1;
    let mut e = envelope::envelope(
        record,
        occurrence,
        &Origin {
            source: page.source.clone(),
            fetched_at: now,
            raw_ref: format!("blob://{}", hex(&Sha256::digest(&raw))),
        },
    );
    if kind == "document" {
        made_by(&mut e, fields, &page.account_id)?;
    }
    name_people(&mut e, page, addresses);
    e.fields.insert("method".into(), Value::Text(METHOD.into()));
    let mut staged = ingest.staged(e, line.clone(), Raw::Bytes(raw), false);
    if !attachments.is_empty() {
        let mut listed = Vec::new();
        for a in &attachments {
            let (entry, children) = attach::read(ingest, &line, a, now);
            listed.push(entry);
            staged.children.extend(children);
        }
        staged.record.fields.insert(
            "attachments".into(),
            Value::Text(serde_json::Value::Array(listed).to_string()),
        );
    }
    Ok(staged)
}
