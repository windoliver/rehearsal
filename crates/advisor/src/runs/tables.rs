//! The run sets' own tables, beside the store's (`advisor_*`), and the two moves on the
//! job table that package 1.4 has no verb for: adding seeds to a run set that needs more
//! runs, and pausing one that needs budget. Both keep the table's rules: a seed added is
//! queued with no tries, and a run cut short by a budget refusal goes back in the queue
//! with its try not counted, as a crash's does.
//!
//! What a run said is not kept here as text: the reply stays in the gateway's cache, and
//! a run keeps its cache keys. Its events are the simulated events of the run, which
//! never go in the observed log.

use std::collections::BTreeMap;

use kernel::nouns::{Event, Time};
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use forms::voice::Said;

use super::Error;
use super::plan::{Plan, Variant};
use super::shown::{Answer, Shown};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS advisor_run_sets (
    job TEXT PRIMARY KEY CHECK (job <> ''),
    plan TEXT NOT NULL CHECK (json_valid(plan)),
    needs_budget TEXT,
    result TEXT CHECK (result IS NULL OR json_valid(result)),
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS advisor_seeds (
    job TEXT NOT NULL REFERENCES advisor_run_sets (job),
    seed INTEGER NOT NULL,
    variant TEXT NOT NULL CHECK (variant IN ('base', 'weakest_low', 'weakest_high')),
    choice INTEGER NOT NULL CHECK (choice >= 0),
    run INTEGER NOT NULL CHECK (run >= 0),
    failed_because TEXT,
    PRIMARY KEY (job, seed)
) STRICT;

CREATE TABLE IF NOT EXISTS advisor_runs (
    job TEXT NOT NULL,
    seed INTEGER NOT NULL,
    events TEXT NOT NULL CHECK (json_valid(events)),
    answers TEXT NOT NULL CHECK (json_valid(answers)),
    said TEXT NOT NULL CHECK (json_valid(said)),
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (job, seed),
    FOREIGN KEY (job, seed) REFERENCES advisor_seeds (job, seed)
) STRICT;
";

/// Make the tables if they are not there. Reads first, so showing a run set writes
/// nothing.
pub(crate) fn make(db: &Db) -> Result<(), Error> {
    let there: i64 = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table'
               AND name IN ('advisor_run_sets', 'advisor_seeds', 'advisor_runs')",
            [],
            |r| r.get(0),
        )
    })?;
    if there == 3 {
        return Ok(());
    }
    Ok(db.write_sql(|tx| tx.execute_batch(SCHEMA))?)
}

/// Where one seed of a run set plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SeedOf {
    pub seed: u32,
    pub variant: Variant,
    pub choice: usize,
    pub run: u64,
}

/// What one finished run is kept as.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kept {
    pub events: Vec<Event>,
    pub answers: BTreeMap<String, Answer>,
    pub said: Vec<Said>,
}

/// The estimate on the subject's card as it stood at `at`. Only the reviewed numeric
/// range belongs in the run plan. The intake tables are optional, and the rest of a card
/// can contain private text.
pub(super) fn estimate(
    db: &Db,
    subject: &str,
    at: Time,
) -> Result<Option<kernel::schema::AssumedRange>, Error> {
    let range: Option<String> = db.read_sql(|c| {
        if !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='intake_versions')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
        c.query_row(
            "SELECT json_extract(body,'$.range') FROM intake_versions
            WHERE object='entity:'||?1 AND recorded_at<=?2 ORDER BY seq DESC LIMIT 1",
            params![subject, at.0],
            |r| r.get(0),
        )
        .optional()
        .map(Option::flatten)
    })?;
    Ok(range.map(|r| serde_json::from_str(&r)).transpose()?)
}

pub(crate) fn create(db: &Db, job: &str, plan: &Plan, now: Time) -> Result<(), Error> {
    let plan = serde_json::to_string(plan)?;
    Ok(db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO advisor_run_sets (job, plan, created_at) VALUES (?1, ?2, ?3)",
            params![job, plan, now.0],
        )
        .map(|_| ())
    })?)
}

pub(crate) fn plan(db: &Db, job: &str) -> Result<Plan, Error> {
    let text: Option<String> = db.read_sql(|c| {
        c.query_row(
            "SELECT plan FROM advisor_run_sets WHERE job = ?1",
            [job],
            |r| r.get(0),
        )
        .optional()
    })?;
    let text = text.ok_or_else(|| Error::Invalid(format!("no run set {job}")))?;
    Ok(serde_json::from_str(&text)?)
}

/// Record where seeds play: the job table's seeds `from..` in order.
pub(crate) fn map_seeds(db: &Db, job: &str, seeds: &[SeedOf]) -> Result<(), Error> {
    Ok(db.write_sql(|tx| {
        let mut q = tx.prepare(
            "INSERT INTO advisor_seeds (job, seed, variant, choice, run) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for s in seeds {
            q.execute(params![job, s.seed, s.variant.name(), s.choice as i64, s.run as i64])?;
        }
        Ok(())
    })?)
}

/// Add seeds to a run set that needs more runs: queued, with no tries, in the job table
/// and in the map at once.
pub(crate) fn grow(db: &Db, job: &str, seeds: &[SeedOf]) -> Result<(), Error> {
    Ok(db.write_sql(|tx| {
        let mut add =
            tx.prepare("INSERT INTO job_seeds (job, seed, state, tries) VALUES (?1, ?2, 'queued', 0)")?;
        let mut map = tx.prepare(
            "INSERT INTO advisor_seeds (job, seed, variant, choice, run) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for s in seeds {
            add.execute(params![job, s.seed])?;
            map.execute(params![job, s.seed, s.variant.name(), s.choice as i64, s.run as i64])?;
        }
        Ok(())
    })?)
}

pub(crate) fn seeds(db: &Db, job: &str) -> Result<Vec<SeedOf>, Error> {
    let rows: Vec<(u32, String, i64, i64)> = db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT seed, variant, choice, run FROM advisor_seeds WHERE job = ?1 ORDER BY seed",
        )?;
        let rows = q.query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    })?;
    rows.into_iter()
        .map(|(seed, variant, choice, run)| {
            Ok(SeedOf {
                seed,
                variant: Variant::parse(&variant)
                    .ok_or_else(|| Error::Store(format!("seed {seed} has variant {variant}")))?,
                choice: choice as usize,
                run: run as u64,
            })
        })
        .collect()
}

pub(crate) fn seed_of(db: &Db, job: &str, seed: u32) -> Result<SeedOf, Error> {
    seeds(db, job)?
        .into_iter()
        .find(|s| s.seed == seed)
        .ok_or_else(|| Error::Store(format!("seed {seed} of {job} plays nowhere")))
}

/// Keep a finished run. A run played again after a restart replaces what it left.
pub(crate) fn keep(db: &Db, job: &str, seed: u32, kept: &Kept, now: Time) -> Result<(), Error> {
    let events = serde_json::to_string(&kept.events)?;
    let answers = serde_json::to_string(&kept.answers)?;
    let said = serde_json::to_string(&kept.said)?;
    Ok(db.write_sql(|tx| {
        tx.execute(
            "INSERT OR REPLACE INTO advisor_runs (job, seed, events, answers, said, recorded_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![job, seed, events, answers, said, now.0],
        )
        .map(|_| ())
    })?)
}

pub(crate) fn kept(db: &Db, job: &str) -> Result<BTreeMap<u32, Kept>, Error> {
    let rows: Vec<(u32, String, String, String)> = db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT seed, events, answers, said FROM advisor_runs WHERE job = ?1 ORDER BY seed",
        )?;
        let rows = q.query_map([job], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    })?;
    rows.into_iter()
        .map(|(seed, events, answers, said)| {
            Ok((
                seed,
                Kept {
                    events: serde_json::from_str(&events)?,
                    answers: serde_json::from_str(&answers)?,
                    said: serde_json::from_str(&said)?,
                },
            ))
        })
        .collect()
}

/// Why a seed's last try failed.
pub(crate) fn note_failure(db: &Db, job: &str, seed: u32, why: &str) -> Result<(), Error> {
    Ok(db.write_sql(|tx| {
        tx.execute(
            "UPDATE advisor_seeds SET failed_because = ?3 WHERE job = ?1 AND seed = ?2",
            params![job, seed, why],
        )
        .map(|_| ())
    })?)
}

pub(crate) fn failures(db: &Db, job: &str) -> Result<BTreeMap<u32, String>, Error> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT seed, failed_because FROM advisor_seeds
             WHERE job = ?1 AND failed_because IS NOT NULL",
        )?;
        let rows = q.query_map([job], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })?)
}

/// A call was refused for budget: the run goes back in the queue with its try not
/// counted, and the job pauses until the budget is raised.
pub(crate) fn pause(db: &Db, job: &str, seed: u32, why: &str) -> Result<(), Error> {
    Ok(db.write_sql(|tx| {
        tx.execute(
            "UPDATE job_seeds SET state = 'queued', tries = tries - 1
             WHERE job = ?1 AND seed = ?2 AND state = 'running'",
            params![job, seed],
        )?;
        tx.execute("UPDATE jobs SET state = 'paused' WHERE id = ?1", [job])?;
        tx.execute(
            "UPDATE advisor_run_sets SET needs_budget = ?2 WHERE job = ?1",
            params![job, why],
        )?;
        Ok(())
    })?)
}

/// Let a paused job run again. True if it was paused.
pub(crate) fn unpause(db: &Db, job: &str) -> Result<bool, Error> {
    Ok(db.write_sql(|tx| {
        let n = tx.execute(
            "UPDATE jobs SET state = 'queued' WHERE id = ?1 AND state = 'paused'",
            [job],
        )?;
        tx.execute(
            "UPDATE advisor_run_sets SET needs_budget = NULL WHERE job = ?1",
            [job],
        )?;
        Ok(n > 0)
    })?)
}

pub(crate) fn needs_budget(db: &Db, job: &str) -> Result<Option<String>, Error> {
    Ok(db
        .read_sql(|c| {
            c.query_row(
                "SELECT needs_budget FROM advisor_run_sets WHERE job = ?1",
                [job],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
        })?
        .flatten())
}

/// The result of a finished job, kept once it is built.
pub(crate) fn store_result(db: &Db, job: &str, shown: &Shown) -> Result<(), Error> {
    let text = serde_json::to_string(shown)?;
    Ok(db.write_sql(|tx| {
        tx.execute(
            "UPDATE advisor_run_sets SET result = ?2 WHERE job = ?1",
            params![job, text],
        )
        .map(|_| ())
    })?)
}

pub(crate) fn result(db: &Db, job: &str) -> Result<Option<Shown>, Error> {
    let text: Option<String> = db
        .read_sql(|c| {
            c.query_row(
                "SELECT result FROM advisor_run_sets WHERE job = ?1",
                [job],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
        })?
        .flatten();
    text.map(|t| serde_json::from_str(&t).map_err(Error::from))
        .transpose()
}

/// Run sets not done, oldest first: queued, running or paused.
pub(crate) fn open(db: &Db) -> Result<Vec<(String, String)>, Error> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT a.job, j.state FROM advisor_run_sets a JOIN jobs j ON j.id = a.job
             WHERE j.state <> 'done' ORDER BY a.created_at, a.job",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })?)
}
