//! A draft you confirmed (issue #232; design §11 "Sending a draft you confirmed").
//!
//! On the Rehearse screen you confirm a draft for one choice of a pending situation. That
//! fixes its exact words, and the message the situation rests on gives where it goes: the
//! source it came from, its thread, and the address that person used in it. Your own agent
//! may then read it and send it, when you tell it to. The app sends nothing.
//!
//! - **What may be confirmed.** A draft for a choice that sends its subject a message,
//!   while you may still decide. Not one with no message thread behind it, and not one
//!   that still holds a placeholder in square brackets.
//! - **What it commits.** Nothing: it is stored as your action. The event names the
//!   situation and the choice; the words are in this module's table alone, in a row that
//!   names the person and the record, so erasing either takes them.
//! - **When it stands.** One at a time, until you edit or withdraw it, confirm another,
//!   dismiss the situation or take another choice; until the situation ends or its
//!   deadline passes; and until a message that carries it out is read.
//! - **What carries it out.** A message from you, in its thread, to that person, after you
//!   confirmed and by the deadline, whose words begin with the confirmed words. It takes
//!   the draft's choice and no classifier is asked. What follows the words is not read.

use std::collections::BTreeMap;

use kernel::nouns::{ChoiceTemplateId, EntityId, Event, EventId, Time, Value};
use scoring::observe::{
    Handles, MESSAGE, handle, is_from_self, recipients, sent_by, sources_of, thread_of,
};
use serde::Serialize;
use store::Db;
use store::rusqlite::params;

use super::choices::writes_to_them;
use super::{APP_SOURCE, Advisor, By, Error, Result, Situation, State};
use crate::rehearse::{MAX_DRAFT, is_person};
use crate::triggers;

/// You confirmed a draft.
pub const CONFIRMED: &str = "advisor/confirmed_draft";
/// You edited or withdrew a confirmed draft.
pub const WITHDREW: &str = "advisor/withdrew_draft";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS advisor_drafts (
    event TEXT PRIMARY KEY,
    situation TEXT NOT NULL REFERENCES advisor_situations (id),
    choice TEXT NOT NULL,
    person TEXT NOT NULL,
    record TEXT NOT NULL,
    channel TEXT NOT NULL,
    recipient TEXT NOT NULL,
    thread TEXT NOT NULL,
    text TEXT NOT NULL,
    confirmed_at INTEGER NOT NULL,
    withdrawn_at INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS advisor_drafts_situation ON advisor_drafts (situation);
";

pub(super) fn make(db: &Db) -> Result<()> {
    let have: bool = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 1 FROM sqlite_schema WHERE type = 'table'
             AND name = 'advisor_drafts'",
            [],
            |r| r.get(0),
        )
    })?;
    if !have {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

/// Where a draft for a situation's choice goes: what the message it rests on says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Goes {
    /// The source the thread is in, as your sources are named.
    pub channel: String,
    /// The address or handle they used in it.
    pub recipient: String,
    pub thread: String,
    /// The subject of that message, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(skip)]
    record: EventId,
    #[serde(skip)]
    person: EntityId,
}

/// The draft you confirmed for a situation, as every door gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Confirmed {
    pub situation: String,
    pub choice: ChoiceTemplateId,
    /// The exact words.
    pub text: String,
    pub channel: String,
    pub recipient: String,
    pub thread: String,
    pub confirmed_at: Time,
    /// When it lapses: the situation's deadline.
    pub deadline: Time,
    #[serde(skip)]
    person: EntityId,
    #[serde(skip)]
    withdrawn_at: Option<Time>,
}

impl Confirmed {
    /// Whether a message of yours carries it out.
    fn carried_by(&self, m: &Event, handles: &Handles) -> bool {
        let to = recipients(m);
        m.kind.as_str() == MESSAGE
            && is_from_self(m)
            && self.confirmed_at < m.at
            && m.at <= self.deadline
            && thread_of(m) == Some(self.thread.as_str())
            // A record that names no recipient was sent to its thread.
            && (to.is_empty()
                || to.iter().any(|h| {
                    *h == handle(&self.recipient) || handles.owner(h) == Some(&self.person)
                }))
            && m.fields
                .get("body_text")
                .and_then(Value::as_text)
                .is_some_and(|body| begins_with(body, &self.text))
    }
}

/// Whether a message's words begin with these words, whatever the white space between.
fn begins_with(message: &str, words: &str) -> bool {
    let mut said = message.split_whitespace();
    words.split_whitespace().all(|w| said.next() == Some(w))
}

/// The first placeholder in square brackets a draft still holds.
fn placeholder(text: &str) -> Option<&str> {
    text.match_indices('[').find_map(|(from, _)| {
        let to = from + text[from..].find(']')?;
        (!text[from + 1..to].trim().is_empty()).then(|| &text[from..=to])
    })
}

/// The drafts confirmed for a situation, oldest first.
fn drafts(db: &Db, s: &Situation) -> Result<Vec<Confirmed>> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT choice, text, channel, recipient, thread, confirmed_at, person, withdrawn_at
             FROM advisor_drafts WHERE situation = ?1 ORDER BY rowid",
        )?;
        let rows = q.query_map([&s.id], |r| {
            Ok(Confirmed {
                situation: s.id.clone(),
                choice: ChoiceTemplateId::new(r.get::<_, String>(0)?),
                text: r.get(1)?,
                channel: r.get(2)?,
                recipient: r.get(3)?,
                thread: r.get(4)?,
                confirmed_at: Time(r.get(5)?),
                deadline: s.deadline,
                person: EntityId::new(r.get::<_, String>(6)?),
                withdrawn_at: r.get::<_, Option<i64>>(7)?.map(Time),
            })
        })?;
        rows.collect()
    })?)
}

/// The message a situation rests on: the one that raised it, or the one that event was
/// read off.
fn cited<'e>(s: &Situation, events: &'e [Event]) -> Option<&'e Event> {
    let find = |id: &str| events.iter().find(|e| e.id.as_str() == id);
    let raised = find(s.raised_by.as_ref()?.as_str())?;
    match raised.fields.get("record").and_then(Value::as_text) {
        Some(record) => find(record),
        None => Some(raised),
    }
}

/// The address or handle this person used in a message, as the message writes it.
fn address(m: &Event, person: &EntityId, handles: &Handles) -> Option<String> {
    if sent_by(m, handles) == Some(person) {
        return m.fields.get("sender_id")?.as_text().map(str::to_owned);
    }
    let to: serde_json::Value =
        serde_json::from_str(m.fields.get("recipients")?.as_text()?).ok()?;
    ["to", "cc"]
        .iter()
        .filter_map(|k| to.get(k)?.as_array())
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .find(|h| handles.owner(h) == Some(person))
        .map(str::to_owned)
}

impl Advisor<'_> {
    /// Where a draft for this choice would go, or why it cannot be confirmed.
    pub fn draft_goes(&self, id: &str, choice: &ChoiceTemplateId, now: Time) -> Result<Goes> {
        let s = self.situation(id)?;
        let Some(drafted) = s.choices.iter().find(|c| c.choice == *choice) else {
            return Err(Error::Invalid(format!("{id} has no choice {choice}")));
        };
        let person = drafted.subject(&s.subject);
        if !is_person(self.world, person)
            || !self
                .world
                .schema
                .choices
                .get(drafted.template())
                .is_some_and(writes_to_them)
        {
            return Err(Error::Invalid(
                "only a choice that sends them a message or asks them something has a draft \
                 to confirm"
                    .into(),
            ));
        }
        if !matches!(s.state, State::Raised | State::Shown) || now > s.deadline {
            return Err(Error::Refused(
                "this decision is over, so there is nothing left to send for it".into(),
            ));
        }
        let (events, _) = triggers::observed(self.db, now)?;
        let handles = Handles::of_world(self.world);
        let goes = cited(&s, &events).and_then(|m| {
            Some(Goes {
                channel: sources_of(m).into_iter().next()?,
                recipient: address(m, person, &handles)?,
                thread: thread_of(m)?.to_owned(),
                about: m
                    .fields
                    .get("subject")
                    .and_then(Value::as_text)
                    .map(str::to_owned),
                record: m.id.clone(),
                person: person.clone(),
            })
        });
        goes.ok_or_else(|| {
            Error::Refused("no message thread with them is behind this decision".into())
        })
    }

    /// Confirm a draft for a situation's choice: its exact words, for your agent to send
    /// when you tell it to. It replaces the one confirmed before, and commits nothing.
    pub fn confirm_draft(
        &self,
        id: &str,
        choice: &ChoiceTemplateId,
        text: &str,
        now: Time,
    ) -> Result<Confirmed> {
        if text.trim().is_empty() {
            return Err(Error::Invalid("the draft has no words".into()));
        }
        if text.len() > MAX_DRAFT {
            return Err(Error::Invalid(format!(
                "a draft is at most {MAX_DRAFT} bytes"
            )));
        }
        if let Some(left) = placeholder(text) {
            return Err(Error::Refused(format!("fill in or remove {left} first")));
        }
        let to = self.draft_goes(id, choice, now)?;
        let mut s = self.situation(id)?;
        let event = self.draft_event(&mut s, CONFIRMED, choice, now)?;
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO advisor_drafts
                     (event, situation, choice, person, record, channel, recipient, thread,
                      text, confirmed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    event.id.as_str(),
                    s.id,
                    choice.as_str(),
                    to.person.as_str(),
                    to.record.as_str(),
                    to.channel,
                    to.recipient,
                    to.thread,
                    text,
                    now.0
                ],
            )
        })?;
        Ok(Confirmed {
            situation: s.id,
            choice: choice.clone(),
            text: text.to_owned(),
            channel: to.channel,
            recipient: to.recipient,
            thread: to.thread,
            confirmed_at: now,
            deadline: s.deadline,
            person: to.person,
            withdrawn_at: None,
        })
    }

    /// Withdraw the confirmed draft, as editing its words does. With none, nothing is
    /// written.
    pub fn withdraw_draft(&self, id: &str, now: Time) -> Result<()> {
        let Some(d) = self.confirmed_draft(id, now)? else {
            return Ok(());
        };
        let mut s = self.situation(id)?;
        self.draft_event(&mut s, WITHDREW, &d.choice, now)?;
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE advisor_drafts SET withdrawn_at = ?2
                 WHERE situation = ?1 AND withdrawn_at IS NULL",
                params![s.id, now.0],
            )
        })?;
        Ok(())
    }

    /// The draft you confirmed for a situation, while it stands.
    pub fn confirmed_draft(&self, id: &str, now: Time) -> Result<Option<Confirmed>> {
        let s = self.situation(id)?;
        let Some(d) = drafts(self.db, &s)?.pop() else {
            return Ok(None);
        };
        let open = match s.state {
            State::Raised | State::Shown => true,
            State::Acted => s
                .taken
                .as_ref()
                .is_some_and(|t| t.by == By::You && t.choice.as_ref() == Some(&d.choice)),
            _ => false,
        };
        if !open || now > s.deadline || d.withdrawn_at.is_some() {
            return Ok(None);
        }
        let (events, _) = triggers::observed(self.db, now)?;
        let handles = Handles::of_world(self.world);
        let sent = events.iter().any(|m| d.carried_by(m, &handles));
        Ok((!sent).then_some(d))
    }

    /// The messages that carry out the draft that stood when each was sent, with the
    /// index of its choice.
    pub(super) fn carried_out(
        &self,
        s: &Situation,
        events: &[Event],
    ) -> Result<BTreeMap<EventId, (Event, usize)>> {
        let drafts = drafts(self.db, s)?;
        if drafts.is_empty() {
            return Ok(BTreeMap::new());
        }
        let handles = Handles::of_world(self.world);
        Ok(events
            .iter()
            .filter(|m| !s.considered.contains(&m.id))
            .filter(|m| s.dismissed_at.is_none_or(|at| m.at <= at))
            .filter_map(|m| {
                let d = drafts.iter().rfind(|d| d.confirmed_at < m.at)?;
                let stood = d.withdrawn_at.is_none_or(|at| m.at <= at);
                let i = s.index_of(d.choice.as_str())?;
                (stood && d.carried_by(m, &handles)).then(|| (m.id.clone(), (m.clone(), i)))
            })
            .collect())
    }

    /// Your action on a draft, in the observed log: the situation and the choice, never
    /// the words.
    fn draft_event(
        &self,
        s: &mut Situation,
        kind: &str,
        choice: &ChoiceTemplateId,
        now: Time,
    ) -> Result<Event> {
        let fields =
            BTreeMap::from([("choice".to_owned(), Value::Text(choice.as_str().to_owned()))]);
        let event = self.situation_event(s, kind, fields, APP_SOURCE, now, now)?;
        self.save(s)?;
        Ok(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_begins_with_the_words_whatever_the_white_space() {
        assert!(begins_with(
            "Yes,\r\n  Friday works.\n\nSam",
            "Yes, Friday works."
        ));
        assert!(begins_with("Yes", "Yes"));
        assert!(!begins_with("Yesterday", "Yes"));
        assert!(!begins_with("Yes, Friday", "Yes, Friday works."));
        assert!(!begins_with("Hi. Yes", "Yes"));
    }

    #[test]
    fn a_placeholder_is_anything_left_in_square_brackets() {
        assert_eq!(placeholder("On [date], by [name]."), Some("[date]"));
        assert_eq!(placeholder("[ ] and [] then [a\nb]"), Some("[a\nb]"));
        assert_eq!(placeholder("a[ or ] b"), Some("[ or ]"));
        assert_eq!(placeholder("On Friday (by noon)."), None);
        assert_eq!(placeholder("1] and [2"), None);
    }
}
