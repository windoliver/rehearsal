//! What a decision is missing (issue #299): what its comparison rests on that is not yet
//! observed. Each entry names the estimate or assumption, the entity it is about, what
//! would settle it, the dates a record must fall in to count, and which choice would lead
//! if it moved.
//!
//! - Built only from what the app already has, with no model call: the weakest input the
//!   sensitivity check varied, the questions no run can answer, and the sources in scope
//!   not read up to the comparison. An assumed part of a card that the check did not vary
//!   is not listed: nothing says whether it could change the lead (owner decision).
//! - Entries that would change the lead come first. One that cannot change it says so
//!   and is never something to fetch.
//! - The list is built from a run set once it is done, so running the comparison again
//!   builds it again. An entry for the same input keeps its id and its state. A declined
//!   entry stays declined until you reopen it. One the new run set no longer finds
//!   missing, because the input is now observed or the source is read up, is answered.
//! - The table holds ids, times, states, the names of estimates as their card or pack
//!   gave them, and source names. No text of a source's record is copied here.

use std::collections::BTreeMap;

use kernel::engine::World;
use kernel::ledger::digest;
use kernel::nouns::{BehaviourId, ChoiceTemplateId, EntityId, QuestionTemplateId, Time, Value};
use kernel::schema::Grounding;
use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

use super::{Error, Result};
use crate::runs::{Plan, Shown};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS advisor_missing (
    situation TEXT NOT NULL,
    id TEXT NOT NULL,
    job TEXT NOT NULL,
    rank INTEGER NOT NULL,
    entry TEXT NOT NULL CHECK (json_valid(entry)),
    state TEXT NOT NULL CHECK (state IN ('open', 'declined', 'answered')),
    changed_at INTEGER NOT NULL,
    PRIMARY KEY (situation, id)
) STRICT;
CREATE TABLE IF NOT EXISTS advisor_missing_built (
    situation TEXT PRIMARY KEY,
    job TEXT NOT NULL,
    built_at INTEGER NOT NULL
) STRICT;
";

/// What an entry is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The weakest input: an estimate you stated, or a pack assumed.
    Input,
    /// A question a choice opens that no run can answer.
    Question,
    /// A source in scope not read up to the comparison.
    Source,
}

/// What the comparison says an entry does to the lead. Ordered as the list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// The sensitivity check moved the lead when it varied this input.
    Changes,
    /// Nothing here tried it.
    Untested,
    /// It cannot change the lead: varied across its range without moving it, or not read
    /// by the ranking at all.
    Holds,
}

/// What would settle an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Settle {
    /// A comparable request to the person and their reply.
    Conversation,
    /// A dated measurement of the value, in its unit.
    Measurement,
    /// A source for or against.
    Evidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open,
    /// You said not to look for it. It stays so until you reopen it.
    Declined,
    /// A later comparison no longer finds it missing.
    Answered,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Open => "open",
            State::Declined => "declined",
            State::Answered => "answered",
        }
    }

    pub fn parse(text: &str) -> Option<State> {
        [State::Open, State::Declined, State::Answered]
            .into_iter()
            .find(|s| s.name() == text)
    }
}

/// The lead with the input at one end of its range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct End {
    pub value: f64,
    pub leader: Option<ChoiceTemplateId>,
    pub flips: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The same for the same input in every run set of the decision.
    pub id: String,
    pub kind: Kind,
    /// The entity it is about.
    pub entity: EntityId,
    /// An input's name, as its card or pack gave it when the runs were planned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behaviour: Option<BehaviourId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    /// The value the comparison used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The lead at each end of the input's range that was tried.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<End>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionTemplateId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// How far the source had been read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Time>,
    pub effect: Effect,
    pub settle: Settle,
    /// A record counts when it falls from here...
    pub from: Time,
    /// ...to here: the comparison's as-of time.
    pub to: Time,
    pub state: State,
}

impl Entry {
    /// Something to look for: open, and not one that cannot change the lead.
    pub fn to_fetch(&self) -> bool {
        self.state == State::Open && self.effect != Effect::Holds
    }
}

/// A source in scope and how far it has been read: its watermark.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceRead {
    pub source: String,
    pub read: Time,
    /// Not read up to the comparison's as-of time.
    pub lags: bool,
}

/// The id of an input, the same in every run set of one decision.
fn id_of(parts: &[&str]) -> String {
    format!("miss-{}", &digest(&parts)[..12])
}

/// What would settle an input about `entity`: a conversation with a person, a dated
/// measurement of a value with a unit, or else a source for or against.
fn settle(world: &World, entity: &EntityId, unit: Option<&str>) -> Settle {
    if crate::rehearse::is_person(world, entity) {
        Settle::Conversation
    } else if unit.is_some() {
        Settle::Measurement
    } else {
        Settle::Evidence
    }
}

/// The entries of one done run set, in the list's order, all open.
pub fn build(world: &World, plan: &Plan, shown: &Shown, sources: &[SourceRead]) -> Vec<Entry> {
    let to = plan.frame.as_of;
    // The window a record counts in (§08 "Window").
    let from = Time(to.0 - learn::Rules::default().window_span.0);
    let subject = &plan.ask.subject;
    let blank = |id: String, kind: Kind, effect: Effect, settle: Settle| Entry {
        id,
        kind,
        entity: subject.clone(),
        name: None,
        behaviour: None,
        param: None,
        best: None,
        unit: None,
        ends: Vec::new(),
        question: None,
        source: None,
        since: None,
        effect,
        settle,
        from,
        to,
        state: State::Open,
    };
    let mut out = Vec::new();
    let s = &shown.sensitivity;
    if let Some(w) = &s.weakest {
        let ends: Vec<End> = [&s.low, &s.high]
            .into_iter()
            .flatten()
            .map(|f| End {
                value: f.value,
                leader: f.leader.clone(),
                flips: f.flips,
            })
            .collect();
        let effect = if ends.iter().any(|e| e.flips) {
            Effect::Changes
        } else if ends.is_empty() {
            Effect::Untested
        } else {
            Effect::Holds
        };
        let unit = world
            .schema
            .behaviours
            .get(&w.behaviour)
            .and_then(|d| d.params.get("unit"))
            .and_then(Value::as_text)
            .map(str::to_owned);
        let id = id_of(&["input", subject.as_str(), w.behaviour.as_str(), &w.param]);
        let mut e = blank(
            id,
            Kind::Input,
            effect,
            settle(world, subject, unit.as_deref()),
        );
        e.name = Some(w.name().to_owned());
        e.behaviour = Some(w.behaviour.clone());
        e.param = Some(w.param.clone());
        e.best = Some(w.best);
        e.unit = unit;
        e.ends = ends;
        out.push(e);
    }
    for r in sources.iter().filter(|r| r.lags) {
        let id = id_of(&["source", &r.source]);
        let mut e = blank(id, Kind::Source, Effect::Untested, Settle::Evidence);
        e.source = Some(r.source.clone());
        e.since = Some(r.read);
        e.from = r.read.max(from);
        out.push(e);
    }
    // The ranking reads only what a run answers, so none of these can move the lead.
    for q in &plan.unread {
        let id = id_of(&["question", subject.as_str(), q.as_str()]);
        let mut e = blank(id, Kind::Question, Effect::Holds, Settle::Evidence);
        e.question = Some(q.clone());
        out.push(e);
    }
    out.sort_by_key(|e| e.effect);
    out
}

/// Whether an entry that the new run set no longer lists is answered: its input is now
/// observed, or its source is now read up. Otherwise it is only no longer listed, and
/// keeps its state for when it comes back.
fn answered(world: &World, plan: &Plan, sources: &[SourceRead], e: &Entry) -> bool {
    match e.kind {
        Kind::Input => {
            let Some(was) = e
                .behaviour
                .as_ref()
                .and_then(|b| world.schema.behaviours.get(b))
            else {
                return false;
            };
            let keys = std::iter::once(&plan.frame.setup)
                .chain(&plan.also)
                .flat_map(|k| &k.behaviours);
            keys.filter(|k| k.class != Grounding::Assumed)
                .filter_map(|k| world.schema.behaviours.get(&k.behaviour))
                .any(|d| d.kind == was.kind && d.governs == was.governs)
        }
        Kind::Source => sources
            .iter()
            .any(|r| Some(&r.source) == e.source.as_ref() && !r.lags),
        Kind::Question => false,
    }
}

fn made(db: &Db) -> Result<()> {
    let there = db.read_sql(|c| {
        Ok(c.table_exists(None, "advisor_missing")?
            && c.table_exists(None, "advisor_missing_built")?)
    })?;
    if !there {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<(Entry, String)> {
    let text: String = r.get(0)?;
    let state: String = r.get(1)?;
    let job: String = r.get(2)?;
    let mut e: Entry = serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;
    e.state = State::parse(&state).unwrap_or(State::Open);
    Ok((e, job))
}

/// Every entry ever listed for a situation, by id, with the run set it was last listed in.
fn stored(
    c: &rusqlite::Connection,
    situation: &str,
) -> rusqlite::Result<BTreeMap<String, (Entry, String)>> {
    c.prepare("SELECT entry, state, job FROM advisor_missing WHERE situation = ?1")?
        .query_map([situation], row)?
        .map(|r| r.map(|(e, job)| (e.id.clone(), (e, job))))
        .collect()
}

fn built(c: &rusqlite::Connection, situation: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT job FROM advisor_missing_built WHERE situation = ?1",
        [situation],
        |r| r.get(0),
    )
    .optional()
}

fn current(c: &rusqlite::Connection, situation: &str, job: &str) -> rusqlite::Result<Vec<Entry>> {
    c.prepare(
        "SELECT entry, state, job FROM advisor_missing WHERE situation = ?1 AND job = ?2
         ORDER BY rank",
    )?
    .query_map(params![situation, job], row)?
    .map(|r| r.map(|(e, _)| e))
    .collect()
}

/// The list of `situation`'s run set `job`, built from it the first time it is read done,
/// and kept. None while the run set is not done, or when it is not the one listed and
/// cannot be built.
#[allow(clippy::too_many_arguments)]
pub fn list(
    db: &Db,
    world: &World,
    situation: &str,
    job: &str,
    plan: &Plan,
    shown: &Shown,
    sources: &[SourceRead],
    now: Time,
) -> Result<Option<Vec<Entry>>> {
    made(db)?;
    let done = shown.state == "done" && !shown.partial;
    if db.read_sql(|c| built(c, situation))?.as_deref() == Some(job) {
        return Ok(Some(db.read_sql(|c| current(c, situation, job))?));
    }
    if !done {
        return Ok(None);
    }
    let fresh = build(world, plan, shown, sources);
    let gone = |e: &Entry| answered(world, plan, sources, e);
    Ok(Some(keep(db, situation, job, fresh, gone, now)?))
}

/// Keep `fresh` as the list of `situation`'s run set `job`. An entry keeps the state it
/// had under its id, except that one missing again is open again. One the last list held
/// that this one does not is answered when `gone` says so, and kept out of sight
/// otherwise.
fn keep(
    db: &Db,
    situation: &str,
    job: &str,
    fresh: Vec<Entry>,
    gone: impl Fn(&Entry) -> bool,
    now: Time,
) -> Result<Vec<Entry>> {
    Ok(db.write_sql(|tx| {
        // Another read built it first.
        if built(tx, situation)?.as_deref() == Some(job) {
            return current(tx, situation, job);
        }
        let before = built(tx, situation)?;
        let mut kept = stored(tx, situation)?;
        let mut out = Vec::new();
        for mut e in fresh {
            let changed = match kept.remove(&e.id) {
                Some((old, _)) if old.state == State::Declined => {
                    e.state = State::Declined;
                    false
                }
                Some((old, _)) => old.state != State::Open,
                None => true,
            };
            out.push((e, changed));
        }
        // What the last list held that this one does not.
        for (old, last) in kept.into_values() {
            let listed = before.as_deref() == Some(last.as_str());
            let now_answered = old.state == State::Answered
                || (old.state == State::Open && gone(&old));
            if listed && now_answered {
                let changed = old.state != State::Answered;
                out.push((Entry { state: State::Answered, ..old }, changed));
            }
        }
        for (rank, (e, changed)) in out.iter().enumerate() {
            let text = serde_json::to_string(e).expect("an entry serializes");
            tx.execute(
                "INSERT INTO advisor_missing (situation, id, job, rank, entry, state, changed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (situation, id) DO UPDATE SET job = excluded.job,
                     rank = excluded.rank, entry = excluded.entry, state = excluded.state,
                     changed_at = CASE WHEN ?8 THEN excluded.changed_at ELSE changed_at END",
                params![situation, e.id, job, rank as i64, text, e.state.name(), now.0, changed],
            )?;
        }
        tx.execute(
            "INSERT INTO advisor_missing_built (situation, job, built_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (situation) DO UPDATE SET job = excluded.job, built_at = excluded.built_at",
            params![situation, job, now.0],
        )?;
        Ok(out.into_iter().map(|(e, _)| e).collect())
    })?)
}

/// Your word on an entry of `situation`'s current list: decline it, or reopen one you
/// declined. An answered entry, or an id the list does not hold, is refused and nothing
/// is written.
pub fn mark(db: &Db, situation: &str, id: &str, state: State, now: Time) -> Result<Entry> {
    if state == State::Answered {
        return Err(Error::Refused(
            "an entry is answered by a later comparison, not by hand".into(),
        ));
    }
    made(db)?;
    db.write_sql(|tx| {
        let Some(job) = built(tx, situation)? else {
            return Ok(Err(Error::Invalid(format!("{situation} has no list yet"))));
        };
        let Some((mut e, last)) = stored(tx, situation)?.remove(id) else {
            return Ok(Err(Error::Invalid(format!(
                "{situation} lists no entry {id}"
            ))));
        };
        if last != job {
            return Ok(Err(Error::Invalid(format!(
                "{id} is not in {situation}'s latest list"
            ))));
        }
        if e.state == State::Answered {
            return Ok(Err(Error::Refused(format!("{id} is answered"))));
        }
        if e.state != state {
            tx.execute(
                "UPDATE advisor_missing SET state = ?3, changed_at = ?4
                 WHERE situation = ?1 AND id = ?2",
                params![situation, id, state.name(), now.0],
            )?;
            e.state = state;
        }
        Ok(Ok(e))
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn db() -> Db {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("advisor-missing-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let db = Db::create(&root).unwrap();
        made(&db).unwrap();
        db
    }

    fn entry(id: &str, effect: Effect) -> Entry {
        Entry {
            id: id.into(),
            kind: Kind::Input,
            entity: EntityId::new("maya"),
            name: Some(id.into()),
            behaviour: None,
            param: None,
            best: None,
            unit: None,
            ends: Vec::new(),
            question: None,
            source: None,
            since: None,
            effect,
            settle: Settle::Conversation,
            from: Time(0),
            to: Time(100),
            state: State::Open,
        }
    }

    fn states(list: &[Entry]) -> Vec<(&str, State)> {
        list.iter().map(|e| (e.id.as_str(), e.state)).collect()
    }

    const SIT: &str = "sit-1";

    #[test]
    fn a_declined_entry_stays_declined_and_one_no_longer_missing_is_answered() {
        let db = db();
        let a = || entry("a", Effect::Changes);
        let b = || entry("b", Effect::Untested);
        let c = || entry("c", Effect::Holds);
        let never = |_: &Entry| false;
        let first = keep(&db, SIT, "j1", vec![a(), b(), c()], never, Time(1)).unwrap();
        assert_eq!(
            states(&first),
            [("a", State::Open), ("b", State::Open), ("c", State::Open)]
        );
        mark(&db, SIT, "b", State::Declined, Time(2)).unwrap();

        // `a` is no longer missing; `c` is only no longer listed.
        let gone = |e: &Entry| e.id == "a";
        let second = keep(
            &db,
            SIT,
            "j2",
            vec![b(), entry("d", Effect::Untested)],
            gone,
            Time(3),
        );
        assert_eq!(
            states(&second.unwrap()),
            [
                ("b", State::Declined),
                ("d", State::Open),
                ("a", State::Answered)
            ]
        );

        // Missing again, an answered entry is open again; a hidden one kept its state.
        let third = keep(&db, SIT, "j3", vec![c(), a()], never, Time(4)).unwrap();
        assert_eq!(states(&third), [("c", State::Open), ("a", State::Open)]);
        // `b` is in no list now, so your word on it is refused.
        assert!(mark(&db, SIT, "b", State::Open, Time(5)).is_err());
        let fourth = keep(&db, SIT, "j4", vec![b()], never, Time(6)).unwrap();
        assert_eq!(states(&fourth), [("b", State::Declined)]);
        // Reopened, it is open in the next list.
        assert_eq!(
            mark(&db, SIT, "b", State::Open, Time(7)).unwrap().state,
            State::Open
        );
        let fifth = keep(&db, SIT, "j5", vec![b()], never, Time(8)).unwrap();
        assert_eq!(states(&fifth), [("b", State::Open)]);
    }

    #[test]
    fn your_word_is_refused_on_an_answered_entry_an_unknown_one_and_answered_by_hand() {
        let db = db();
        assert!(
            mark(&db, SIT, "a", State::Declined, Time(1)).is_err(),
            "no list yet"
        );
        keep(
            &db,
            SIT,
            "j1",
            vec![entry("a", Effect::Changes)],
            |_| false,
            Time(1),
        )
        .unwrap();
        keep(
            &db,
            SIT,
            "j2",
            vec![entry("b", Effect::Changes)],
            |_| true,
            Time(2),
        )
        .unwrap();
        assert!(
            mark(&db, SIT, "a", State::Declined, Time(3)).is_err(),
            "answered"
        );
        assert!(
            mark(&db, SIT, "z", State::Declined, Time(3)).is_err(),
            "unknown"
        );
        assert!(
            mark(&db, SIT, "b", State::Answered, Time(3)).is_err(),
            "by hand"
        );
        let list = db.read_sql(|c| current(c, SIT, "j2")).unwrap();
        assert_eq!(states(&list), [("b", State::Open), ("a", State::Answered)]);
    }

    #[test]
    fn to_fetch_is_an_open_entry_that_can_change_the_lead_or_was_not_tried() {
        let mut e = entry("a", Effect::Changes);
        assert!(e.to_fetch());
        e.effect = Effect::Untested;
        assert!(e.to_fetch());
        e.effect = Effect::Holds;
        assert!(!e.to_fetch());
        e.effect = Effect::Changes;
        e.state = State::Declined;
        assert!(!e.to_fetch());
    }
}
