//! The sync job (sentences 8 and 14; design §08 "Source sync", §11 `sync`).
//!
//! - Each source syncs as a job on the server's job table (`jobs`, `job_seeds`): subject
//!   `sync:<source>`, one seed. A source with a running job is busy: one sync per source
//!   at a time. A job the server put back in the queue at its start (it stopped mid-sync)
//!   is taken over by the next sync of that source.
//! - [`sync`]: read every source handed in from its cursor, stage everything, sort by
//!   source time, store in order, then settle.
//! - [`module`]: the scheduled job `sync`, every 30 minutes while the server runs. The
//!   same work runs on `rehearsal sync` and on "Sync now" (`POST /sync`).
//!
//! What a sync reads and which forecast hooks it calls come from a [`Wire`]. In this
//! package nothing is wired ([`Unwired`]): files are read on `add`, and agents hand pages
//! in. Live connectors (6.1) and the scoring hooks (2.4) are wired later.

use std::fmt;

use kernel::api::Source;
use kernel::nouns::{SourceId, Time};
use privacy::{Book, Route};
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use crate::commit::Counts;
use crate::stage::Part;
use crate::{Hooks, Ingest, NoHooks, Result};

/// A source's sync job, held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    job: String,
    source: SourceId,
}

impl Lease {
    pub fn job(&self) -> &str {
        &self.job
    }

    pub fn source(&self) -> &SourceId {
        &self.source
    }
}

/// Whether a source's sync could start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claim {
    Taken(Lease),
    /// Another sync of the source is running.
    Busy,
}

fn subject(source: &SourceId) -> String {
    format!("sync:{source}")
}

/// Start a sync of `source` as a job, unless one is running. In one transaction: a
/// running job makes the source busy; a queued one is taken over; otherwise a new job.
pub fn claim(db: &Db, source: &SourceId, now: Time) -> Result<Claim> {
    let subject = subject(source);
    let claim = db.write_sql(|tx| {
        let found: Option<(String, String)> = tx
            .query_row(
                "SELECT id, state FROM jobs WHERE subject = ?1 AND kind = 'run_set'
                   AND state IN ('queued', 'running')
                 ORDER BY created_at DESC LIMIT 1",
                [&subject],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let job = match found {
            Some((_, state)) if state == "running" => return Ok(None),
            Some((id, _)) => {
                tx.execute(
                    "UPDATE job_seeds SET state = 'running', tries = tries + 1 WHERE job = ?1",
                    [&id],
                )?;
                tx.execute("UPDATE jobs SET state = 'running' WHERE id = ?1", [&id])?;
                id
            }
            None => {
                let n: i64 = tx.query_row(
                    "SELECT count(*) FROM jobs WHERE subject = ?1",
                    [&subject],
                    |r| r.get(0),
                )?;
                let id = format!("{subject}:{}:{}", now.0, n + 1);
                tx.execute(
                    "INSERT INTO jobs (id, kind, state, subject, created_at)
                     VALUES (?1, 'run_set', 'running', ?2, ?3)",
                    params![id, subject, now.0],
                )?;
                tx.execute(
                    "INSERT INTO job_seeds (job, seed, state, tries) VALUES (?1, 0, 'running', 1)",
                    [&id],
                )?;
                id
            }
        };
        Ok(Some(job))
    })?;
    Ok(match claim {
        None => Claim::Busy,
        Some(job) => Claim::Taken(Lease {
            job,
            source: source.clone(),
        }),
    })
}

/// End a sync job. As with every job on the table, the job is done once its seed has an
/// end, and the seed says whether the sync failed. Why it failed is the caller's to
/// report: it can quote what a reader read, so it is not kept.
pub fn finish(
    db: &Db,
    lease: Lease,
    outcome: std::result::Result<(), String>,
    now: Time,
) -> Result<()> {
    let seed = if outcome.is_ok() { "done" } else { "failed" };
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE job_seeds SET state = ?2 WHERE job = ?1",
            params![lease.job, seed],
        )?;
        tx.execute(
            "UPDATE jobs SET state = 'done', last_run_at = ?2 WHERE id = ?1",
            params![lease.job, now.0],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// Whether a read of any source is storing its records now.
pub fn reading(db: &Db) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT EXISTS (SELECT 1 FROM jobs WHERE subject LIKE 'sync:%'
               AND kind = 'run_set' AND state = 'running')",
            [],
            |r| r.get(0),
        )
    })?)
}

/// What one source's sync did.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct SourceReport {
    pub source: SourceId,
    pub counts: Counts,
}

/// What a sync did: per source read, and the sources not read and why.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Report {
    pub sources: Vec<SourceReport>,
    /// Another sync of these was running.
    pub busy: Vec<SourceId>,
    /// Not added, or off (a work source not enabled).
    pub off: Vec<SourceId>,
    /// Their reader failed; nothing of theirs was stored in this sync.
    pub failed: Vec<(SourceId, String)>,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.sources.is_empty()
            && self.busy.is_empty()
            && self.off.is_empty()
            && self.failed.is_empty()
        {
            return f.write_str("no source to read; settled");
        }
        for s in &self.sources {
            let c = &s.counts;
            writeln!(
                f,
                "{}: {} added, {} linked, {} versions, {} tombstones, {} unchanged, {} out of scope, {} blocked",
                s.source,
                c.added,
                c.linked,
                c.versions,
                c.tombstones,
                c.unchanged,
                c.out_of_scope,
                c.blocked
            )?;
        }
        for s in &self.busy {
            writeln!(f, "{s}: a sync is already running")?;
        }
        for s in &self.off {
            writeln!(f, "{s}: off, not read")?;
        }
        for (s, why) in &self.failed {
            writeln!(f, "{s}: failed: {why}")?;
        }
        Ok(())
    }
}

/// Sync these sources once: each as a job, every record staged, sorted by source time
/// and stored in order, then settled. A source that is busy, off or failing is reported
/// and the others go on. It settles at least once, even with nothing to read.
pub fn sync(
    db: &Db,
    readers: Vec<(SourceId, Box<dyn Source + '_>)>,
    hooks: &dyn Hooks,
    now: Time,
) -> Result<Report> {
    let ingest = Ingest::open(db)?;
    let book = Book::open(db)?;
    let mut report = Report::default();
    let mut leases = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    for (source, reader) in &readers {
        let on = book
            .get(source)?
            .is_some_and(|scope| scope.may_read(Route::Direct).is_ok());
        if !on {
            report.off.push(source.clone());
            continue;
        }
        let lease = match claim(db, source, now)? {
            Claim::Taken(lease) => lease,
            Claim::Busy => {
                report.busy.push(source.clone());
                continue;
            }
        };
        match ingest.read(source, reader.as_ref(), now) {
            Ok(mut part) => {
                ingest.derive(&mut part, hooks, now);
                parts.push(part);
                leases.push(lease);
            }
            Err(e) => {
                report.failed.push((source.clone(), e.to_string()));
                finish(db, lease, Err(e.to_string()), now)?;
            }
        }
    }
    let result = if parts.is_empty() {
        hooks
            .settle(db, now)
            .map(|()| crate::Committed::default())
            .map_err(crate::IngestError::Hook)
    } else {
        ingest
            .batch(parts)
            .and_then(|batch| ingest.commit(&batch, hooks, now))
    };
    let outcome = result.as_ref().map(|_| ()).map_err(ToString::to_string);
    for lease in leases {
        finish(db, lease, outcome.clone(), now)?;
    }
    let committed = result?;
    report.sources = committed
        .counts
        .into_iter()
        .map(|(source, counts)| SourceReport { source, counts })
        .collect();
    Ok(report)
}

/// What a sync reads and the forecast hooks it calls. Package 2.4 wires scoring in;
/// 6.1 adds live connectors.
pub trait Wire {
    /// A reader for each source the app reads by itself.
    fn readers(db: &Db) -> Vec<(SourceId, Box<dyn Source>)>;
    fn hooks(db: &Db) -> Box<dyn Hooks + '_>;
}

/// Nothing wired: no reader, no forecast hooks.
pub struct Unwired;

impl Wire for Unwired {
    fn readers(_: &Db) -> Vec<(SourceId, Box<dyn Source>)> {
        Vec::new()
    }

    fn hooks(_: &Db) -> Box<dyn Hooks + '_> {
        Box::new(NoHooks)
    }
}

/// One sync, as the scheduler, `rehearsal sync` and "Sync now" run it.
pub fn run<W: Wire>(db: &Db, now: Time) -> Result<Report> {
    let hooks = W::hooks(db);
    sync(db, W::readers(db), hooks.as_ref(), now)
}

fn scheduled<W: Wire>(cx: &JobContext<'_>) -> std::result::Result<(), String> {
    let report = run::<W>(cx.db, cx.now).map_err(|e| e.to_string())?;
    match report.failed.first() {
        // A source's own error can quote what it read; say which source, not why.
        Some((source, _)) => Err(format!(
            "{} of {} sources failed to sync, first {source}",
            report.failed.len(),
            report.failed.len() + report.sources.len()
        )),
        None => Ok(()),
    }
}

/// The scheduled job: `sync`, every 30 minutes, in the sync stage.
pub fn module<W: Wire>() -> JobModule {
    JobModule {
        name: "ingest",
        jobs: vec![JobSpec {
            name: "sync",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Sync,
            run: scheduled::<W>,
        }],
    }
}
