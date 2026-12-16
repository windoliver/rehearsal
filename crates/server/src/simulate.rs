//! The routes of package 4.1, which `rehearsal simulate` calls, and the scheduled job
//! that picks up run sets left waiting:
//!
//! - `POST /simulate`: plan a run set and start it on a worker thread. Syncs first when
//!   the last sync is over 30 minutes old (Build 12). Returns the job's id at once for a
//!   long job: it waits up to `wait_ms` for the result, then answers with what the job
//!   shows so far (Build 9).
//! - `GET /simulate/{job}`: what a job shows now. Partial shares while it runs or while
//!   it is paused for budget. A job left queued by a restart is picked up.
//! - `POST /simulate/{job}/resume`: let a job paused for budget run again.
//! - The scheduled job `simulate`, every 30 minutes: run sets left queued by a restart,
//!   or paused for budget, are worked again; one still short of budget pauses again at
//!   its first call, which costs nothing.
//!
//! The server opens no model: its settings name no model endpoint yet. A run set whose
//! world has a voice behaviour fails those runs visibly ("needs a model"); a pack's
//! assumed, rule and fitted behaviours run as they are. The event stream carries a job's
//! id, state and counts, never what a run said.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc;
use std::time::Duration;

use advisor::runs::{Ask, Error, Lead, Runner, Runs, Shown, Step};
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use ingest::job::{self as sync_job, Wire};
use kernel::nouns::{ChoiceTemplateId, EntityId, Time};
use schedule::{JobContext, JobModule, JobSpec, JobTable, Stage, cadence};
use serde::Deserialize;
use store::Db;
use store::rusqlite::OptionalExtension;

use crate::{Route, RouteModule, Shared, wire};

/// The largest body the routes read.
const BODY_LIMIT: usize = 64 << 10;

/// A sync older than this runs again before a simulation (§08 "Sync before simulate").
pub const SYNC_AFTER: i64 = 30 * 60;

/// How long `POST /simulate` waits for the result when the body does not say.
const WAIT_MS: u64 = 2_000;

/// The routes, with what `W` wires into the sync that runs first.
pub fn routes<W: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "simulate",
        routes: vec![
            Route::post("/simulate", simulate::<W>),
            Route::get("/simulate/{job}", show),
            Route::post("/simulate/{job}/resume", resume),
        ],
    }
}

/// The scheduled job: run sets left waiting are worked again.
pub fn jobs() -> JobModule {
    JobModule {
        name: "simulate",
        jobs: vec![JobSpec {
            name: "simulate",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Upkeep,
            run: pick_up,
        }],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn error(e: Error) -> Response {
    match e {
        Error::Invalid(why) if why.starts_with("no run set") => refused(StatusCode::NOT_FOUND, why),
        Error::Invalid(why) => refused(StatusCode::BAD_REQUEST, why),
        Error::Store(why) => refused(StatusCode::INTERNAL_SERVER_ERROR, why),
    }
}

fn internal(why: impl Into<String>) -> Response {
    refused(StatusCode::INTERNAL_SERVER_ERROR, why)
}

async fn blocking(
    shared: Shared,
    work: impl FnOnce(&Shared) -> Result<Response, Response> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || work(&shared)).await {
        Ok(Ok(r) | Err(r)) => r,
        Err(e) => internal(e.to_string()),
    }
}

async fn body<T: serde::de::DeserializeOwned>(request: Request) -> Result<T, Response> {
    let bytes = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|e| refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()))?;
    if bytes.is_empty() {
        return serde_json::from_slice(b"{}")
            .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")));
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")))
}

/// What `POST /simulate` reads.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SimulateBody {
    subject: EntityId,
    choices: Vec<ChoiceTemplateId>,
    #[serde(default)]
    situation: String,
    #[serde(default)]
    lead: Option<Lead>,
    #[serde(default)]
    weights: BTreeMap<String, f64>,
    /// Unset: now.
    #[serde(default)]
    as_of: Option<Time>,
    #[serde(default)]
    horizon: Option<Time>,
    #[serde(default)]
    wider: bool,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    runs: Option<Runs>,
    /// How long to wait for the result before answering with the job's id.
    #[serde(default = "wait_ms")]
    wait_ms: u64,
}

fn wait_ms() -> u64 {
    WAIT_MS
}

/// When the last sync ended: the scheduled sync's last run, or the latest source sync
/// job. None if no sync has run.
pub fn last_sync(db: &Db) -> Result<Option<Time>, String> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT max(t) FROM (
                 SELECT last_run_at AS t FROM schedule WHERE name = 'sync'
                 UNION ALL
                 SELECT coalesce(last_run_at, created_at) FROM jobs WHERE subject LIKE 'sync:%'
             )",
            [],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()
    })
    .map(|t| t.flatten().map(Time))
    .map_err(|e| e.0)
}

/// Sync first when the last sync is over 30 minutes old. Returns what the sync did, if
/// it ran.
fn sync_if_stale<W: Wire>(shared: &Shared) -> Result<Option<serde_json::Value>, Response> {
    let now = shared.now();
    let last = last_sync(shared.db()).map_err(internal)?;
    if last.is_some_and(|t| now.0 - t.0 <= SYNC_AFTER) {
        return Ok(None);
    }
    let report = sync_job::run::<W>(shared.db(), now).map_err(|e| internal(e.to_string()))?;
    shared.events().publish(
        "sync",
        serde_json::json!({
            "sources": report.sources,
            "busy": report.busy,
            "off": report.off,
            "failed": report.failed.iter().map(|(s, _)| s).collect::<Vec<_>>(),
        }),
    );
    Ok(Some(
        serde_json::to_value(&report).map_err(|e| internal(e.to_string()))?,
    ))
}

/// A new job id: the time, and a count if the time is taken.
fn new_id(db: &Db, now: Time) -> Result<String, Response> {
    let table = JobTable::new(db);
    for n in 1.. {
        let id = if n == 1 {
            format!("sim-{}", now.0)
        } else {
            format!("sim-{}-{n}", now.0)
        };
        if table.job_state(&id).map_err(|e| internal(e.0))?.is_none() {
            return Ok(id);
        }
    }
    unreachable!("some id is free")
}

/// `POST /simulate`.
async fn simulate<W: Wire + 'static>(State(shared): State<Shared>, request: Request) -> Response {
    let b: SimulateBody = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let synced = sync_if_stale::<W>(shared)?;
        let now = shared.now();
        let ask = Ask {
            subject: b.subject,
            choices: b.choices,
            situation: b.situation,
            lead: b.lead,
            weights: b.weights,
            as_of: b.as_of.unwrap_or(now),
            horizon: b.horizon,
            wider: b.wider,
            seed: b.seed,
            runs: b.runs.unwrap_or_default(),
            candidates: Vec::new(),
        };
        let world = wire::world(shared.db()).map_err(internal)?;
        let id = new_id(shared.db(), now)?;
        Runner::new(shared.db(), &world)
            .and_then(|r| r.create(&id, &ask, now))
            .map_err(error)?;
        let ended = start(shared, &id);
        if let Some(ended) = ended {
            let _ = ended.recv_timeout(Duration::from_millis(b.wait_ms));
        }
        let shown = shown(shared, &id)?;
        Ok(Json(serde_json::json!({
            "job": id,
            "state": shown.state,
            "synced": synced,
            "shown": shown,
        }))
        .into_response())
    })
    .await
}

fn shown(shared: &Shared, job: &str) -> Result<Shown, Response> {
    let world = wire::world(shared.db()).map_err(internal)?;
    Runner::new(shared.db(), &world)
        .and_then(|r| r.shown(job, shared.now()))
        .map_err(error)
}

/// A situation's runs as these routes send them: only their progress while your own guess
/// on it is owed (#257).
fn held(shared: &Shared, shown: Shown) -> Result<Response, Response> {
    match crate::guesses::result(shared, &shown) {
        Ok(Some(held)) => Ok(Json(held).into_response()),
        Ok(None) => Ok(Json(shown).into_response()),
        Err(e) => Err(internal(e.to_string())),
    }
}

/// `GET /simulate/{job}`.
async fn show(State(shared): State<Shared>, Path(job): Path<String>) -> Response {
    blocking(shared, move |shared| {
        let shown = shown(shared, &job)?;
        if matches!(shown.state.as_str(), "queued" | "running") {
            start(shared, &job);
        }
        held(shared, shown)
    })
    .await
}

/// `POST /simulate/{job}/resume`.
async fn resume(State(shared): State<Shared>, Path(job): Path<String>) -> Response {
    blocking(shared, move |shared| {
        let world = wire::world(shared.db()).map_err(internal)?;
        let runner = Runner::new(shared.db(), &world).map_err(error)?;
        runner.shown(&job, shared.now()).map_err(error)?;
        runner.unpause(&job).map_err(error)?;
        if let Some(ended) = start(shared, &job) {
            let _ = ended.recv_timeout(Duration::from_millis(WAIT_MS));
        }
        held(shared, shown(shared, &job)?)
    })
    .await
}

/// Run sets being worked in this process, by data folder and job: one worker each.
static WORKING: Mutex<BTreeSet<(PathBuf, String)>> = Mutex::new(BTreeSet::new());

/// Held while a job is worked.
pub(crate) struct Working((PathBuf, String));

impl Working {
    pub(crate) fn claim(root: PathBuf, job: &str) -> Option<Working> {
        let key = (std::fs::canonicalize(&root).unwrap_or(root), job.to_owned());
        let taken = WORKING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(key.clone());
        // Built only when taken: a guard dropped here would free the worker's claim.
        taken.then(|| Working(key))
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        WORKING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
    }
}

/// Work a job on its own thread, unless one already does. Returns a receiver that hears
/// when the worker stops.
fn start(shared: &Shared, job: &str) -> Option<mpsc::Receiver<()>> {
    let claim = Working::claim(shared.root().to_path_buf(), job)?;
    let (done, ended) = mpsc::channel();
    let shared = shared.clone();
    let job = job.to_owned();
    std::thread::spawn(move || {
        let _claim = claim;
        let step = work(shared.db(), &job, &|| shared.now());
        let state = match &step {
            Ok(Step::Settled) => "done".to_owned(),
            Ok(Step::Paused(_)) => "paused".to_owned(),
            Ok(_) => "running".to_owned(),
            Err(e) => format!("error: {e}"),
        };
        shared.events().publish(
            "simulate",
            serde_json::json!({ "job": job, "state": state }),
        );
        let _ = done.send(());
    });
    Some(ended)
}

fn work(db: &Db, job: &str, now: &dyn Fn() -> Time) -> Result<Step, String> {
    let world = wire::world(db)?;
    let runner = Runner::new(db, &world).map_err(|e| e.to_string())?;
    runner.work(job, now).map_err(|e| e.to_string())
}

/// Play a run set for a scheduled job until it is settled, paused or waiting on a seed
/// held elsewhere, or until the server is asked to stop. That is asked between two runs,
/// so none is cut off, and the runs left stay queued.
pub(crate) fn play(cx: &JobContext<'_>, runner: &Runner<'_>, job: &str) -> Result<(), String> {
    while !cx.stopping() {
        match runner.step(job, cx.now).map_err(|e| e.to_string())? {
            Step::Played(..) | Step::Grew(_) => {}
            Step::Settled | Step::Paused(_) | Step::Waiting => break,
        }
    }
    Ok(())
}

/// The scheduled job: every run set not done and not being worked here, oldest first;
/// one paused for budget is let run again.
fn pick_up(cx: &JobContext<'_>) -> Result<(), String> {
    let open = Runner::open_jobs(cx.db).map_err(|e| e.to_string())?;
    if open.is_empty() {
        return Ok(());
    }
    let world = wire::world(cx.db)?;
    let runner = Runner::new(cx.db, &world).map_err(|e| e.to_string())?;
    for (job, state) in open {
        let Some(_claim) = Working::claim(cx.db.root().to_path_buf(), &job) else {
            continue;
        };
        if state == "paused" {
            runner.unpause(&job).map_err(|e| e.to_string())?;
        }
        play(cx, &runner, &job)?;
    }
    Ok(())
}
