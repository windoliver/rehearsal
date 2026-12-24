//! What the items command and the context of an entity show (Builds 11 and 12): open
//! items in both directions, the "maybe" list, each owner's record on dated promises,
//! and extraction's score per source.

use kernel::nouns::{EntityId, Event, EventId, Span, Time, Value};
use scoring::calendar::WorkingHours;
use serde::Serialize;
use store::Db;

use crate::extract::People;
use crate::item::{self, Item, Party, State};
use crate::kept::KeptRate;
use crate::records;
use crate::sources::SourceScore;
use crate::{AT_RISK_BELOW, AT_RISK_DAYS, Commitments, MAYBE_FOR, Result};

/// One item as a list shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    pub item: Item,
    /// Past its date, inside the grace.
    pub late: bool,
    /// The kept-by-date forecast is under 50% with 2 working days or fewer left.
    pub at_risk: bool,
    /// The owner's record on dated promises.
    pub record_of_owner: KeptRate,
    /// For an item in "maybe": when it leaves the list if no one answers.
    pub leaves_at: Option<Time>,
}

/// The items command's view.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Lists {
    pub you_owe: Vec<Shown>,
    /// Coding-agent sessions waiting for your answer, listed under "You owe" too.
    pub waiting_sessions: Vec<WaitingSession>,
    pub owed_to_you: Vec<Shown>,
    pub maybe: Vec<Shown>,
    pub sources: Vec<SourceScore>,
}

/// A coding-agent session whose latest turn is the agent's question to you (#274). It is
/// listed under "You owe" until you answer in the session. No item is stored for it: it is
/// read from the session's records each time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WaitingSession {
    /// The record of the question.
    pub record: EventId,
    /// The session's thread: `<agent>:<session id>`.
    pub thread: String,
    /// The session by its agent, its title or the start of its id, and its project
    /// folder: "Claude Code session “Kite launch page” in kite".
    pub name: String,
    /// What it asks you.
    pub question: String,
    /// When it asked.
    pub asked_at: Time,
}

/// The coding-agent sessions waiting for your answer, earliest first. They are read from
/// the records alone, so a data folder that never held an item lists them too.
pub fn waiting_sessions(db: &Db) -> Result<Vec<WaitingSession>> {
    Ok(records::waiting(db)?
        .iter()
        .map(|r| WaitingSession::of(&r.event))
        .collect())
}

impl WaitingSession {
    fn of(e: &Event) -> WaitingSession {
        let text = |name: &str| {
            e.fields
                .get(name)
                .and_then(Value::as_text)
                .filter(|t| !t.is_empty())
        };
        let agent = match text("agent") {
            Some("claude-code") => "Claude Code",
            Some("codex") => "Codex",
            Some(other) => other,
            None => "Agent",
        };
        let thread = text("thread_id").unwrap_or_default();
        let named = match text("subject") {
            Some(title) => format!("“{title}”"),
            None => thread
                .split(':')
                .nth(1)
                .map(|id| id.chars().take(8).collect())
                .unwrap_or_default(),
        };
        let project = text("project")
            .and_then(|p| p.trim_end_matches('/').rsplit('/').next())
            .map(|p| format!(" in {p}"))
            .unwrap_or_default();
        WaitingSession {
            record: e.id.clone(),
            thread: thread.to_owned(),
            name: format!("{agent} session {named}{project}"),
            question: text("asks").unwrap_or_default().to_owned(),
            asked_at: e.at,
        }
    }
}

/// Which way a promise goes, from you.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    YouOwe,
    OwedToYou,
}

/// One promise between you and an entity, for its context.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Between {
    pub item: String,
    pub way: Way,
    /// The owner is a speaker no one has named.
    pub unnamed: bool,
    pub state: State,
    pub what: String,
    pub sentence: String,
    pub due: Option<Time>,
}

/// Whether at most `days` working days are left before `due`: a second more of working
/// time than that passes only after it.
fn few_days_left(hours: &WorkingHours, now: Time, due: Time, days: i64) -> bool {
    match hours.after(now, Span(days * hours.day().0 + 1)) {
        Ok(after) => after > due,
        Err(_) => due.since(now).0 <= days * 86_400,
    }
}

impl Commitments<'_> {
    /// One item.
    pub fn item(&self, id: &str) -> Result<Option<Item>> {
        Ok(self.db.read_sql(|c| item::one(c, id))?)
    }

    /// Every item, in the order found.
    pub fn all(&self) -> Result<Vec<Item>> {
        Ok(self.db.read_sql(|c| item::query(c, "1", &[]))?)
    }

    /// Show one item as of `now`.
    pub fn shown(&self, item: Item, hours: &WorkingHours, now: Time) -> Result<Shown> {
        let record_of_owner = self.kept_rate(&item.owner.key(), now)?;
        let open = item.state == State::Open;
        let at_risk = open
            && item.due.map(|d| hours.ends(d)).is_some_and(|due| {
                now <= due
                    && item.p_kept.is_some_and(|p| p < AT_RISK_BELOW)
                    && few_days_left(hours, now, due, AT_RISK_DAYS)
            });
        Ok(Shown {
            late: item.late(hours, now),
            at_risk,
            record_of_owner,
            leaves_at: (item.state == State::Maybe).then(|| item.listed_at.plus(MAYBE_FOR)),
            item,
        })
    }

    /// Open items in both directions, the sessions waiting for your answer, the "maybe"
    /// list, and the score per source.
    pub fn lists(&self, hours: &WorkingHours, now: Time) -> Result<Lists> {
        let live = self
            .db
            .read_sql(|c| item::query(c, "i.state IN ('maybe', 'open')", &[]))?;
        let mut lists = Lists {
            you_owe: Vec::new(),
            waiting_sessions: waiting_sessions(self.db)?,
            owed_to_you: Vec::new(),
            maybe: Vec::new(),
            sources: self.sources()?,
        };
        for item in live {
            let shown = self.shown(item, hours, now)?;
            match (shown.item.state, shown.item.owner.is_you()) {
                (State::Maybe, _) => lists.maybe.push(shown),
                (_, true) => lists.you_owe.push(shown),
                (_, false) => lists.owed_to_you.push(shown),
            }
        }
        // The soonest date first. Then those with none, the newest first: what someone
        // asked two weeks ago and named no day for matters least.
        let by_date = |a: &Shown, b: &Shown| {
            let due = |s: &Shown| s.item.due.unwrap_or(Time::LATEST);
            due(a)
                .cmp(&due(b))
                .then(b.item.found_at.cmp(&a.item.found_at))
        };
        lists.you_owe.sort_by(by_date);
        lists.owed_to_you.sort_by(by_date);
        lists
            .maybe
            .sort_by_key(|s| std::cmp::Reverse(s.item.listed_at));
        Ok(lists)
    }

    /// The live promises between you and `entity`: what you owe them and what they owe
    /// you. A party is the entity when it was found to be, when `people` says its handle
    /// is theirs, or when its handle is the entity's id.
    pub fn between(&self, entity: &EntityId, people: &dyn People) -> Result<Vec<Between>> {
        let live = self
            .db
            .read_sql(|c| item::query(c, "i.state IN ('maybe', 'open')", &[]))?;
        let is = |p: &Party| match p {
            Party::Person { handle, entity: e } => {
                e.as_ref() == Some(entity)
                    || people.entity(handle).as_ref() == Some(entity)
                    || handle == entity.as_str()
            }
            _ => false,
        };
        Ok(live
            .into_iter()
            .filter_map(|i| {
                let way = if i.owner.is_you() && is(&i.to) {
                    Way::YouOwe
                } else if i.to.is_you() && is(&i.owner) {
                    Way::OwedToYou
                } else {
                    return None;
                };
                Some(Between {
                    item: i.id,
                    way,
                    unnamed: i.owner.is_unnamed(),
                    state: i.state,
                    what: i.what,
                    sentence: i.sentence,
                    due: i.due,
                })
            })
            .collect())
    }
}
