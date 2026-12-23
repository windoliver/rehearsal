//! One configured source identifies one account and one container. Walk all
//! pages in a batch before returning the cursor to ingest, which commits it
//! alongside the records. Failure partway through leaves the old cursor intact.
mod google;
mod graph;
mod imessage;
pub mod link;
mod mcp;
mod other;
mod sessions;
mod transport;
pub(crate) mod zones;
pub use transport::{Http, Request, Response, Transport};

use crate::files::calendar::exclusions_in;
use crate::files::envelope::{
    self, Body, CalendarEvent, Message, Origin, Recipients, Record, Sitting, handle,
};
use kernel::{
    api::{Cursor, Page, Source, SourceError},
    nouns::{Event, Time, Value},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::{cell::Cell, collections::BTreeSet};
use url::Url;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Handoff,
    Gmail,
    Calendar,
    Imessage,
    Simplefin,
    Slack,
    GraphMail,
    GraphCalendar,
    Teams,
    Whatsapp,
    Mcp,
    Link,
    /// Claude Code and Codex session logs in one project folder (issue 135).
    AgentSessions,
}
impl Kind {
    pub fn scope(self) -> &'static str {
        match self {
            Self::Gmail => "https://www.googleapis.com/auth/gmail.readonly",
            Self::Calendar => "https://www.googleapis.com/auth/calendar.readonly",
            Self::GraphMail => "offline_access Mail.Read",
            Self::GraphCalendar => "offline_access Calendars.Read",
            Self::Teams => "offline_access Chat.Read",
            Self::Slack => {
                "channels:history groups:history im:history mpim:history im:read search:read"
            }
            _ => "",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Handoff => "Hand-off",
            Self::Gmail => "Gmail",
            Self::Calendar => "Google Calendar",
            Self::Imessage => "iMessage",
            Self::Simplefin => "SimpleFIN",
            Self::Slack => "Slack",
            Self::GraphMail => "Outlook",
            Self::GraphCalendar => "Microsoft Calendar",
            Self::Teams => "Teams",
            Self::Whatsapp => "WhatsApp bridge",
            Self::Mcp => "MCP",
            Self::Link => "Link",
            Self::AgentSessions => "Coding-agent sessions",
        }
    }
    pub fn oauth(self) -> bool {
        !self.scope().is_empty() && self != Self::Slack
    }
}

/// Kept only in the server's private credential file. Never serialize it to a view.
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub kind: Kind,
    pub account: String,
    pub container: String,
    pub address: String,
    pub token: String,
    pub tool: String,
    pub opt_in: bool,
    pub client_id: String,
    pub client_secret: String,
    pub refresh: String,
    pub expires: i64,
}
impl Config {
    pub fn validate(&self) -> Result<(), String> {
        use Kind::*;
        if matches!(
            self.kind,
            Slack | GraphMail | GraphCalendar | Teams | Calendar | Whatsapp
        ) && (self.container.trim().is_empty() || matches!(self.container.as_str(), "." | ".."))
        {
            return Err("Choose one calendar, folder, channel or chat ID.".into());
        }
        match self.kind {
            Whatsapp if !self.opt_in => {
                Err("Opt in to the bridge only if you accept the risk of an account ban.".into())
            }
            Mcp if !mcp::allowed(&self.tool) => Err("Choose a listed read-only MCP tool.".into()),
            Whatsapp | Mcp | Simplefin => {
                let u = Url::parse(&self.address).map_err(|_| "Check the connector address.")?;
                let local = matches!(u.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
                if !(u.scheme() == "https"
                    || (local && u.scheme() == "http" && self.kind != Simplefin))
                    || (self.kind != Simplefin
                        && (!u.username().is_empty() || u.password().is_some()))
                {
                    return Err("Use HTTPS or a local bridge with a separate token.".into());
                }
                Ok(())
            }
            Link => link::public_url(&self.address).map(|_| ()),
            AgentSessions => {
                let folder = std::path::Path::new(&self.container);
                if folder.is_absolute() && folder.parent().is_some() {
                    Ok(())
                } else {
                    Err("Enter the full path of one project folder.".into())
                }
            }
            _ => Ok(()),
        }
    }
}

pub struct Reader<'a> {
    config: Config,
    http: &'a dyn Transport,
    now: Time,
    done: Cell<bool>,
}
type Batch = (Vec<Event>, String);
impl Source for Reader<'_> {
    fn read(&self, from: &Cursor) -> Result<Page, SourceError> {
        if self.done.get() {
            return Ok(Page {
                events: vec![],
                next: from.clone(),
            });
        }
        let c = &self.config;
        c.validate().map_err(SourceError)?;
        let (events, position) = match c.kind {
            Kind::Handoff => Err("Hand-off requires the checked ingest_records tool.".into()),
            Kind::Gmail => self.gmail(from),
            Kind::Calendar => self.calendar(from),
            Kind::Imessage => self.imessage(from),
            Kind::Simplefin => self.simplefin(from),
            Kind::Slack => self.slack(from),
            Kind::GraphMail | Kind::GraphCalendar | Kind::Teams => self.graph(from),
            Kind::Whatsapp => self.whatsapp(from),
            Kind::Mcp => self.mcp(from),
            Kind::Link => self.link(from),
            Kind::AgentSessions => self.agent_sessions(from),
        }
        .map_err(SourceError)?;
        self.done.set(true);
        Ok(Page {
            events,
            next: Cursor {
                source: from.source.clone(),
                position,
                watermark: from.watermark.max(self.now),
            },
        })
    }
}
impl<'a> Reader<'a> {
    pub fn new(config: Config, http: &'a dyn Transport, now: Time) -> Self {
        Self {
            config,
            http,
            now,
            done: Cell::new(false),
        }
    }
    fn event(&self, from: &Cursor, id: &str, at: Time, edit: Option<Time>, body: Body) -> Event {
        self.enveloped(from, self.record(id, at, edit, body), 0)
    }
    fn record(&self, id: &str, at: Time, edit: Option<Time>, body: Body) -> Record {
        Record {
            account_id: self.config.account.clone(),
            native_id: id.into(),
            source_ts: at,
            edited_at: edit,
            body,
        }
    }
    /// The events of one read of a calendar. A sitting changed but not moved has its
    /// series' content key. It is the second of the two, as it is in a file.
    fn meetings(&self, from: &Cursor, records: Vec<Record>) -> Vec<Event> {
        let sitting = |r: &Record| matches!(&r.body, Body::Event(e) if e.sitting.is_some());
        let others: BTreeSet<String> = records
            .iter()
            .filter(|r| !sitting(r))
            .map(Record::content_key)
            .collect();
        records
            .into_iter()
            .map(|r| {
                let second = sitting(&r) && others.contains(&r.content_key());
                self.enveloped(from, r, usize::from(second))
            })
            .collect()
    }
    fn enveloped(&self, from: &Cursor, record: Record, occurrence: usize) -> Event {
        let origin = Origin {
            source: from.source.to_string(),
            fetched_at: self.now,
            raw_ref: String::new(),
        };
        let mut e = envelope::envelope(record, occurrence, &origin);
        let method = match self.config.kind {
            Kind::Imessage => "local_db",
            Kind::Mcp => "mcp",
            Kind::Whatsapp => "bridge",
            Kind::Link => "upload",
            _ => "api",
        };
        e.fields.insert("method".into(), Value::Text(method.into()));
        e.fields.remove("raw_ref");
        e
    }
    fn message(&self, thread: &str, sender: &str, body: &str) -> Message {
        let me = &self.config.account;
        let sent = handle(sender) == handle(me);
        Message {
            thread_id: thread.into(),
            sender_id: sender.into(),
            sender_name: None,
            body_text: body.into(),
            subject: None,
            is_from_self: sent,
            channel_id: None,
            recipients: Recipients {
                to: if sent { vec![] } else { vec![me.clone()] },
                cc: vec![],
            },
            automated: None,
        }
    }
    fn deleted(&self, from: &Cursor, id: &str) -> Event {
        let mut e = self.event(
            from,
            id,
            self.now,
            None,
            Body::Message(self.message("", "", "")),
        );
        e.deleted = true;
        e
    }
    fn document(
        &self,
        from: &Cursor,
        id: &str,
        bytes: &[u8],
        media_type: &str,
    ) -> Result<Event, String> {
        use sha2::{Digest, Sha256};
        let body_text = String::from_utf8(bytes.to_owned())
            .map_err(|_| "Supply a UTF-8 document or use the file importer.")?;
        Ok(self.event(
            from,
            id,
            self.now,
            None,
            Body::Document(envelope::Document {
                sha256: envelope::hex(&Sha256::digest(bytes)),
                title: None,
                body_text,
                media_type: media_type.into(),
                pages: 1,
            }),
        ))
    }
    fn get(&self, url: &str, params: &[(&str, &str)]) -> Result<Response, String> {
        let mut u = Url::parse(url).map_err(|_| "Invalid connector address.")?;
        if !params.is_empty() {
            u.query_pairs_mut().extend_pairs(params);
        }
        self.http.send(Request {
            url: u.into(),
            token: self.config.token.clone(),
            prefer: (self.config.kind == Kind::GraphMail).then_some(graph::PLAIN),
            ..Default::default()
        })
    }
}

fn field<'a>(v: &'a Json, k: &str) -> Result<&'a str, String> {
    v[k].as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("The connector omitted {k}. Check the account and try again."))
}
fn rows<'a>(v: &'a Json, k: &str) -> Result<&'a [Json], String> {
    v[k].as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("The connector did not return {k}. Check read access."))
}
fn instant(s: &str) -> Result<Time, String> {
    s.parse::<jiff::Timestamp>()
        .map(|t| Time(t.as_second()))
        .map_err(|_| "Invalid date in a connector reply.".into())
}
fn segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}
/// Which sitting of a repeating event a Google item is, if it is one.
fn sitting(item: &Json) -> Result<Option<Sitting>, String> {
    let Some(series) = item["recurringEventId"].as_str() else {
        return Ok(None);
    };
    let original = &item["originalStartTime"];
    let original_start = match original["date"].as_str() {
        Some(day) => day.to_owned(),
        None => instant(field(original, "dateTime")?)?.to_string(),
    };
    Ok(Some(Sitting {
        series_id: series.to_owned(),
        original_start,
    }))
}
fn calendar_event(item: &Json, graph: bool) -> Result<CalendarEvent, String> {
    let date = |v: &Json| {
        if let Some(d) = v["date"].as_str() {
            return instant(&format!("{d}T00:00:00Z"));
        }
        let d = field(v, "dateTime")?;
        if graph && v["timeZone"] == "UTC" && !d.ends_with('Z') {
            instant(&format!("{d}Z"))
        } else {
            instant(d)
        }
    };
    let address = |v: &Json| {
        if graph {
            v["emailAddress"]["address"].as_str().map(String::from)
        } else {
            v["email"].as_str().map(String::from)
        }
    };
    let mut attendees = vec![];
    let mut responses = std::collections::BTreeMap::new();
    for a in item["attendees"].as_array().into_iter().flatten() {
        if let Some(name) = address(a) {
            if let Some(r) = a["responseStatus"]
                .as_str()
                .or_else(|| a["status"]["response"].as_str())
            {
                responses.insert(name.clone(), r.to_string());
            }
            attendees.push(name);
        }
    }
    // Google gives a repeating event's rule as lines, the sittings taken out among them,
    // and each changed or cancelled sitting as an item. Microsoft gives a pattern, and what
    // became of its sittings only when asked for one series (`graph`).
    let zone = item["start"]["timeZone"].as_str();
    let lines: Option<Vec<String>> = serde_json::from_value(item["recurrence"].clone()).ok();
    Ok(CalendarEvent {
        organiser: address(&item["organizer"]).unwrap_or_default(),
        start: date(&item["start"])?,
        end: (!item["end"].is_null())
            .then(|| date(&item["end"]))
            .transpose()?,
        all_day: item["start"]["date"].is_string() || item["isAllDay"] == true,
        title: item[if graph { "subject" } else { "summary" }]
            .as_str()
            .unwrap_or("(untitled)")
            .into(),
        description: item["description"]
            .as_str()
            .or_else(|| item["body"]["content"].as_str())
            .map(String::from),
        location: item["location"]
            .as_str()
            .or_else(|| item["location"]["displayName"].as_str())
            .map(String::from),
        attendees,
        responses,
        recurrence: (!item["recurrence"].is_null()).then(|| item["recurrence"].to_string()),
        exdates: lines.as_ref().and_then(|l| exclusions_in(l, zone)),
        time_zone: lines.and(zone).map(String::from),
        sitting: sitting(item)?,
        // Graph gives no status; it marks a cancelled meeting and keeps it.
        status: if graph {
            (item["isCancelled"] == true).then(|| "cancelled".into())
        } else {
            item["status"].as_str().map(String::from)
        },
    })
}

/// A one-shot document supplied by the agent, with no file-system access.
pub struct Note {
    text: String,
    now: Time,
    done: Cell<bool>,
}
impl Note {
    pub fn new(text: &str, now: Time) -> Self {
        Self {
            text: text.into(),
            now,
            done: Cell::new(false),
        }
    }
}
impl Source for Note {
    fn read(&self, from: &Cursor) -> Result<Page, SourceError> {
        let mut events = vec![];
        let id = envelope::id_of(&self.text);
        if !self.done.replace(true) {
            let source = Reader::new(
                Config {
                    kind: Kind::Mcp,
                    ..Default::default()
                },
                &Http,
                self.now,
            );
            events.push(
                source
                    .document(from, &id, self.text.as_bytes(), "text/plain")
                    .map_err(SourceError)?,
            );
        }
        Ok(Page {
            events,
            next: Cursor {
                source: from.source.clone(),
                position: id,
                watermark: self.now.max(from.watermark),
            },
        })
    }
}
