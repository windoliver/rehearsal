//! The advisor's own tables. A situation, its decision and its plan records are library
//! records (design §04 "Twelve working records"); your actions on them are also events in
//! the observed log.
//!
//! The tables hold ids, times, states, the templates' own words, and the words you gave:
//! a situation you described and the question a plan asks. No text of a source's record
//! is copied here.

use kernel::nouns::Time;
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

use super::{Error, Situation, State};
use crate::triggers::{Mode, Stored};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS advisor_situations (
    id TEXT PRIMARY KEY,
    trigger TEXT NOT NULL,
    subject TEXT NOT NULL,
    raised_by TEXT,
    state TEXT NOT NULL,
    raised_at INTEGER NOT NULL,
    deadline INTEGER NOT NULL,
    closed_at INTEGER,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE INDEX IF NOT EXISTS advisor_situations_trigger ON advisor_situations (trigger, subject);
CREATE INDEX IF NOT EXISTS advisor_situations_state ON advisor_situations (state);

CREATE TABLE IF NOT EXISTS advisor_decisions (
    situation TEXT PRIMARY KEY REFERENCES advisor_situations (id),
    choice TEXT,
    by TEXT NOT NULL,
    record TEXT,
    shown TEXT NOT NULL CHECK (json_valid(shown)),
    forecasts TEXT NOT NULL CHECK (json_valid(forecasts)),
    passed_over TEXT NOT NULL CHECK (json_valid(passed_over)),
    at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS advisor_plans (
    id TEXT PRIMARY KEY,
    situation TEXT NOT NULL REFERENCES advisor_situations (id),
    choice TEXT NOT NULL,
    cue TEXT NOT NULL CHECK (json_valid(cue)),
    ask TEXT NOT NULL,
    expires INTEGER NOT NULL,
    made_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS advisor_triggers (
    trigger TEXT PRIMARY KEY,
    mode TEXT NOT NULL,
    since INTEGER NOT NULL,
    note TEXT,
    counts_from INTEGER NOT NULL
) STRICT;
";

pub(super) fn present(db: &Db) -> Result<bool, Error> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 4 FROM sqlite_schema WHERE type = 'table' AND name IN
             ('advisor_situations', 'advisor_decisions', 'advisor_plans', 'advisor_triggers')",
            [],
            |r| r.get(0),
        )
    })?)
}

pub(super) fn make(db: &Db) -> Result<(), Error> {
    if !present(db)? {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

fn body(text: String) -> rusqlite::Result<Situation> {
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(super) fn save(db: &Db, s: &Situation) -> Result<(), Error> {
    let text = serde_json::to_string(s).map_err(|e| Error::Store(e.to_string()))?;
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO advisor_situations
                 (id, trigger, subject, raised_by, state, raised_at, deadline, closed_at, body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (id) DO UPDATE SET state = ?5, closed_at = ?8, body = ?9",
            params![
                s.id,
                s.trigger,
                s.subject.as_str(),
                s.raised_by.as_ref().map(|e| e.as_str().to_owned()),
                s.state.name(),
                s.raised_at.0,
                s.deadline.0,
                s.closed_at.map(|t| t.0),
                text
            ],
        )
    })?;
    Ok(())
}

pub(super) fn one(db: &Db, id: &str) -> Result<Option<Situation>, Error> {
    let text: Option<String> = db.read_sql(|c| {
        c.query_row(
            "SELECT body FROM advisor_situations WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()
    })?;
    Ok(match text {
        Some(t) => Some(db.read_sql(|_| body(t))?),
        None => None,
    })
}

/// Situations, oldest first, those in `states` only when given.
pub(super) fn list(db: &Db, states: Option<&[State]>) -> Result<Vec<Situation>, Error> {
    let texts: Vec<(String, String)> = db.read_sql(|c| {
        let mut q =
            c.prepare("SELECT state, body FROM advisor_situations ORDER BY raised_at, id")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })?;
    let mut out = Vec::new();
    for (state, text) in texts {
        if let Some(wanted) = states
            && !wanted.iter().any(|s| s.name() == state)
        {
            continue;
        }
        out.push(db.read_sql(|_| body(text))?);
    }
    Ok(out)
}

/// The decision record.
pub(super) struct DecisionRow<'a> {
    pub situation: &'a str,
    pub choice: Option<&'a str>,
    pub by: &'a str,
    pub record: Option<&'a str>,
    pub shown: String,
    pub forecasts: String,
    pub passed_over: String,
    pub at: Time,
}

pub(super) fn decide(db: &Db, d: &DecisionRow<'_>) -> Result<(), Error> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT OR IGNORE INTO advisor_decisions
                 (situation, choice, by, record, shown, forecasts, passed_over, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                d.situation,
                d.choice,
                d.by,
                d.record,
                d.shown,
                d.forecasts,
                d.passed_over,
                d.at.0
            ],
        )
    })?;
    Ok(())
}

/// A decision taken back (#268): its record and the plans kept with it go, in one
/// transaction.
pub(super) fn undecide(db: &Db, situation: &str) -> Result<(), Error> {
    db.write_sql(|tx| {
        tx.execute(
            "DELETE FROM advisor_plans WHERE situation = ?1",
            [situation],
        )?;
        tx.execute(
            "DELETE FROM advisor_decisions WHERE situation = ?1",
            [situation],
        )
    })?;
    Ok(())
}

/// Every decision: situation, choice (none for something not listed), how it was taken,
/// the record that showed it, what was shown, the forecasts committed, the beliefs the
/// choices passed over cited, and when.
pub(super) type Decided = (
    String,
    Option<String>,
    String,
    Option<String>,
    String,
    String,
    String,
    Time,
);

pub(super) fn decisions(db: &Db) -> Result<Vec<Decided>, Error> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT situation, choice, by, record, shown, forecasts, passed_over, at
             FROM advisor_decisions ORDER BY at, situation",
        )?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                Time(r.get(7)?),
            ))
        })?;
        rows.collect()
    })?)
}

pub(super) fn trigger(db: &Db, trigger: &str) -> Result<Option<Stored>, Error> {
    let row: Option<(String, i64, Option<String>, i64)> = db.read_sql(|c| {
        c.query_row(
            "SELECT mode, since, note, counts_from FROM advisor_triggers WHERE trigger = ?1",
            [trigger],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
    })?;
    Ok(row.map(|(mode, since, note, counts_from)| Stored {
        mode: Mode::parse(&mode).unwrap_or(Mode::Active),
        since: Time(since),
        note,
        counts_from: Time(counts_from),
    }))
}

pub(super) fn triggers(db: &Db) -> Result<Vec<String>, Error> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare("SELECT trigger FROM advisor_triggers ORDER BY trigger")?;
        let rows = q.query_map([], |r| r.get(0))?;
        rows.collect()
    })?)
}

pub(super) fn set_trigger(db: &Db, trigger: &str, s: &Stored) -> Result<(), Error> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO advisor_triggers (trigger, mode, since, note, counts_from)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (trigger) DO UPDATE SET mode = ?2, since = ?3, note = ?4, counts_from = ?5",
            params![trigger, s.mode.name(), s.since.0, s.note, s.counts_from.0],
        )
    })?;
    Ok(())
}

/// A plan record.
pub(super) struct PlanRow<'a> {
    pub id: &'a str,
    pub situation: &'a str,
    pub choice: &'a str,
    pub cue: String,
    pub ask: &'a str,
    pub expires: Time,
    pub made_at: Time,
}

pub(super) fn plan(db: &Db, p: &PlanRow<'_>) -> Result<(), Error> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO advisor_plans (id, situation, choice, cue, ask, expires, made_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                p.id,
                p.situation,
                p.choice,
                p.cue,
                p.ask,
                p.expires.0,
                p.made_at.0
            ],
        )
    })?;
    Ok(())
}

pub(super) type PlanRead = (String, String, String, String, String, Time, Time);

pub(super) fn plans(db: &Db) -> Result<Vec<PlanRead>, Error> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT id, situation, choice, cue, ask, expires, made_at FROM advisor_plans
             ORDER BY made_at, id",
        )?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                Time(r.get(5)?),
                Time(r.get(6)?),
            ))
        })?;
        rows.collect()
    })?)
}
