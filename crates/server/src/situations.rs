//! The routes `rehearsal recommend`, `take` and `dismiss` call (package 4.2), and the
//! scheduled pass that runs the triggers on every sync:
//!
//! - `POST /recommend`: `{}`, or `{"text": "<your words>", "about": "<entity>"}` to open
//!   a situation from your own words (Build 3). Syncs first when the last sync is over
//!   30 minutes old (Build 17), runs the triggers (Build 1), plays new situations'
//!   choices on a worker thread for up to `wait_ms` (Build 6), and returns every open
//!   situation as a screen shows it.
//! - `GET /situations`: the open situations, a ranked-down trigger's after the others.
//!   `GET /situations/{id}`: one, open or ended.
//! - `POST /situations/{id}/take`: `{"choice": "<choice template>"}`, or `"other"` for
//!   something not listed (Build 13), with an optional `"stop": {"line": "…", "on":
//!   "<YYYY-MM-DD>"}`: what would make you stop or change course, asked on that day in
//!   the machine's time zone (#255). `POST /situations/{id}/dismiss`: `{}` (Build 14).
//! - `POST /situations/{id}/undo`: `{}`, within ten minutes of taking a choice in the
//!   app: as if it had not been taken (#268). After that it is refused with the reason.
//! - `POST /situations/{id}/weights`: `{"weights": {"<question>/<outcome>": 1.0}}`: the
//!   choices are played again under them (Build 7).
//! - `POST /situations/{id}/plan`: `{"cue": {"after": "1d"}, "ask": "…", "expires":
//!   "<time>"}`, the if-then kept with a choice you took (Build 15).
//! - `GET /triggers`, and `POST /triggers/{trigger}/on` to switch one on (Build 2).
//! - The scheduled job `situations`, every 30 minutes in the sync stage, right after the
//!   sync: the same pass, and the new situations' choices played.
//! - After a burst of agent hand-offs, one rule-only pass within five seconds (#188).
//!
//! Your takes, dismissals, descriptions and switches are stored as observed events from
//! "you, in the app". Nothing here sends anything to anyone: a choice is a description of
//! what you could do.

mod handoff;

pub(crate) use handoff::{Handoffs, handed_in, people_added};

use std::collections::BTreeMap;
use std::path::{Path as FolderPath, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use advisor::runs::Runner;
use advisor::situations::{self, Advisor, Cue, Error, Passed, State as Standing};
use advisor::triggers;
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use ingest::job::{self as sync_job, Wire};
use kernel::engine::World;
use kernel::nouns::{EntityId, Time};
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};
use serde::Deserialize;
use store::Db;

use crate::simulate::{SYNC_AFTER, Working, last_sync};
use crate::status_note::{Bindings, bindings, named};
use crate::{Route, RouteModule, Shared, wire};

/// The largest body the routes read.
const BODY_LIMIT: usize = 16 << 10;

/// How long `POST /recommend` waits for new situations' choices to be played.
const WAIT_MS: u64 = 5_000;

/// The routes, with what `W` wires into the sync that runs first.
pub fn routes<W: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "situations",
        routes: vec![
            Route::post("/recommend", recommend::<W>),
            Route::get("/situations", list),
            Route::get("/situations/{id}", one),
            Route::post("/situations/{id}/take", take),
            Route::post("/situations/{id}/dismiss", dismiss),
            Route::post("/situations/{id}/undo", undo),
            Route::post("/situations/{id}/weights", weigh),
            Route::post("/situations/{id}/plan", plan),
            Route::get("/triggers", list_triggers),
            Route::post("/triggers/{trigger}/on", switch_on),
        ],
    }
}

/// The scheduled pass. Registered after the sync's module, it runs right after it.
pub fn jobs() -> JobModule {
    JobModule {
        name: "situations",
        jobs: vec![JobSpec {
            name: "situations",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Sync,
            run: scheduled,
        }],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn error(e: Error) -> Response {
    match e {
        Error::Invalid(why) => refused(StatusCode::BAD_REQUEST, why),
        Error::NotFound(_) => refused(StatusCode::NOT_FOUND, e.to_string()),
        Error::Refused(why) => refused(StatusCode::CONFLICT, why),
        Error::Store(_) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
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
    let bytes: &[u8] = if bytes.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        &bytes
    };
    serde_json::from_slice(bytes)
        .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")))
}

/// The world and the trigger templates of the data folder's packs, and the record
/// identifiers confirmed on its cards. A trigger template that does not load is left out.
fn setup(db: &Db, now: Time) -> Result<(World, Vec<triggers::Template>, Bindings), String> {
    let mut world = wire::world(db)?;
    let packs = wire::packs(db.root())?;
    let templates = intake::methods::decision_templates(db, now, &mut world, packs)
        .map_err(|e| e.to_string())?;
    let confirmed = bindings(db).map_err(|e| e.to_string())?;
    Ok((world, templates, confirmed))
}

/// One writer at a time on a data folder's situations. The scheduled pass, a route and a
/// worker thread each read what is open and then write; two at once would raise the same
/// situation twice, and the second raise would find its run set already made.
static WRITING: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());

/// The lock for this data folder's situations.
pub(crate) fn writing(root: &FolderPath) -> Arc<Mutex<()>> {
    WRITING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entry(std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()))
        .or_default()
        .clone()
}

// The launcher passes the sample's fresh folder and seed to just its server.
// A seed alone, or a different data folder, must not affect a real decision.
fn for_folder<'a>(
    db: &'a Db,
    world: &'a World,
    templates: Vec<triggers::Template>,
    confirmed: &'a Bindings,
) -> Result<Advisor<'a>, Error> {
    let advisor = Advisor::new(db, world, templates)?.with_identifiers(named(world, confirmed));
    if let Some(root) = std::env::var_os("REHEARSAL_EXAMPLE_ROOT")
        && let Ok(example) = std::fs::canonicalize(root)
        && std::fs::canonicalize(db.root()).is_ok_and(|folder| folder == example)
        && let Some(seed) = std::env::var("REHEARSAL_EXAMPLE_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
    {
        return Ok(advisor.with_example_seed(seed));
    }
    Ok(advisor)
}

/// Run `f` on the advisor over this data folder, holding its lock.
pub(crate) fn with_advisor<T>(
    shared: &Shared,
    f: impl FnOnce(&Advisor<'_>) -> Result<T, Error>,
) -> Result<T, Response> {
    let db = shared.db();
    let lock = writing(db.root());
    let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
    let (world, templates, confirmed) = setup(db, shared.now()).map_err(internal)?;
    let advisor = for_folder(db, &world, templates, &confirmed).map_err(error)?;
    f(&advisor).map_err(error)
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

/// The run sets of situations still being simulated.
fn raised_jobs(shared: &Shared) -> Result<Vec<String>, Response> {
    if !situations::present(shared.db()).map_err(error)? {
        return Ok(Vec::new());
    }
    with_advisor(shared, |a| {
        Ok(a.pending()?
            .into_iter()
            .filter(|s| s.state == Standing::Raised)
            .filter_map(|s| s.job)
            .collect())
    })
}

/// Play these run sets on a worker thread, then show what they found. Returns a receiver
/// that hears when the worker stops.
pub(crate) fn play(shared: &Shared, jobs: Vec<String>) -> mpsc::Receiver<()> {
    let (done, ended) = mpsc::channel();
    let shared = shared.clone();
    std::thread::spawn(move || {
        for job in jobs {
            let Some(_claim) = Working::claim(shared.root().to_path_buf(), &job) else {
                continue;
            };
            let played = wire::world(shared.db()).and_then(|world| {
                Runner::new(shared.db(), &world)
                    .and_then(|r| r.work(&job, || shared.now()))
                    .map_err(|e| e.to_string())
            });
            let state = match played {
                Ok(_) => "played".to_owned(),
                Err(e) => format!("error: {e}"),
            };
            shared.events().publish(
                "situations",
                serde_json::json!({ "job": job, "state": state }),
            );
        }
        let _ = with_advisor(&shared, |a| pass(&shared, a));
        let _ = done.send(());
    });
    ended
}

/// Called under the situations lock. A manual pass can get there before the timer.
/// An ask alone changes Today even if no situation has reached its trigger yet.
fn pass(shared: &Shared, advisor: &Advisor<'_>) -> Result<Passed, Error> {
    let records = shared.handoffs().begin();
    let passed = advisor.pass(shared.now())?;
    shared.handoffs().finish(records);
    if records != 0 || passed != Passed::default() {
        // Only ids and counts, never record text or the details of a problem.
        let mut data = serde_json::json!({
            "raised": passed.raised, "shown": passed.shown,
            "acted": passed.acted, "asked": passed.asked,
            "closed": passed.closed, "expired": passed.expired,
            "dropped": passed.dropped, "released": passed.released,
        });
        if records != 0 {
            data["records"] = records.into();
            data["model_reads"] = "next_scheduled_run".into();
        }
        shared.events().publish("situations", data);
    }
    Ok(passed)
}

/// What `POST /recommend` reads.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecommendBody {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    about: Option<EntityId>,
    #[serde(default)]
    project: Option<EntityId>,
    /// What you wrote you want to predict, in your words (issue #266).
    #[serde(default)]
    predict: Option<String>,
    /// Two to four people or teams to put the ask in `text` to (issues #134 and #197).
    #[serde(default)]
    candidates: Vec<EntityId>,
    #[serde(default = "wait_ms")]
    wait_ms: u64,
}

fn wait_ms() -> u64 {
    WAIT_MS
}

/// `POST /recommend`.
async fn recommend<W: Wire + 'static>(State(shared): State<Shared>, request: Request) -> Response {
    let b: RecommendBody = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        if b.project.is_some() && b.about.is_none() {
            return Err(refused(
                StatusCode::BAD_REQUEST,
                "A project needs a decision subject",
            ));
        }
        if b.about.is_some() && b.text.is_none() {
            return Err(refused(
                StatusCode::BAD_REQUEST,
                "`about` goes with the words that describe a situation",
            ));
        }
        if b.predict.is_some() && (b.text.is_none() || !b.candidates.is_empty()) {
            return Err(refused(
                StatusCode::BAD_REQUEST,
                "`predict` goes with the words that describe a situation",
            ));
        }
        if !b.candidates.is_empty() && (b.text.is_none() || b.about.is_some()) {
            return Err(refused(
                StatusCode::BAD_REQUEST,
                "`candidates` go with the words of the ask, in place of `about`",
            ));
        }
        let synced = sync_if_stale::<W>(shared)?;
        let (passed, described) = with_advisor(shared, |a| {
            let passed = pass(shared, a)?;
            let now = shared.now();
            let described = match &b.text {
                Some(words) if !b.candidates.is_empty() => {
                    Some(a.describe_candidates(words, &b.candidates, now)?.id)
                }
                Some(words) => Some(
                    a.describe_in_project(
                        words,
                        b.about.as_ref(),
                        b.project.as_ref(),
                        b.predict.as_deref(),
                        now,
                    )?
                    .id,
                ),
                None => None,
            };
            Ok((passed, described))
        })?;
        let jobs = raised_jobs(shared)?;
        if !jobs.is_empty() {
            let ended = play(shared, jobs);
            let _ = ended.recv_timeout(Duration::from_millis(b.wait_ms));
        }
        let now = shared.now();
        let cards = with_advisor(shared, |a| a.cards(now))?;
        // #257: a card holds back the shares while your own guess is owed.
        let cards = crate::guesses::cards(shared, cards).map_err(error)?;
        Ok(Json(serde_json::json!({
            "synced": synced,
            "raised": passed.raised,
            "described": described,
            "situations": cards,
        }))
        .into_response())
    })
    .await
}

/// `GET /situations`.
async fn list(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        // A data folder that never held a situation has no tables, and a read makes none.
        if !situations::present(shared.db()).map_err(error)? {
            return Ok(Json(serde_json::json!({ "situations": [] })).into_response());
        }
        let now = shared.now();
        let cards = with_advisor(shared, |a| a.cards(now))?;
        let cards = crate::guesses::cards(shared, cards).map_err(error)?;
        Ok(Json(serde_json::json!({ "situations": cards })).into_response())
    })
    .await
}

/// `GET /situations/{id}`.
async fn one(State(shared): State<Shared>, Path(id): Path<String>) -> Response {
    blocking(shared, move |shared| {
        if !situations::present(shared.db()).map_err(error)? {
            return Err(error(Error::NotFound(id)));
        }
        let now = shared.now();
        let card = with_advisor(shared, |a| a.card(&id, now))?;
        let card = crate::guesses::card(shared, &mut None, card).map_err(error)?;
        Ok(Json(card).into_response())
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeBody {
    choice: String,
    #[serde(default)]
    stop: Option<StopBody>,
}

/// A stop line as a take route reads it: your words, and a local date (#255).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StopBody {
    line: String,
    on: String,
}

impl StopBody {
    /// The day to ask, from its first moment in the machine's time zone. A day before
    /// today is refused.
    pub(crate) fn read(&self, now: Time) -> Result<situations::Stop, Error> {
        use advisor::delivery::clock;
        let zone = jiff::tz::TimeZone::system();
        let day: jiff::civil::Date = self.on.trim().parse().map_err(|_| {
            Error::Invalid(format!("{:?} is not a date such as 2026-12-18", self.on))
        })?;
        if day < clock::date(&zone, now) {
            return Err(Error::Invalid(
                "the day to ask about your stop line has passed: pick today or a later day".into(),
            ));
        }
        Ok(situations::Stop {
            line: self.line.clone(),
            on: clock::start_of(&zone, day),
        })
    }
}

/// `POST /situations/{id}/take`.
async fn take(State(shared): State<Shared>, Path(id): Path<String>, request: Request) -> Response {
    let b: TakeBody = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let now = shared.now();
        let card = with_advisor(shared, |a| {
            let stop = b.stop.as_ref().map(|s| s.read(now)).transpose()?;
            a.take_with(&id, &b.choice, stop.as_ref(), now)?;
            a.card(&id, now)
        })?;
        Ok(Json(card).into_response())
    })
    .await
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// `POST /situations/{id}/dismiss`.
async fn dismiss(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    if let Err(r) = body::<Empty>(request).await {
        return r;
    }
    blocking(shared, move |shared| {
        let now = shared.now();
        let card = with_advisor(shared, |a| {
            a.dismiss(&id, now)?;
            a.card(&id, now)
        })?;
        Ok(Json(card).into_response())
    })
    .await
}

/// `POST /situations/{id}/undo`.
async fn undo(State(shared): State<Shared>, Path(id): Path<String>, request: Request) -> Response {
    if let Err(r) = body::<Empty>(request).await {
        return r;
    }
    blocking(shared, move |shared| {
        let now = shared.now();
        let card = with_advisor(shared, |a| {
            a.undo(&id, now)?;
            a.card(&id, now)
        })?;
        Ok(Json(card).into_response())
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WeightsBody {
    weights: BTreeMap<String, f64>,
}

/// `POST /situations/{id}/weights`.
async fn weigh(State(shared): State<Shared>, Path(id): Path<String>, request: Request) -> Response {
    let b: WeightsBody = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let now = shared.now();
        let s = with_advisor(shared, |a| a.weigh(&id, b.weights, now))?;
        if let Some(job) = s.job {
            play(shared, vec![job]);
        }
        let card = with_advisor(shared, |a| a.card(&id, now))?;
        let card = crate::guesses::card(shared, &mut None, card).map_err(error)?;
        Ok(Json(card).into_response())
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanBody {
    cue: Cue,
    ask: String,
    expires: Time,
}

/// `POST /situations/{id}/plan`.
async fn plan(State(shared): State<Shared>, Path(id): Path<String>, request: Request) -> Response {
    let b: PlanBody = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let now = shared.now();
        let plan = with_advisor(shared, |a| a.plan(&id, b.cue, &b.ask, b.expires, now))?;
        Ok(Json(plan).into_response())
    })
    .await
}

/// `GET /triggers`.
async fn list_triggers(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        if !situations::present(shared.db()).map_err(error)? {
            let (_, templates, _) = setup(shared.db(), shared.now()).map_err(internal)?;
            let names: Vec<_> = templates
                .iter()
                .map(|t| serde_json::json!({"trigger": t.trigger, "mode": "active"}))
                .collect();
            return Ok(Json(serde_json::json!({ "triggers": names })).into_response());
        }
        let now = shared.now();
        let states = with_advisor(shared, |a| a.triggers(now))?;
        Ok(Json(serde_json::json!({ "triggers": states })).into_response())
    })
    .await
}

/// `POST /triggers/{trigger}/on`.
async fn switch_on(
    State(shared): State<Shared>,
    Path(trigger): Path<String>,
    request: Request,
) -> Response {
    if let Err(r) = body::<Empty>(request).await {
        return r;
    }
    blocking(shared, move |shared| {
        let now = shared.now();
        let state = with_advisor(shared, |a| a.switch_on(&trigger, now))?;
        Ok(Json(state).into_response())
    })
    .await
}

/// The scheduled job: the pass, then the new situations' choices played and shown.
fn scheduled(cx: &JobContext<'_>) -> Result<(), String> {
    // Read the world and its pending situations under the same lock as
    // /recommend. Never play a newly submitted decision in an older world.
    let lock = writing(cx.db.root());
    let guard = lock.lock().unwrap_or_else(|p| p.into_inner());
    let (world, templates, confirmed) = setup(cx.db, cx.now)?;
    let advisor = for_folder(cx.db, &world, templates, &confirmed).map_err(|e| e.to_string())?;
    let passed = advisor.pass(cx.now).map_err(|e| e.to_string())?;
    let pending = advisor.pending().map_err(|e| e.to_string())?;
    drop(guard);
    let runner = Runner::new(cx.db, &world).map_err(|e| e.to_string())?;
    let mut played = false;
    for s in pending {
        let Some(job) = s.job.filter(|_| s.state == Standing::Raised) else {
            continue;
        };
        let Some(_claim) = Working::claim(cx.db.root().to_path_buf(), &job) else {
            continue;
        };
        crate::simulate::play(cx, &runner, &job)?;
        if cx.stopping() {
            // The next start's pass shows what was played, and plays the rest.
            return Ok(());
        }
        played = true;
    }
    if played || !passed.raised.is_empty() {
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        // Read the cards again. One confirmed while the runs played may name a team whose
        // asks another pass has read, and a pass that does not know it takes them back.
        let (world, templates, confirmed) = setup(cx.db, cx.now)?;
        for_folder(cx.db, &world, templates, &confirmed)
            .and_then(|advisor| advisor.pass(cx.now))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
