//! An action item: one promise, with its owner, what was promised, to whom, in which
//! thread, the sentence it came from, and where it stands (design §08 "Action item").

use kernel::nouns::{EntityId, EventId, Time};
use scoring::calendar::WorkingHours;
use serde::Serialize;
use store::rusqlite::{self, Connection, OptionalExtension, Row, params};

use crate::GRACE;

/// Who made a promise, or who it was made to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Party {
    You,
    /// Someone named in the record: their handle, and the entity it belongs to when the
    /// world knows it.
    Person {
        handle: String,
        entity: Option<EntityId>,
    },
    /// A speaker the record does not name, such as "speaker 3" of a transcript.
    Unnamed {
        label: String,
    },
}

impl Party {
    /// The key a person's record of promises is kept under: "you", their entity, or
    /// their handle.
    pub fn key(&self) -> String {
        match self {
            Party::You => crate::YOU.into(),
            Party::Person {
                entity: Some(e), ..
            } => e.to_string(),
            Party::Person { handle, .. } => handle.clone(),
            Party::Unnamed { label } => format!("unnamed:{label}"),
        }
    }

    /// How a screen names them.
    pub fn name(&self) -> String {
        match self {
            Party::You => "You".into(),
            Party::Person {
                entity: Some(e), ..
            } => e.to_string(),
            Party::Person { handle, .. } => handle.clone(),
            Party::Unnamed { label } => format!("Unnamed speaker ({label})"),
        }
    }

    pub fn is_you(&self) -> bool {
        matches!(self, Party::You)
    }

    pub fn is_unnamed(&self) -> bool {
        matches!(self, Party::Unnamed { .. })
    }

    pub fn entity(&self) -> Option<&EntityId> {
        match self {
            Party::Person { entity, .. } => entity.as_ref(),
            _ => None,
        }
    }

    pub(crate) fn columns(&self) -> (&'static str, String, Option<String>) {
        match self {
            Party::You => ("you", crate::YOU.into(), None),
            Party::Person { handle, entity } => (
                "person",
                handle.clone(),
                entity.as_ref().map(|e| e.to_string()),
            ),
            Party::Unnamed { label } => ("unnamed", label.clone(), None),
        }
    }

    pub(crate) fn from_columns(kind: &str, value: String, entity: Option<String>) -> Party {
        match kind {
            "you" => Party::You,
            "unnamed" => Party::Unnamed { label: value },
            _ => Party::Person {
                handle: value,
                entity: entity.map(EntityId::new),
            },
        }
    }
}

/// Where an item stands. `Maybe` and `Open` are live; the rest are ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Not sure enough to list: low confidence, an unnamed speaker, or a source still
    /// being measured.
    Maybe,
    Open,
    /// A later record shows it done. Kept by its date or not is in `kept`.
    Done,
    /// The person it was promised to let the owner off.
    Released,
    /// No record shows it done by its date and the grace, and the sources where it
    /// would show were read past that.
    Broken,
    /// No record shows it done, and nothing could tell whether it was.
    Unobserved,
    /// You said it was not a promise.
    Dismissed,
    /// Left in "maybe" for 14 days.
    Expired,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Maybe => "maybe",
            State::Open => "open",
            State::Done => "done",
            State::Released => "released",
            State::Broken => "broken",
            State::Unobserved => "unobserved",
            State::Dismissed => "dismissed",
            State::Expired => "expired",
        }
    }

    pub fn parse(text: &str) -> Option<State> {
        Some(match text {
            "maybe" => State::Maybe,
            "open" => State::Open,
            "done" => State::Done,
            "released" => State::Released,
            "broken" => State::Broken,
            "unobserved" => State::Unobserved,
            "dismissed" => State::Dismissed,
            "expired" => State::Expired,
            _ => return None,
        })
    }

    pub fn live(self) -> bool {
        matches!(self, State::Maybe | State::Open)
    }
}

/// How a record can show the promise done: by rule, when the promise is only to write
/// back and the owner then writes in the thread; otherwise only the judge can read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowsAs {
    Reply,
    Judge,
}

impl ShowsAs {
    pub fn name(self) -> &'static str {
        match self {
            ShowsAs::Reply => "reply",
            ShowsAs::Judge => "judge",
        }
    }
}

/// One promise.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    pub id: String,
    pub owner: Party,
    pub to: Party,
    pub what: String,
    /// The sentence it came from, as the record has it.
    pub sentence: String,
    /// The record it came from.
    pub record: EventId,
    pub source: String,
    pub thread: Option<String>,
    /// The record that states it has an unnamed speaker.
    pub unnamed_speaker: bool,
    /// When the record that states it was made.
    pub found_at: Time,
    /// When the app found it.
    pub listed_at: Time,
    /// The date agreed, as moved or corrected. None: no date was given.
    pub due: Option<Time>,
    /// The date is the day an ask named, read from its text, and no one has corrected it
    /// since: it carries no forecast and counts in no kept rate (issue #264).
    pub due_from_text: bool,
    /// For an item with no date: when it is reviewed, 14 days after it was made, or 7 for
    /// an ask in a chat.
    pub review_at: Option<Time>,
    pub shows_as: ShowsAs,
    pub confidence: f64,
    /// The gateway's label of the call that found it: the rule its derived text keeps.
    pub label: String,
    pub state: State,
    /// For a done item with a date: done by that date.
    pub kept: Option<bool>,
    pub ended_at: Option<Time>,
    /// Your answer, if you gave one: confirmed or dismissed.
    pub answered: Option<String>,
    /// The kept-by-date forecast when it opened, from the owner's record.
    pub p_kept: Option<f64>,
    /// How many records state it.
    pub mentions: u32,
}

impl Item {
    /// When it ends if nothing closes it first: its date and the grace, or its review
    /// date.
    pub fn end(&self) -> Option<Time> {
        match (self.due, self.review_at) {
            (Some(due), _) => Some(due.plus(GRACE)),
            (None, Some(review)) => Some(review),
            (None, None) => None,
        }
    }

    /// Past its date where these hours are kept, inside the grace.
    pub fn late(&self, hours: &WorkingHours, now: Time) -> bool {
        self.state == State::Open && self.due.is_some_and(|d| now > hours.ends(d))
    }

    /// You owe it.
    pub fn yours(&self) -> bool {
        self.owner.is_you()
    }
}

pub(crate) const COLUMNS: &str = "i.id, i.owner_kind, i.owner, i.owner_entity, i.to_kind, \
    i.to_whom, i.to_entity, i.what, i.sentence, i.record, i.source, i.thread, \
    i.unnamed_speaker, i.found_at, i.listed_at, i.due, i.review_at, i.shows_as, i.confidence, \
    i.label, i.state, i.kept, i.ended_at, i.answered, i.p_kept, \
    (SELECT count(*) FROM commitments_mentions m WHERE m.item = i.id), \
    coalesce((SELECT k.kind = 'dated' FROM commitments_marks k \
              WHERE k.item = i.id AND k.due IS NOT NULL ORDER BY k.seq DESC LIMIT 1), 0)";

pub(crate) fn from_row(r: &Row<'_>) -> rusqlite::Result<Item> {
    let state: String = r.get(20)?;
    Ok(Item {
        id: r.get(0)?,
        owner: Party::from_columns(&r.get::<_, String>(1)?, r.get(2)?, r.get(3)?),
        to: Party::from_columns(&r.get::<_, String>(4)?, r.get(5)?, r.get(6)?),
        what: r.get(7)?,
        sentence: r.get(8)?,
        record: EventId::new(r.get::<_, String>(9)?),
        source: r.get(10)?,
        thread: r.get(11)?,
        unnamed_speaker: r.get(12)?,
        found_at: Time(r.get(13)?),
        listed_at: Time(r.get(14)?),
        due: r.get::<_, Option<i64>>(15)?.map(Time),
        due_from_text: r.get(26)?,
        review_at: r.get::<_, Option<i64>>(16)?.map(Time),
        shows_as: if r.get::<_, String>(17)? == "reply" {
            ShowsAs::Reply
        } else {
            ShowsAs::Judge
        },
        confidence: r.get(18)?,
        label: r.get(19)?,
        state: State::parse(&state).unwrap_or(State::Unobserved),
        kept: r.get(21)?,
        ended_at: r.get::<_, Option<i64>>(22)?.map(Time),
        answered: r.get(23)?,
        p_kept: r.get(24)?,
        mentions: r.get(25)?,
    })
}

pub(crate) fn query(
    c: &Connection,
    condition: &str,
    args: &[&dyn rusqlite::ToSql],
) -> rusqlite::Result<Vec<Item>> {
    let mut q = c.prepare(&format!(
        "SELECT {COLUMNS} FROM commitments_items i WHERE {condition} ORDER BY i.seq"
    ))?;
    let rows = q.query_map(args, from_row)?;
    rows.collect()
}

pub(crate) fn one(c: &Connection, id: &str) -> rusqlite::Result<Option<Item>> {
    c.query_row(
        &format!("SELECT {COLUMNS} FROM commitments_items i WHERE i.id = ?1"),
        [id],
        from_row,
    )
    .optional()
}

/// The mark of a date read from an ask's text, the day it named.
pub const DATED: &str = "dated";

/// A mark: what happened to an item, and what shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Mark {
    pub kind: String,
    pub at: Time,
    pub record: Option<EventId>,
    pub due: Option<Time>,
    pub by: String,
}

pub(crate) fn put_mark(tx: &Connection, item: &str, m: &Mark, now: Time) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO commitments_marks (item, kind, at, record, due, by, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            item,
            m.kind,
            m.at.0,
            m.record.as_ref().map(EventId::as_str),
            m.due.map(|d| d.0),
            m.by,
            now.0
        ],
    )?;
    Ok(())
}

impl Mark {
    pub(crate) fn new(kind: &str, at: Time, record: Option<&EventId>, by: &str) -> Mark {
        Mark {
            kind: kind.into(),
            at,
            record: record.cloned(),
            due: None,
            by: by.into(),
        }
    }

    pub(crate) fn with_due(mut self, due: Option<Time>) -> Mark {
        self.due = due;
        self
    }
}

pub(crate) fn marks(c: &Connection, item: &str) -> rusqlite::Result<Vec<Mark>> {
    let mut q = c.prepare(
        "SELECT kind, at, record, due, by FROM commitments_marks WHERE item = ?1 ORDER BY seq",
    )?;
    let rows = q.query_map([item], |r| {
        Ok(Mark {
            kind: r.get(0)?,
            at: Time(r.get(1)?),
            record: r.get::<_, Option<String>>(2)?.map(EventId::new),
            due: r.get::<_, Option<i64>>(3)?.map(Time),
            by: r.get(4)?,
        })
    })?;
    rows.collect()
}

/// End a live item.
pub(crate) fn end(
    tx: &Connection,
    item: &str,
    state: State,
    kept: Option<bool>,
    at: Time,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE commitments_items SET state = ?2, kept = ?3, ended_at = ?4
         WHERE id = ?1 AND state IN ('maybe', 'open')",
        params![item, state.name(), kept, at.0],
    )?;
    Ok(())
}
