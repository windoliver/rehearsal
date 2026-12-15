//! Who a record is from, which sources carry a person, and the reply observer (§08
//! "Settling silence").
//!
//! A record follows the envelope of §10: a message has type `message`, and its fields
//! hold `is_from_self`, `sender_id`, `recipients` (JSON text, `{"to": [], "cc": []}`) and
//! `seen_via` (JSON text, a list of `{"source", "account_id", "native_id"}`). A source in
//! `seen_via` is named as its cursor is.
//!
//! A record is from an entity when it is not from you and its sender's handle is one of
//! the entity's keys. When the world knows no owner for the sender, or the record has no
//! sender, it is from every entity it names.
//!
//! A reply comes in the conversation of the message it answers (§07 step 2, "first msg
//! from maya in thread th_2291"). A message names its thread in `thread_id`; a mail
//! importer that finds no References header names the message it answers, so a
//! message's conversation is its thread and every thread above it, followed through the
//! records whose `seen_via` ids they are. A question keeps its stimulus's conversation
//! as digests of those ids ([`conversation`]); one that keeps none, because the stimulus
//! named no thread or the question was asked before conversations were kept, is
//! answered by any message from the subject, as before.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use kernel::api::Observer;
use kernel::engine::World;
use kernel::ledger::{ObserverKey, digest};
use kernel::nouns::{EntityId, Event, EventId, EventType, Span, Time, Value};
use kernel::questions::{AnswerShape, Log, Question, Reading, VoidReason, time_unit};

/// The observer a question template names to be settled by a reply: "a message from the
/// subject arrives in the window".
pub const REPLY: &str = "scoring/reply";

/// The reply observer's version. Raise it whenever what [`ReplyObserver`] reads, or how
/// it reads it, changes: the set-up key names it, so the change starts a new track record.
///
/// Version 2 passes over a message a machine sent (issue #234). A forecast opened under
/// version 1 is still read as version 1 read it.
pub const REPLY_VERSION: &str = "2";

/// The envelope's type for a message (§10).
pub const MESSAGE: &str = "message";

/// The reply observer as a set-up key names it: its version, and the messages it reads.
pub fn reply_key() -> ObserverKey {
    ObserverKey {
        observer: REPLY.into(),
        version: REPLY_VERSION.into(),
        reads: vec![EventType::new(MESSAGE)],
    }
}

/// How far back a source counts as one that carries a person (§08 "Settling silence").
pub const CARRIER_DAYS: i64 = 90;

/// An address, a name or an account as a handle: lower case, runs of space made one.
pub fn handle(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Every entity's handles, from the keys it is identified by across sources.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handles {
    owner: BTreeMap<String, EntityId>,
}

impl Handles {
    pub fn of_world(world: &World) -> Handles {
        let mut owner = BTreeMap::new();
        for entity in world.entities.values() {
            for key in entity.keys.values() {
                owner.insert(handle(key), entity.id.clone());
            }
        }
        Handles { owner }
    }

    /// Give a handle to an entity, or to none, over what the keys say: an identity link
    /// (package 2.1) decides who a handle is now, as a merge or its undoing leaves it.
    pub fn link(&mut self, text: &str, entity: Option<EntityId>) {
        let h = handle(text);
        match entity {
            Some(e) => {
                self.owner.insert(h, e);
            }
            None => {
                self.owner.remove(&h);
            }
        }
    }

    /// The entity a handle belongs to.
    pub fn owner(&self, text: &str) -> Option<&EntityId> {
        self.owner.get(&handle(text))
    }
}

/// Which records a machine sent (issue #128): the mark ingest put on a record
/// (`automated: true`), with your overrules per sender laid over it. A sender you say is a
/// machine has every record read as automated; one you say is a person has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Automated {
    by_sender: BTreeMap<String, bool>,
}

impl Automated {
    /// The marks with these overrules: a sender's handle, and whether it is a machine.
    pub fn new(overrules: impl IntoIterator<Item = (String, bool)>) -> Automated {
        Automated {
            by_sender: overrules
                .into_iter()
                .map(|(sender, machine)| (handle(&sender), machine))
                .collect(),
        }
    }

    /// The record is read as a machine's.
    pub fn is(&self, e: &Event) -> bool {
        let sender = e.fields.get("sender_id").and_then(Value::as_text);
        match sender.and_then(|s| self.by_sender.get(&handle(s))) {
            Some(machine) => *machine,
            None => e.fields.get("automated") == Some(&Value::Bool(true)),
        }
    }

    /// The senders you say are people.
    pub fn people(&self) -> impl Iterator<Item = &str> {
        self.by_sender
            .iter()
            .filter(|(_, machine)| !**machine)
            .map(|(s, _)| s.as_str())
    }
}

/// The record says you wrote it.
pub fn is_from_self(e: &Event) -> bool {
    e.fields.get("is_from_self") == Some(&Value::Bool(true))
}

/// The entity whose handle sent the record, if the world knows it. Never you.
pub fn sent_by<'h>(e: &Event, handles: &'h Handles) -> Option<&'h EntityId> {
    if is_from_self(e) {
        return None;
    }
    handles.owner(e.fields.get("sender_id")?.as_text()?)
}

/// The record is from `subject`.
pub fn is_from(e: &Event, subject: &EntityId, handles: &Handles) -> bool {
    if is_from_self(e) {
        return false;
    }
    let sender = e.fields.get("sender_id").and_then(Value::as_text);
    match sender.and_then(|s| handles.owner(s)) {
        Some(owner) => owner == subject,
        None => e.touches(subject),
    }
}

/// The entities a record is from, is sent to or names: each it [`is_about`].
pub(crate) fn about(e: &Event, handles: &Handles) -> BTreeSet<EntityId> {
    let mut who: BTreeSet<EntityId> = e.entities.iter().cloned().collect();
    who.extend(sent_by(e, handles).cloned());
    who.extend(
        recipients(e)
            .iter()
            .filter_map(|h| handles.owner(h))
            .cloned(),
    );
    who
}

/// The record is from `subject`, is sent to it, or names it.
pub fn is_about(e: &Event, subject: &EntityId, handles: &Handles) -> bool {
    e.touches(subject)
        || is_from(e, subject, handles)
        || recipients(e)
            .iter()
            .any(|h| handles.owner(h) == Some(subject))
}

/// The handles a message was sent to.
pub fn recipients(e: &Event) -> Vec<String> {
    let Some(text) = e.fields.get("recipients").and_then(Value::as_text) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    ["to", "cc"]
        .iter()
        .filter_map(|k| json.get(k)?.as_array().cloned())
        .flatten()
        .filter_map(|v| v.as_str().map(handle))
        .collect()
}

/// One key of each route a record was seen via: `source` or `native_id`.
fn seen_via(e: &Event, key: &str) -> Vec<String> {
    let Some(text) = e.fields.get("seen_via").and_then(Value::as_text) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    json.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.get(key)?.as_str().map(str::to_owned))
        .collect()
}

/// The sources a record was seen via.
pub fn sources_of(e: &Event) -> Vec<String> {
    seen_via(e, "source")
}

/// The thread a record names, if it names one.
pub fn thread_of(e: &Event) -> Option<&str> {
    e.fields
        .get("thread_id")
        .and_then(Value::as_text)
        .filter(|t| !t.trim().is_empty())
}

/// How a question keeps an id of a conversation: its digest. The id itself is never
/// stored with the question.
fn kept(id: &str) -> String {
    digest(&id)
}

/// Each known record's line back: from the ids its sources know it by to the thread it
/// names.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    /// From an id to each thread above it, with how many records say so.
    up: BTreeMap<String, BTreeMap<String, usize>>,
}

impl Lines {
    pub fn of<'e>(events: impl IntoIterator<Item = &'e Event>) -> Lines {
        let mut lines = Lines::default();
        for e in events {
            lines.extend(Lines::steps(e));
        }
        lines
    }

    /// What one record says: each id its sources know it by, under the thread it names.
    pub(crate) fn steps(e: &Event) -> BTreeSet<(String, String)> {
        let Some(thread) = thread_of(e) else {
            return BTreeSet::new();
        };
        seen_via(e, "native_id")
            .into_iter()
            .map(|id| (id, thread.to_owned()))
            .collect()
    }

    pub(crate) fn extend(&mut self, steps: BTreeSet<(String, String)>) {
        for (id, thread) in steps {
            *self.up.entry(id).or_default().entry(thread).or_default() += 1;
        }
    }

    /// Take back what one record said.
    pub(crate) fn remove(&mut self, steps: BTreeSet<(String, String)>) {
        for (id, thread) in steps {
            if let Some(up) = self.up.get_mut(&id)
                && let Some(said) = up.get_mut(&thread)
            {
                *said -= 1;
                if *said == 0 {
                    up.remove(&thread);
                }
            }
        }
    }

    /// A record's own ids, its thread and every thread above them: the line a question it
    /// opens keeps. Empty when it names no thread.
    fn line_of(&self, e: &Event) -> BTreeSet<String> {
        let Some(thread) = thread_of(e) else {
            return BTreeSet::new();
        };
        let mut from = seen_via(e, "native_id");
        from.push(thread.to_owned());
        self.above(from)
    }

    /// These ids and every thread above them.
    fn above(&self, from: impl IntoIterator<Item = String>) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut next: Vec<String> = from.into_iter().collect();
        while let Some(d) = next.pop() {
            let up = self.up.get(&d);
            if found.insert(d)
                && let Some(up) = up
            {
                next.extend(up.keys().cloned());
            }
        }
        found
    }
}

/// The conversation `stimulus` opens a question in, as the question keeps it: digests of
/// the ids its sources know it by, its thread and every thread above it in `known`.
/// Empty when it names no thread.
pub fn conversation(stimulus: &Event, known: &Lines) -> Vec<String> {
    known.line_of(stimulus).iter().map(|id| kept(id)).collect()
}

/// The sources that carried a record from `subject`, other than yours, in the 90 days
/// before `before`. Only records dated before `before` are read.
pub fn carriers<'e>(
    events: impl IntoIterator<Item = &'e Event>,
    subject: &EntityId,
    before: Time,
    handles: &Handles,
) -> BTreeSet<String> {
    let since = before.plus(Span(-CARRIER_DAYS * 86_400));
    events
        .into_iter()
        .filter(|e| since <= e.at && e.at < before && is_from(e, subject, handles))
        .flat_map(sources_of)
        .collect()
}

/// "A message from the subject arrives in the window, in the conversation": `yes` at the
/// first one, `no` once every source that could carry it is read past the due time, void
/// after the grace when none is. A question whose answer is a number asks how long until
/// that first message: the time since it opened, in the answer's unit, and void,
/// unanswered, when none came. A void condition of the question in the window before the
/// answer voids it, as the kernel's predicates do.
///
/// A message is in the conversation when its thread, or a thread above it, is one the
/// question keeps, or one on its stimulus's line as stored now. A message that names no
/// thread is in none. With no conversation, any message from the subject answers. A
/// message a machine sent, such as an out-of-office reply, answers nothing.
pub struct ReplyObserver<'h> {
    pub subject: EntityId,
    pub opened: Time,
    pub due: Time,
    pub grace: Span,
    pub void_if: Vec<EventType>,
    pub handles: &'h Handles,
    /// Which records a machine sent. None reads each as a reply, as version 1 did.
    pub automated: Option<&'h Automated>,
    /// The record that opened the question, if the question names it.
    pub stimulus: Option<EventId>,
    /// The question's conversation, as it keeps it; empty for any.
    pub conversation: BTreeSet<String>,
    /// For an answer in a unit of time, the seconds in it. None for yes or no.
    pub unit_seconds: Option<i64>,
    /// The lines back of the whole log, when what is read is only a part of it.
    pub(crate) lines: Option<&'h Lines>,
}

impl<'h> ReplyObserver<'h> {
    pub fn for_question(
        q: &Question,
        handles: &'h Handles,
        automated: Option<&'h Automated>,
    ) -> ReplyObserver<'h> {
        ReplyObserver {
            subject: q.subject.clone(),
            opened: q.opened,
            due: q.due,
            grace: q.grace,
            void_if: q.void_if.iter().map(|v| v.event.clone()).collect(),
            handles,
            automated,
            stimulus: q.stimulus.clone(),
            conversation: q.conversation.iter().cloned().collect(),
            unit_seconds: match &q.answer {
                AnswerShape::Number { unit } => Some(time_unit(unit).unwrap_or(1)),
                AnswerShape::Outcomes(_) => None,
            },
            lines: None,
        }
    }
}

impl Observer for ReplyObserver<'_> {
    fn read(&self, log: &Log) -> Reading {
        let mut window: Vec<&Event> = log
            .events
            .iter()
            .filter(|e| self.opened < e.at && e.at <= self.due)
            .collect();
        window.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        let from = |e: &&Event| {
            e.kind.as_str() == MESSAGE
                && is_from(e, &self.subject, self.handles)
                && !self.automated.is_some_and(|a| a.is(e))
        };
        let mut replies = window.iter().filter(|e| from(e) && !e.erased).copied();
        let reply = if self.conversation.is_empty() {
            replies.next()
        } else {
            // The lines back are read from the whole log only when someone wrote.
            let mut known = None;
            replies.find(|e| {
                let Some(thread) = thread_of(e) else {
                    return false;
                };
                let (lines, ours) = known.get_or_insert_with(|| {
                    let lines = match self.lines {
                        Some(lines) => Cow::Borrowed(lines),
                        None => Cow::Owned(Lines::of(&log.events)),
                    };
                    let mut ours = self.conversation.clone();
                    // The stimulus as stored now, with what is known above it since.
                    if let Some(s) = log
                        .events
                        .iter()
                        .find(|stored| Some(&stored.id) == self.stimulus.as_ref())
                    {
                        ours.extend(lines.line_of(s).iter().map(|id| kept(id)));
                    }
                    (lines, ours)
                });
                lines
                    .above([thread.to_owned()])
                    .iter()
                    .any(|id| ours.contains(&kept(id)))
            })
        };
        // The question's own void condition, if it came before the answer.
        if let Some(void) = window
            .iter()
            .find(|e| self.void_if.contains(&e.kind) && is_about(e, &self.subject, self.handles))
            && reply.is_none_or(|r| void.at <= r.at)
        {
            return Reading::Void(VoidReason::Condition(void.kind.to_string()));
        }
        match reply {
            Some(r) => Reading::Value {
                value: match self.unit_seconds {
                    Some(unit) => Value::Number(r.at.since(self.opened).0 as f64 / unit as f64),
                    None => Value::Text("yes".into()),
                },
                cites: vec![r.id.clone()],
            },
            None if window.iter().any(|e| e.erased && from(e)) => Reading::Void(VoidReason::Erased),
            None if log.read_to >= self.due => match self.unit_seconds {
                Some(_) => Reading::Void(VoidReason::Unanswered),
                None => Reading::Value {
                    value: Value::Text("no".into()),
                    cites: Vec::new(),
                },
            },
            None if log.now > self.due.plus(self.grace) => Reading::Void(VoidReason::NotObservable),
            None => Reading::NotYet,
        }
    }
}
