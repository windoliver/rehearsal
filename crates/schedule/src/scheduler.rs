//! The scheduler (design §08 "Scheduled job").
//!
//! ```text
//! waiting ──its time comes──▶ running ──▶ waiting, due again one period on
//! waiting ──missed while the server was down──▶ runs once at the next start
//! running ──fails 3 times──▶ paused, shown with its last error
//! running ──leaves work when the server stops──▶ waiting, still due
//! ```
//!
//! A job is due when its time has come. [`Scheduler::run_due`] runs each due job once, in
//! the order of its stage, and sets its next time one period after this run, so a job
//! missed many times while the server was down runs once. A failed job is tried again
//! after [`RETRY_AFTER`], or at its next time if that comes sooner; after [`PAUSE_AFTER`]
//! failures in a row it is paused and does not run again by itself.
//!
//! The server stops between two jobs ([`Scheduler::run_due_until`]). The jobs left are
//! still due, so the next start runs them as it runs any missed job.

use std::panic::{self, AssertUnwindSafe};

use kernel::api::StoreError;
use kernel::nouns::{Span, Time};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use store::{Db, rusqlite};

use crate::registry::{JobContext, Jobs};

/// Failures in a row before a scheduled job is paused.
pub const PAUSE_AFTER: u32 = 3;

/// How long after a failure a job is tried again, unless its period is shorter.
pub const RETRY_AFTER: Span = Span(10 * 60);

/// What one due job did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ran {
    Done {
        name: String,
    },
    /// It failed, and will be tried again.
    Failed {
        name: String,
        fails: u32,
        error: String,
    },
    /// It failed for the third time in a row, and is paused.
    Paused {
        name: String,
        error: String,
    },
}

/// A scheduled job as stored, for `status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub name: String,
    /// waiting, running or paused.
    pub state: String,
    pub every: Span,
    pub next_due: Time,
    pub last_run_at: Option<Time>,
    /// Failures in a row.
    pub fails: u32,
    pub last_error: Option<String>,
}

/// The registered jobs on their cadences.
pub struct Scheduler {
    jobs: Jobs,
}

const ERRORS_TABLE: &str = "CREATE TABLE IF NOT EXISTS schedule_errors (
    name TEXT PRIMARY KEY REFERENCES schedule (name),
    at INTEGER NOT NULL,
    error TEXT NOT NULL
) STRICT";

impl Scheduler {
    pub fn new(jobs: Jobs) -> Scheduler {
        Scheduler { jobs }
    }

    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// At start: a row for each registered job, a new one due at once; each period as
    /// registered now; and a job that was running when the server stopped is waiting
    /// again, still due, so it runs once with the other missed jobs.
    pub fn start(&self, db: &Db, now: Time) -> Result<(), StoreError> {
        db.write_sql(|tx| {
            tx.execute(ERRORS_TABLE, [])?;
            let mut upsert = tx.prepare(
                "INSERT INTO schedule (name, every, next_due, state) VALUES (?1, ?2, ?3, 'waiting')
                 ON CONFLICT (name) DO UPDATE SET every = excluded.every",
            )?;
            for job in self.jobs.iter() {
                upsert.execute(params![job.name, job.every.0, now.0])?;
            }
            tx.execute(
                "UPDATE schedule SET state = 'waiting' WHERE state = 'running'",
                [],
            )?;
            Ok(())
        })
    }

    /// The registered jobs due at `now`, in the order they run.
    pub fn due(&self, db: &Db, now: Time) -> Result<Vec<&'static str>, StoreError> {
        let mut due = Vec::new();
        for job in self.jobs.iter() {
            let row: Option<(String, i64)> = db.read_sql(|c| {
                c.query_row(
                    "SELECT state, next_due FROM schedule WHERE name = ?1",
                    [job.name],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
            })?;
            if let Some((state, next_due)) = row
                && state == "waiting"
                && next_due <= now.0
            {
                due.push(job.name);
            }
        }
        Ok(due)
    }

    /// Run each job due at `now` once, in order, and record what happened.
    pub fn run_due(&self, db: &Db, now: Time) -> Result<Vec<Ran>, StoreError> {
        self.run_due_until(db, now, &|| false)
    }

    /// [`Scheduler::run_due`], until `stop` says so. No job starts after that, and the one
    /// running ends by itself: it is not cut off, and may ask through
    /// [`JobContext::stopping`]. A job that left work because of it is not in the list
    /// returned. It and the jobs that did not start are still due.
    pub fn run_due_until(
        &self,
        db: &Db,
        now: Time,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<Ran>, StoreError> {
        let mut ran = Vec::new();
        for name in self.due(db, now)? {
            if stop() {
                break;
            }
            let job = self.jobs.get(name).expect("a registered job");
            db.write_sql(|tx| {
                tx.execute(
                    "UPDATE schedule SET state = 'running' WHERE name = ?1",
                    [name],
                )
            })?;
            let context = JobContext::until(db, now, stop);
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| (job.run)(&context)))
                .unwrap_or_else(|panicked| {
                    Err(format!("the job panicked: {}", reason(&*panicked)))
                });
            if outcome.is_ok() && context.heard_stop() {
                db.write_sql(|tx| {
                    tx.execute(
                        "UPDATE schedule SET state = 'waiting' WHERE name = ?1",
                        [name],
                    )
                })?;
                break;
            }
            ran.push(self.record(db, name, job.every, now, outcome)?);
        }
        Ok(ran)
    }

    fn record(
        &self,
        db: &Db,
        name: &str,
        every: Span,
        now: Time,
        outcome: Result<(), String>,
    ) -> Result<Ran, StoreError> {
        db.write_sql(|tx| match outcome {
            Ok(()) => {
                tx.execute(
                    "UPDATE schedule SET state = 'waiting', fails = 0, last_run_at = ?2,
                       next_due = ?3
                     WHERE name = ?1",
                    params![name, now.0, now.plus(every).0],
                )?;
                tx.execute("DELETE FROM schedule_errors WHERE name = ?1", [name])?;
                Ok(Ran::Done { name: name.into() })
            }
            Err(error) => {
                let fails: u32 = tx.query_row(
                    "SELECT fails + 1 FROM schedule WHERE name = ?1",
                    [name],
                    |r| r.get(0),
                )?;
                let paused = fails >= PAUSE_AFTER;
                let retry = now.plus(Span(every.0.min(RETRY_AFTER.0)));
                tx.execute(
                    "UPDATE schedule SET state = ?2, fails = ?3, last_run_at = ?4, next_due = ?5
                     WHERE name = ?1",
                    params![
                        name,
                        if paused { "paused" } else { "waiting" },
                        fails,
                        now.0,
                        retry.0
                    ],
                )?;
                tx.execute(
                    "INSERT INTO schedule_errors (name, at, error) VALUES (?1, ?2, ?3)
                     ON CONFLICT (name) DO UPDATE SET at = excluded.at, error = excluded.error",
                    params![name, now.0, error],
                )?;
                Ok(if paused {
                    Ran::Paused {
                        name: name.into(),
                        error,
                    }
                } else {
                    Ran::Failed {
                        name: name.into(),
                        fails,
                        error,
                    }
                })
            }
        })
    }

    /// The registered jobs as stored, in the order they run.
    pub fn list(&self, db: &Db) -> Result<Vec<ScheduledJob>, StoreError> {
        let all = scheduled(db)?;
        Ok(self
            .jobs
            .iter()
            .filter_map(|job| all.iter().find(|row| row.name == job.name).cloned())
            .collect())
    }
}

/// Let a paused job run again: waiting, due at once, its failures cleared. True if it was
/// paused.
pub fn unpause(db: &Db, name: &str, now: Time) -> Result<bool, StoreError> {
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE schedule SET state = 'waiting', fails = 0, next_due = min(next_due, ?2)
             WHERE name = ?1 AND state = 'paused'",
            params![name, now.0],
        )
    })
    .map(|changed| changed == 1)
}

/// Every scheduled job stored in this data folder, by name, whether or not a module
/// registers it now. For `status` when no server runs.
pub fn scheduled(db: &Db) -> Result<Vec<ScheduledJob>, StoreError> {
    db.read_sql(|c| {
        let errors: bool = c.query_row(
            "SELECT count(*) > 0 FROM sqlite_schema WHERE name = 'schedule_errors'",
            [],
            |r| r.get(0),
        )?;
        let sql = if errors {
            "SELECT s.name, s.state, s.every, s.next_due, s.last_run_at, s.fails, e.error
             FROM schedule s LEFT JOIN schedule_errors e ON e.name = s.name ORDER BY s.name"
        } else {
            "SELECT name, state, every, next_due, last_run_at, fails, NULL
             FROM schedule ORDER BY name"
        };
        let mut q = c.prepare(sql)?;
        let rows = q.query_map([], |r| {
            Ok(ScheduledJob {
                name: r.get(0)?,
                state: r.get(1)?,
                every: Span(r.get(2)?),
                next_due: Time(r.get(3)?),
                last_run_at: r.get::<_, Option<i64>>(4)?.map(Time),
                fails: r.get(5)?,
                last_error: r.get(6)?,
            })
        })?;
        rows.collect()
    })
}

fn reason(panicked: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = panicked.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = panicked.downcast_ref::<String>() {
        s.clone()
    } else {
        "no message".to_owned()
    }
}
