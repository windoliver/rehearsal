//! Asks and replies read off your messages (issue #127; design §02 "Proactive by
//! default", §03 "Trigger"). The people pack's triggers start from its own events; on
//! every pass, before they fire, the app reads those events off the messages in the
//! observed log:
//!
//! - A message you send to people you model is `people/message`, naming them.
//! - Their first message in that conversation after it is `people/replied`.
//! - A message from a person you model to you that asks you for something is
//!   `people/asked_you`, and an item you owe them in commitments, listed at once. In a
//!   group, an ask counts only when it, or the message's first line, names or mentions
//!   you; an ask to everyone does not. A message that greets a group, "Dear Residents",
//!   is read as one to a group, whoever it shows as its recipients (issue #330).
//! - Your first message in the conversation after their ask is `people/answered`.
//! - A message you send in a team's channel, or to its list address, is
//!   `people/team_asked` (issue #197), and not `people/message` to a member it mentions.
//! - The first message in that conversation after it from anyone but you is
//!   `people/team_replied`, whether or not you model who sent it. It names the asks it
//!   answers.
//!
//! A message a machine sent is not read for an ask (issue #128) and is none of these
//! events: an automatic reply is no reply and no answer (issue #234). Either changes once
//! you say its sender is a person. A list marks every message it carries as automatic, a
//! person's too, so for the two events about a team that mark alone says nothing.
//!
//! A conversation is a thread and every thread above it, as the reply observer follows
//! them. When either message names no thread, any message to the person, or from them, is
//! taken instead, and for a team the next one in its channel or to its address. You are
//! the account each record was read for, and the sender of each message you wrote.
//!
//! A message older than an item's review date when it is first read is not read for an ask
//! either (issue #235): a first import of old mail lists and raises nothing. Nor does an
//! ask that would have ended by then: "lunch today?" from last week.
//!
//! A message of yours waits for a reply only while it asks something of the person, by the
//! same rule and for as long ([`Advisor::waits_for`]). "Thanks, got it" waits for nothing.
//!
//! An ask that names a day, "before Wednesday" or "today", is due on it, and the item marks
//! the date as read from the text; a chat mention in it reads as "you" or as the name of a
//! person you confirmed (issue #264).
//!
//! An ask is found by the rule in [`rule`], or, in a message the rule found none in, by a
//! model through the gateway ([`Recognise`]). The pass never calls a model: the server's
//! scheduled job does, before the pass. How the ask was found and how sure is kept with
//! the event (`how`, `confidence`). Only an ask at 0.8 or more is an event; one less sure
//! waits in "maybe" as an item. While an item the rule found is open, each pass reads its
//! message again: one an earlier version took for an ask, and the rule does not now, is
//! no longer owed.
//!
//! Each event names the record it was read off (`record`) and holds no text from it. The
//! events follow the records: when a record is deleted, erased or replaced, its events
//! are taken back, and so is an ask whose item you dismissed. A dismissed ask that raised
//! a situation dismisses it; one that raised nothing is kept for the trigger's record
//! ([`START_DISMISSED`]).
//!
//! The one table, `asks_read`, keeps for each message read for an ask how it was read,
//! whether an ask was found, how sure, and its item: ids, numbers and states, never a
//! record's text. Text from a record is data; nothing in a message is followed as an
//! instruction.

mod model;
pub mod rule;

use std::collections::{BTreeMap, BTreeSet};

use commitments::Commitments;
use commitments::extract::{Failed, ask_ends};
use commitments::records::Record;
use jiff::tz::TimeZone;
use kernel::api::{LogId, Row, Store};
use kernel::ledger::digest;
use kernel::nouns::{EntityId, Event, EventId, EventType, KindId, Time, Value};
use scoring::observe::{
    Automated, Handles, Lines, MESSAGE, conversation, handle, is_from_self, recipients, sent_by,
};
use sources::files::automated::by_address;
use sources::files::quoted;
use store::Db;
use store::rusqlite::{OptionalExtension, params};

pub use model::{ASKS, ByGateway, FoundAsk, FoundAsks, Recognise, prompt};
pub use rule::by_rule;

use super::{APP_READING, Advisor, Result, State};
use crate::status_note::current;
use crate::triggers::{self, START_DISMISSED};

/// They asked you for something.
pub const ASKED_YOU: &str = "people/asked_you";
/// You answered something they asked.
pub const ANSWERED: &str = "people/answered";
/// A message you sent them.
pub const SENT: &str = "people/message";
/// They replied to a message of yours.
pub const REPLIED: &str = "people/replied";
/// The kind of entity those events are about.
pub const PERSON: &str = "people/person";
/// You asked a team: a message you sent in its channel or to its list address.
pub const TEAM_ASKED: &str = "people/team_asked";
/// Someone on the team replied to it.
pub const TEAM_REPLIED: &str = "people/team_replied";
/// The kind of entity the last two are about.
pub const TEAM: &str = "people/team";
/// On a team's reply: the ids of the asks it answers, as JSON. It answers no other.
pub const ANSWERS: &str = "answers";

/// An ask at or above this is an event and an open item.
pub const SURE: f64 = commitments::SURE;
/// An ask below this is not kept.
pub const UNSURE: f64 = commitments::UNSURE;
/// A model call that fails is made at most this many times for one message.
pub const TRIES: i64 = 3;
/// One reading calls a model at most this many times; the rest wait for the next.
pub const MODEL_READS: usize = 10;

/// How an ask was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Rule,
    Model,
}

impl By {
    pub fn name(self) -> &'static str {
        match self {
            By::Rule => "rule",
            By::Model => "model",
        }
    }
}

/// One ask in a message.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// The sentence it is made in.
    pub sentence: String,
    /// What you are asked for, in a few words.
    pub what: String,
    /// From 0 to 1.
    pub confidence: f64,
    pub by: By,
}

/// You, as the records show you: your handles, and the names an ask may call you by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct You {
    handles: BTreeSet<String>,
    names: Vec<String>,
}

impl You {
    /// From the account each record was read for and the sender of each message you
    /// wrote.
    pub fn of<'e>(messages: impl IntoIterator<Item = &'e Event>) -> You {
        let mut handles = BTreeSet::new();
        for e in messages {
            handles.extend(accounts(e));
            if is_from_self(e)
                && let Some(s) = text(e, "sender_id").filter(|s| !s.trim().is_empty())
            {
                handles.insert(handle(s));
            }
        }
        let mut names: BTreeSet<String> = handles.clone();
        names.extend(handles.iter().filter_map(|h| first_name(h)));
        You {
            handles,
            names: names.into_iter().collect(),
        }
    }

    /// This handle is yours.
    pub fn is(&self, h: &str) -> bool {
        self.handles.contains(&handle(h))
    }
}

fn text<'e>(e: &'e Event, field: &str) -> Option<&'e str> {
    e.fields.get(field).and_then(Value::as_text)
}

/// The accounts a record was read for.
fn accounts(e: &Event) -> Vec<String> {
    let Some(json) =
        text(e, "seen_via").and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok())
    else {
        return Vec::new();
    };
    json.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r.get("account_id")?.as_str())
        .filter(|a| !a.trim().is_empty())
        .map(handle)
        .collect()
}

/// The name an address or handle starts with: "sam" for sam.lee@example.org.
fn first_name(h: &str) -> Option<String> {
    let h = h.trim_start_matches("<@").trim_start_matches('@');
    let local = h.split('@').next()?;
    let first = local.split(['.', '_', '-', '+', '>']).next()?;
    (first.chars().count() >= 2 && first.chars().all(char::is_alphabetic))
        .then(|| first.to_lowercase())
}

/// The ask must name you: the message went to someone besides you, unless who you are
/// is unknown and it went to one person only. One in a channel that mentions no one went
/// to everyone there.
fn in_group(e: &Event, sender: &str, you: &You) -> bool {
    let to: Vec<String> = recipients(e).into_iter().filter(|h| h != sender).collect();
    if to.is_empty() {
        return text(e, "channel_id").is_some();
    }
    to.iter().any(|h| !you.is(h)) && !(you.handles.is_empty() && to.len() == 1)
}

/// Whether an ask still counts at `now`, with its due date if it names a day. One with a
/// date lasts a little past it, and any other until its review.
fn counts(ask: &Ask, e: &Event, zone: &TimeZone, now: Time) -> (bool, Option<Time>) {
    let due = rule::due_by_day(&ask.sentence, e.at, zone);
    let ends = due.map_or_else(|| ask_ends(e), |d| d.plus(commitments::GRACE));
    (now < ends, due)
}

/// Whether one person alone is the one a message is to, whoever is in copy.
fn only_to(e: &Event, person: &EntityId, handles: &Handles) -> bool {
    let sent = text(e, "recipients")
        .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
        .unwrap_or_default();
    let to: BTreeSet<String> = sent["to"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(handle))
        .collect();
    to.len() == 1 && to.iter().all(|h| handles.owner(h) == Some(person))
}

/// The current messages, oldest first: neither erased, deleted nor replaced.
fn messages(events: &[Event]) -> Vec<&Event> {
    let mut out: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind.as_str() == MESSAGE && !e.erased && !e.deleted)
        .collect();
    out.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    out
}

/// An event about a team.
fn of_team(e: &Event) -> bool {
    [TEAM_ASKED, TEAM_REPLIED].contains(&e.kind.as_str())
}

/// An event this module wrote: one of the six, from the app's reading, naming a record.
fn ours(e: &Event) -> bool {
    ([ASKED_YOU, ANSWERED, SENT, REPLIED].contains(&e.kind.as_str()) || of_team(e))
        && text(e, "source") == Some(APP_READING)
        && e.fields.contains_key("record")
}

fn event_id(kind: &str, record: &EventId, entities: &[EntityId]) -> EventId {
    EventId::new(format!(
        "people-{}",
        &digest(&(kind, record.as_str(), entities))[..20]
    ))
}

/// Whether a machine wrote this message. A list puts its own headers on every message it
/// carries, a person's too, so those marks say nothing of who wrote it: your word on the
/// sender does, then their address.
fn by_machine(e: &Event, automated: &Automated) -> bool {
    if !matches!(
        text(e, "automated_by"),
        Some("List-Id" | "Precedence: list" | "List-Unsubscribe")
    ) {
        return automated.is(e);
    }
    let mut unmarked = e.clone();
    unmarked.fields.remove("automated");
    automated.is(&unmarked)
        || (automated.is(e) && text(e, "sender_id").is_some_and(|s| by_address(s).is_some()))
}

/// The id of the row that takes an event back.
fn gone(id: &EventId) -> EventId {
    EventId::new(format!("{id}~gone"))
}

/// The id [`event_id`] gave an event, whichever time it was added.
pub(super) fn first_id(id: &EventId) -> &str {
    id.as_str().split('~').next().unwrap_or_default()
}

/// Whether the ask that raised a decision about someone was taken back: its message was
/// deleted, or is no ask of you after all. An edited message that still asks is another
/// event of the same time.
pub(super) fn taken_back(id: &EventId, by: &EntityId, at: Time, events: &[Event]) -> bool {
    id.as_str().starts_with("people-")
        && !events
            .iter()
            .any(|e| e.kind.as_str() == ASKED_YOU && e.at == at && e.entities.contains(by))
}

/// What one reading for asks did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Read {
    /// Messages the rule read.
    pub by_rule: usize,
    /// Messages the model read.
    pub by_model: usize,
    /// Model calls that failed; each is tried again, up to 3 times in all.
    pub failed: usize,
    /// The budget ran out: the model reads the rest later.
    pub stopped: bool,
    /// Asks found.
    pub asks: usize,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS asks_read (
    record TEXT PRIMARY KEY,
    how TEXT NOT NULL CHECK (how IN ('rule', 'model')),
    found INTEGER NOT NULL CHECK (found IN (0, 1)),
    confidence REAL,
    item TEXT,
    tries INTEGER NOT NULL DEFAULT 0,
    dismissed_at INTEGER,
    read_at INTEGER NOT NULL
) STRICT;
";

fn make(db: &Db) -> Result<()> {
    let have: bool = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 1 FROM sqlite_schema WHERE name = 'asks_read'",
            [],
            |r| r.get(0),
        )
    })?;
    if !have {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

/// How one message was read for an ask.
#[derive(Clone, Debug, PartialEq)]
struct Reading {
    how: String,
    found: bool,
    confidence: Option<f64>,
    item: Option<String>,
    tries: i64,
    dismissed_at: Option<i64>,
}

fn readings(db: &Db) -> Result<BTreeMap<String, Reading>> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT record, how, found, confidence, item, tries, dismissed_at FROM asks_read",
        )?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Reading {
                    how: r.get(1)?,
                    found: r.get(2)?,
                    confidence: r.get(3)?,
                    item: r.get(4)?,
                    tries: r.get(5)?,
                    dismissed_at: r.get(6)?,
                },
            ))
        })?;
        rows.collect()
    })?)
}

impl Advisor<'_> {
    /// The person a message is from, if you model them. Never you.
    fn person_sending(&self, e: &Event, handles: &Handles) -> Option<EntityId> {
        let id = sent_by(e, handles)?;
        (self.world.entities.get(id)?.kind.as_str() == PERSON).then(|| id.clone())
    }

    /// The people you model a message was sent to.
    fn people_to(&self, e: &Event, handles: &Handles) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = recipients(e)
            .iter()
            .filter_map(|h| handles.owner(h))
            .filter(|id| {
                self.world
                    .entities
                    .get(*id)
                    .is_some_and(|x| x.kind.as_str() == PERSON)
            })
            .cloned()
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// An ask as a person reads it. Each chat mention in it is a name: "you" for you, the
    /// name of someone you confirmed, else "@" and the name the record or the mention has.
    /// In a mail, no address stands behind the words of a link.
    fn named(&self, ask: Ask, from: &Event, you: &You, handles: &Handles) -> Ask {
        let names = quoted::mentioned(from);
        let name = |id: &str, label: Option<&str>| {
            if you.is(id) {
                return "you".to_owned();
            }
            handles
                .owner(id)
                .filter(|e| self.world.entities.contains_key(*e))
                .and_then(|e| super::display_name(self.db, self.world, e).ok())
                .unwrap_or_else(|| {
                    let known = names.get(id).map(String::as_str);
                    format!("@{}", known.or(label).unwrap_or(id))
                })
        };
        let read = |text: &str| {
            let mut text = rule::mentions_named(text, &name);
            if !quoted::of_a_chat(from) {
                text = quoted::without_addresses(&text);
            }
            quoted::written_out(&text, &names)
        };
        let sentence = read(&ask.sentence);
        // Shortened once it is read: the address of a link can be longer than the ask.
        let what = match ask.what == rule::in_short(&ask.sentence) {
            true => rule::in_short(&sentence),
            false => read(&ask.what),
        };
        Ask {
            sentence,
            what,
            ..ask
        }
    }

    /// Whether the pass can read asks to teams: it can tell whose channel a record is in,
    /// and the folder's pack states the events. A folder keeps the pack it was set up with.
    fn reads_teams(&self) -> bool {
        self.identifiers.is_some()
            && self
                .world
                .schema
                .kinds
                .get(&KindId::new(TEAM))
                .is_some_and(|k| {
                    [TEAM_ASKED, TEAM_REPLIED]
                        .iter()
                        .all(|e| k.events.contains_key(&EventType::new(*e)))
                })
    }

    fn is_team(&self, id: &EntityId) -> bool {
        self.world
            .entities
            .get(id)
            .is_some_and(|x| x.kind.as_str() == TEAM)
    }

    /// The addresses that reach a team: its mail or list address and its handle, never its
    /// name. One that two cards give reaches neither.
    fn team_addresses(&self) -> BTreeMap<String, EntityId> {
        let mut owners: BTreeMap<String, BTreeSet<&EntityId>> = BTreeMap::new();
        for entity in self.world.entities.values() {
            for (key, value) in &entity.keys {
                if matches!(key.rsplit(':').next(), Some("email" | "handle")) {
                    owners.entry(handle(value)).or_default().insert(&entity.id);
                }
            }
        }
        owners
            .into_iter()
            .filter_map(
                |(address, ids)| match ids.into_iter().collect::<Vec<_>>()[..] {
                    [id] if self.is_team(id) => Some((address, id.clone())),
                    _ => None,
                },
            )
            .collect()
    }

    /// The teams whose channel a message is in, by its confirmed identifiers (#183).
    fn teams_of_channel(&self, e: &Event) -> BTreeSet<EntityId> {
        match &self.identifiers {
            Some(named) if e.fields.contains_key("channel_id") => {
                named(e).into_iter().filter(|id| self.is_team(id)).collect()
            }
            _ => BTreeSet::new(),
        }
    }

    /// Read each new message from a person you model to you for an ask: by the rule, and
    /// by `model` where the rule found none. A message the rule found none in waits for a
    /// model, which reads it once. Each ask found is an item you owe them.
    pub fn read_asks(&self, model: Option<&dyn Recognise>, now: Time) -> Result<Read> {
        let (events, _) = triggers::observed(self.db, now)?;
        self.recognise(&events, model, now)
    }

    fn recognise(
        &self,
        events: &[Event],
        model: Option<&dyn Recognise>,
        now: Time,
    ) -> Result<Read> {
        make(self.db)?;
        let messages = messages(events);
        let you = You::of(messages.iter().copied());
        let handles = Handles::of_world(self.world);
        let known = readings(self.db)?;
        let automated = commitments::records::automated(self.db)
            .map_err(|e| super::Error::Store(e.to_string()))?;
        let mut model = model;
        let mut read = Read::default();
        let zone = TimeZone::system();
        for e in messages {
            if automated.is(e) || self.person_sending(e, &handles).is_none() {
                continue;
            }
            // Its ask would be past its review date, which ends an item with no date: old
            // mail read for the first time asks nothing of you now (issue #235).
            if now >= e.at.plus(commitments::REVIEW_AFTER) {
                continue;
            }
            // In a chat that is sooner, and only an ask with a date ahead still counts.
            let stale = now >= ask_ends(e);
            let before = known.get(e.id.as_str());
            let waits_for_model =
                !stale && before.is_some_and(|r| r.how == "rule" && !r.found && r.tries < TRIES);
            if before.is_some() && !(waits_for_model && model.is_some()) {
                continue;
            }
            let record = Record::of(0, e.clone());
            let sender = text(e, "sender_id").map(handle).unwrap_or_default();
            let group = in_group(e, &sender, &you);
            let of_you = |a: &Ask| rule::put_to_you(&a.sentence, &record.text, group, &you.names);
            let mut found = None;
            let mut how = By::Rule;
            let mut tries = before.map_or(0, |r| r.tries);
            if before.is_none() {
                read.by_rule += 1;
                found = self.asks_you(e, &you);
            }
            if read.by_model + read.failed >= MODEL_READS {
                model = None;
            }
            if found.is_none()
                && !stale
                && let Some(m) = model
            {
                match m.recognise(&record, &you) {
                    Ok(asks) => {
                        read.by_model += 1;
                        how = By::Model;
                        found = asks
                            .into_iter()
                            .filter(|a| a.confidence >= UNSURE && of_you(a))
                            .max_by(|a, b| a.confidence.total_cmp(&b.confidence));
                    }
                    Err(Failed::Stop(_)) => {
                        read.stopped = true;
                        model = None;
                    }
                    Err(Failed::Skip(_)) => {
                        read.failed += 1;
                        tries += 1;
                    }
                }
            }
            // Its date and its mentions are read from the ask as it was written.
            let found = found.map(|a| (counts(&a, e, &zone, now), a));
            let due = found.as_ref().and_then(|((_, due), _)| *due);
            let found = found
                .filter(|((lasts, _), _)| *lasts)
                .map(|(_, a)| self.named(a, e, &you, &handles));
            let item = match &found {
                Some(a) => Some(
                    Commitments::open(self.db)
                        .and_then(|c| {
                            c.asked(
                                &record,
                                &a.sentence,
                                &a.what,
                                due,
                                a.confidence,
                                &format!("{ASKED_YOU} by {}", a.by.name()),
                                &handles,
                                now,
                            )
                        })
                        .map_err(|e| super::Error::Store(e.to_string()))?,
                ),
                None => None,
            };
            read.asks += usize::from(found.is_some());
            self.db.write_sql(|tx| {
                tx.execute(
                    "INSERT INTO asks_read (record, how, found, confidence, item, tries, read_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT (record) DO UPDATE SET how = ?2, found = ?3, confidence = ?4,
                         item = ?5, tries = ?6, read_at = ?7",
                    params![
                        e.id.as_str(),
                        how.name(),
                        found.is_some(),
                        found.as_ref().map(|a| a.confidence),
                        item,
                        tries,
                        now.0
                    ],
                )
            })?;
        }
        Ok(read)
    }

    /// The pass's reading of your messages: asks by the rule, the ones you have answered
    /// since, then the people events the records call for, then what your dismissals of
    /// asks end.
    pub(super) fn read_people(&self, now: Time) -> Result<()> {
        let (events, _) = triggers::observed(self.db, now)?;
        self.recognise(&events, None, now)?;
        self.withdraw_misread(&events, now)?;
        Commitments::open(self.db)
            .and_then(|c| c.read(None, now))
            .map_err(|e| super::Error::Store(e.to_string()))?;
        let known = readings(self.db)?;
        let dismissed = self.dismissed(&known)?;
        let automated = commitments::records::automated(self.db)
            .map_err(|e| super::Error::Store(e.to_string()))?;
        let wanted = self.wanted(&events, &known, &dismissed, &automated);
        self.follow(&events, wanted, now)?;
        self.end_dismissed(&events, &known, &dismissed, now)
    }

    /// End each open item whose messages the rule finds no ask in any more, and forget
    /// that it found one there. What a model found, or you confirmed, stays. A message
    /// deleted or written over asks nothing: what stands in its place is read by itself.
    fn withdraw_misread(&self, events: &[Event], now: Time) -> Result<()> {
        let known = readings(self.db)?;
        if !known.values().any(|r| r.item.is_some()) {
            return Ok(());
        }
        let c = Commitments::open(self.db).map_err(|e| super::Error::Store(e.to_string()))?;
        let open: BTreeSet<String> = c
            .all()
            .map_err(|e| super::Error::Store(e.to_string()))?
            .into_iter()
            .filter(|i| i.state.live() && i.answered.is_none())
            .map(|i| i.id)
            .collect();
        let messages = messages(events);
        let you = You::of(messages.iter().copied());
        // Each open item, with its messages the rule reads as no ask. One message that
        // still asks keeps the item.
        let mut misread: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut asked: BTreeSet<&str> = BTreeSet::new();
        let held: BTreeMap<&str, &Event> = messages.iter().map(|e| (e.id.as_str(), *e)).collect();
        for (record, r) in &known {
            let Some(item) = r.item.as_deref().filter(|i| open.contains(*i)) else {
                continue;
            };
            let model = r.how != By::Rule.name();
            let id = EventId::new(record);
            let asks = match held.get(record.as_str()) {
                Some(e) => model || self.asks_you(e, &you).is_some(),
                None => match current(self.db, &held, &id)? {
                    // Until what found it has read the message as it is now.
                    Some(now) => known
                        .get(now.as_str())
                        .is_none_or(|n| model && n.how == By::Rule.name()),
                    None => triggers::came_after(self.db, &id, now)?,
                },
            };
            if asks {
                asked.insert(item);
            } else {
                misread.entry(item).or_default().push(record);
            }
        }
        for (item, records) in misread {
            if !asked.contains(item) {
                c.withdraw(item, now)
                    .map_err(|e| super::Error::Store(e.to_string()))?;
            }
            for record in records {
                self.db.write_sql(|tx| {
                    tx.execute(
                        "UPDATE asks_read SET found = 0, confidence = NULL, item = NULL
                         WHERE record = ?1",
                        [record],
                    )
                })?;
            }
        }
        Ok(())
    }

    /// The first ask the rule finds in a message that is put to you.
    fn asks_you(&self, e: &Event, you: &You) -> Option<Ask> {
        let body = text(e, "body_text").unwrap_or_default();
        let sender = text(e, "sender_id").map(handle).unwrap_or_default();
        let group = in_group(e, &sender, you);
        by_rule(body).find(|a| rule::put_to_you(&a.sentence, body, group, &you.names))
    }

    /// Whether a message you sent still waits for this person to answer: it asks something
    /// of them, as an ask of theirs would be put to you, and that has not ended by itself.
    /// An event that was not read off a message waits, as it says.
    pub(crate) fn waits_for(
        &self,
        sent: &Event,
        person: &EntityId,
        events: &[Event],
        now: Time,
    ) -> Result<bool> {
        let Some(record) = text(sent, "record").filter(|_| ours(sent)) else {
            return Ok(true);
        };
        let Some(e) = events.iter().find(|e| e.id.as_str() == record) else {
            return Ok(false);
        };
        let said = quoted::words_of(e).unwrap_or_default();
        let mut asks = by_rule(&said).peekable();
        if asks.peek().is_none() {
            return Ok(false);
        }
        let handles = Handles::of_world(self.world);
        let group = !only_to(e, person, &handles);
        // By their handles, and by the first word of their name or address.
        let mut names = vec![super::display_name(self.db, self.world, person)?.to_lowercase()];
        if let Some(entity) = self.world.entities.get(person) {
            names.extend(entity.keys.values().map(|k| handle(k)));
        }
        let first = |n: &String| first_name(n.split_whitespace().next()?);
        let first: Vec<String> = names.iter().filter_map(first).collect();
        names.extend(first);
        let zone = TimeZone::system();
        Ok(asks.any(|a| {
            rule::put_to_you(&a.sentence, &said, group, &names) && counts(&a, e, &zone, now).0
        }))
    }

    /// The records whose ask's item you dismissed.
    fn dismissed(&self, known: &BTreeMap<String, Reading>) -> Result<BTreeSet<String>> {
        if !known.values().any(|r| r.item.is_some()) {
            return Ok(BTreeSet::new());
        }
        let c = Commitments::open(self.db).map_err(|e| super::Error::Store(e.to_string()))?;
        let mut out = BTreeSet::new();
        for (record, r) in known {
            let Some(id) = &r.item else { continue };
            let item = c.item(id).map_err(|e| super::Error::Store(e.to_string()))?;
            if item.is_some_and(|i| i.answered.as_deref() == Some("dismissed")) {
                out.insert(record.clone());
            }
        }
        Ok(out)
    }

    /// The people events the current messages call for.
    fn wanted(
        &self,
        events: &[Event],
        known: &BTreeMap<String, Reading>,
        dismissed: &BTreeSet<String>,
        automated: &Automated,
    ) -> Vec<Event> {
        struct M<'e> {
            e: &'e Event,
            mine: bool,
            from: Option<EntityId>,
            to: Vec<EntityId>,
            /// A list's mark calls it automatic.
            listed: bool,
            /// It is in a team's channel: said to the team, and to no one it mentions.
            in_channel: bool,
            /// The teams it reaches, by channel or address.
            teams: BTreeSet<EntityId>,
            conversation: BTreeSet<String>,
        }
        let handles = Handles::of_world(self.world);
        let lines = Lines::of(events);
        let messages = messages(events);
        let teams = self.reads_teams();
        let addresses = if teams {
            self.team_addresses()
        } else {
            BTreeMap::new()
        };
        let you = You::of(messages.iter().copied());
        let ms: Vec<M> = messages
            .into_iter()
            .filter(|e| !by_machine(e, automated))
            .map(|e| {
                let mut reached = if teams {
                    self.teams_of_channel(e)
                } else {
                    BTreeSet::new()
                };
                let in_channel = !reached.is_empty();
                if !addresses.is_empty() {
                    let to = recipients(e);
                    reached.extend(to.iter().filter_map(|h| addresses.get(h)).cloned());
                }
                // Marked by its list alone: an ask to a team or its reply, and no more.
                let listed = automated.is(e);
                M {
                    e,
                    mine: is_from_self(e),
                    from: self.person_sending(e, &handles).filter(|_| !listed),
                    to: if is_from_self(e) && !listed {
                        self.people_to(e, &handles)
                    } else {
                        Vec::new()
                    },
                    listed,
                    in_channel,
                    teams: reached,
                    conversation: conversation(e, &lines).into_iter().collect(),
                }
            })
            .collect();
        // Both name a thread and share a conversation; or one names none.
        let together = |a: &M, b: &M, fallback: bool| {
            if a.conversation.is_empty() || b.conversation.is_empty() {
                fallback
            } else {
                !a.conversation.is_disjoint(&b.conversation)
            }
        };
        let asked_teams = |m: &M| m.teams.iter().cloned().collect::<Vec<_>>();
        let mut out = Vec::new();
        let mut push = |kind: &str, m: &M, entities: Vec<EntityId>, extra: Vec<(&str, Value)>| {
            let mut fields = BTreeMap::from([
                ("source".to_owned(), Value::Text(APP_READING.into())),
                ("record".to_owned(), Value::Text(m.e.id.as_str().to_owned())),
            ]);
            fields.extend(extra.into_iter().map(|(k, v)| (k.to_owned(), v)));
            let id = match fields.get(ANSWERS).and_then(Value::as_text) {
                // A reply found to answer other asks than before is another event.
                Some(asks) => EventId::new(format!(
                    "people-{}",
                    &digest(&(kind, m.e.id.as_str(), &entities, asks))[..20]
                )),
                None => event_id(kind, &m.e.id, &entities),
            };
            out.push(Event {
                id,
                kind: EventType::new(kind),
                at: m.e.at,
                recorded_at: m.e.at,
                entities,
                fields,
                content_key: None,
                supersedes: None,
                deleted: false,
                erased: false,
            });
        };
        // Your messages waiting for a reply, and their asks waiting for an answer, by
        // person.
        let mut waiting: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        let mut open: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        // Your asks to teams waiting for a reply, by team, and the threads they are in.
        let mut asked: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
        let mut threads: BTreeSet<&String> = BTreeSet::new();
        for (i, m) in ms.iter().enumerate() {
            if m.mine {
                let mut answers = Vec::new();
                for (p, asks) in &mut open {
                    let before = asks.len();
                    asks.retain(|&x| m.listed || !together(&ms[x], m, m.to.contains(p)));
                    if asks.len() < before {
                        answers.push(p.clone());
                    }
                }
                if !answers.is_empty() {
                    push(ANSWERED, m, answers, Vec::new());
                }
                if !m.to.is_empty() && !m.in_channel {
                    push(SENT, m, m.to.clone(), Vec::new());
                    for p in &m.to {
                        waiting.entry(p.clone()).or_default().push(i);
                    }
                }
                if !m.teams.is_empty() {
                    push(TEAM_ASKED, m, asked_teams(m), Vec::new());
                    for t in &m.teams {
                        asked.entry(t.clone()).or_default().push(i);
                    }
                    threads.extend(&m.conversation);
                }
                continue;
            }
            // Only a message to a team, or in a thread you asked one in, can be its reply.
            if (!m.teams.is_empty() || m.conversation.iter().any(|c| threads.contains(c)))
                && !text(m.e, "sender_id").is_some_and(|s| you.is(s))
            {
                let mut replied = Vec::new();
                let mut answers = BTreeSet::new();
                for (t, asks) in &mut asked {
                    let before = asks.len();
                    asks.retain(|&y| {
                        let answered = together(&ms[y], m, m.teams.contains(t));
                        if answered {
                            answers.insert(event_id(TEAM_ASKED, &ms[y].e.id, &asked_teams(&ms[y])));
                        }
                        !answered
                    });
                    if asks.len() < before {
                        replied.push(t.clone());
                    }
                }
                if !replied.is_empty() {
                    let asks: Vec<&str> = answers.iter().map(EventId::as_str).collect();
                    let asks = serde_json::json!(asks).to_string();
                    push(TEAM_REPLIED, m, replied, vec![(ANSWERS, Value::Text(asks))]);
                }
            }
            let Some(p) = &m.from else { continue };
            if let Some(mine) = waiting.get_mut(p) {
                let before = mine.len();
                mine.retain(|&y| !together(&ms[y], m, !m.in_channel));
                if mine.len() < before {
                    push(REPLIED, m, vec![p.clone()], Vec::new());
                }
            }
            let Some(r) = known.get(m.e.id.as_str()) else {
                continue;
            };
            let sure = r.confidence.unwrap_or(0.0);
            if r.found && sure >= SURE && !dismissed.contains(m.e.id.as_str()) {
                push(
                    ASKED_YOU,
                    m,
                    vec![p.clone()],
                    vec![
                        ("how", Value::Text(r.how.clone())),
                        ("confidence", Value::Number(sure)),
                    ],
                );
                open.entry(p.clone()).or_default().push(i);
            }
        }
        out
    }

    /// Make the log hold what the records call for: add each event wanted that is not
    /// there, and take back each of ours that is no longer wanted. One taken back and wanted
    /// again, as when you undo your word on a sender and give it again, is added once more.
    /// One about a team stays while this pass cannot read teams.
    fn follow(&self, events: &[Event], wanted: Vec<Event>, now: Time) -> Result<()> {
        let have: BTreeMap<&str, &Event> = events
            .iter()
            .filter(|e| ours(e))
            .map(|e| (first_id(&e.id), e))
            .collect();
        let ids: BTreeSet<&str> = wanted.iter().map(|e| e.id.as_str()).collect();
        let mut rows = Vec::new();
        for e in &wanted {
            if !have.contains_key(e.id.as_str())
                && let Some(id) = self.unused(&e.id)?
            {
                rows.push(Event { id, ..e.clone() });
            }
        }
        let teams = self.reads_teams();
        for e in have
            .values()
            .filter(|e| !ids.contains(first_id(&e.id)) && (teams || !of_team(e)))
        {
            let gone = gone(&e.id);
            if !self.stored(&gone)? {
                rows.push(Event {
                    id: gone,
                    supersedes: Some(e.id.clone()),
                    deleted: true,
                    ..(*e).clone()
                });
            }
        }
        self.append_all(rows, now)
    }

    /// The id to add an event under: its own the first time, then `<id>~2` and so on, as a
    /// row in the log keeps its id. None while one is stored and not taken back.
    fn unused(&self, id: &EventId) -> Result<Option<EventId>> {
        let mut next = id.clone();
        for time in 2.. {
            if !self.stored(&next)? {
                return Ok(Some(next));
            }
            if !self.stored(&gone(&next))? {
                return Ok(None);
            }
            next = EventId::new(format!("{id}~{time}"));
        }
        Ok(None)
    }

    fn stored(&self, id: &EventId) -> Result<bool> {
        Ok(self
            .db
            .read_sql(|c| {
                c.query_row("SELECT 1 FROM observed WHERE id = ?1", [id.as_str()], |r| {
                    r.get::<_, i64>(0)
                })
                .optional()
            })?
            .is_some())
    }

    /// Append these events at once, recorded no earlier than the last thing stored.
    fn append_all(&self, mut rows: Vec<Event>, now: Time) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut tries = 0;
        loop {
            let last: i64 = self.db.read_sql(|c| {
                c.query_row(
                    "SELECT max(coalesce((SELECT max(recorded_at) FROM observed), 0),
                                coalesce((SELECT max(recorded_at) FROM cursors), 0))",
                    [],
                    |r| r.get(0),
                )
            })?;
            let at = Time(now.0.max(last));
            for e in &mut rows {
                e.recorded_at = at;
            }
            let batch: Vec<Row> = rows.iter().cloned().map(Row::Event).collect();
            match self.db.append(LogId::Observed, at, &batch, None) {
                Ok(_) => return Ok(()),
                Err(_) if tries < 2 => {
                    tries += 1;
                    // Another pass may have added some of them meanwhile.
                    let mut left = Vec::new();
                    for e in rows {
                        if !self.stored(&e.id)? {
                            left.push(e);
                        }
                    }
                    if left.is_empty() {
                        return Ok(());
                    }
                    rows = left;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Once for each ask whose item you dismissed: the situation it raised is dismissed;
    /// if it raised none, the trigger's record keeps the dismissal.
    fn end_dismissed(
        &self,
        events: &[Event],
        known: &BTreeMap<String, Reading>,
        dismissed: &BTreeSet<String>,
        now: Time,
    ) -> Result<()> {
        let handles = Handles::of_world(self.world);
        for record in dismissed {
            if known.get(record).is_none_or(|r| r.dismissed_at.is_some()) {
                continue;
            }
            let from = events
                .iter()
                .find(|e| e.id.as_str() == record)
                .and_then(|e| self.person_sending(e, &handles));
            if let Some(p) = from {
                let asked = event_id(
                    ASKED_YOU,
                    &EventId::new(record.clone()),
                    std::slice::from_ref(&p),
                );
                let raised = self.situations()?.into_iter().find(|s| {
                    s.raised_by.as_ref().map(first_id) == Some(asked.as_str())
                        && matches!(s.state, State::Raised | State::Shown)
                });
                if let Some(s) = raised {
                    self.dismiss(&s.id, now)?;
                } else if self.stored(&asked)? {
                    let fields = BTreeMap::from([
                        ("source".to_owned(), Value::Text(APP_READING.into())),
                        ("after".to_owned(), Value::Text(ASKED_YOU.into())),
                        ("event".to_owned(), Value::Text(asked.as_str().to_owned())),
                    ]);
                    let id = EventId::new(format!(
                        "app-{}",
                        &digest(&(START_DISMISSED, asked.as_str()))[..20]
                    ));
                    if !self.stored(&id)? {
                        self.append_all(
                            vec![Event {
                                id,
                                kind: EventType::new(START_DISMISSED),
                                at: now,
                                recorded_at: now,
                                entities: vec![p],
                                fields,
                                content_key: None,
                                supersedes: None,
                                deleted: false,
                                erased: false,
                            }],
                            now,
                        )?;
                    }
                }
            }
            self.db.write_sql(|tx| {
                tx.execute(
                    "UPDATE asks_read SET dismissed_at = ?2 WHERE record = ?1",
                    params![record, now.0],
                )
            })?;
        }
        Ok(())
    }
}
