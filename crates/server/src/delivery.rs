//! The routes `rehearsal answer` and the Today card call, and the scheduled delivery
//! (package 4.6):
//!
//! - `GET /delivery`: what reached you today, the grouped line of things due today or
//!   tomorrow, what waits in "later", what was missed, the next batch, the open
//!   check-ins and the next weekly review.
//! - `GET /checkins`: every check-in. `GET /checkins/{id}`: one.
//! - `POST /checkins/{id}/answer`: `{"answer": "<one of its fixed answers>"}`. Stored as
//!   an observed event from "you, in the app".
//! - The scheduled job `deliver`, every 5 minutes in the review stage: the first steps of
//!   choices you took become action items, late or at-risk items raise a situation once
//!   (under the situations' lock, package 4.2), check-ins fire and close, the queue takes
//!   in what is new, and a batch runs when a batch time has come.
//!
//! The limit, the batch times, the review time and notifications are read from
//! `settings.toml`. Nothing here sends anything to anyone; a notification is a line on
//! this machine, and only if you turned them on.

use advisor::delivery::{self, Config, Delivery, Notify};
/// The notifiers a job may be registered with: the operating system's, or none.
pub use advisor::delivery::{Desktop, Silent};
use advisor::situations::Error;
use advisor::triggers;
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use jiff::tz::TimeZone;
use kernel::engine::World;
use kernel::nouns::Span;
use schedule::{JobContext, JobModule, JobSpec, Stage};
use serde::Deserialize;
use store::Db;

use crate::settings::{Review, Settings};
use crate::situations::writing;
use crate::status_note::{bindings, named};
use crate::{Route, RouteModule, Shared, wire};

/// The largest body the routes read.
const BODY_LIMIT: usize = 16 << 10;

/// How often delivery looks at the clock: a batch goes out within this of its time.
pub const EVERY_5_MINUTES: Span = Span(5 * 60);

pub fn routes() -> RouteModule {
    RouteModule {
        name: "delivery",
        routes: vec![
            Route::get("/delivery", board),
            Route::get("/checkins", list),
            Route::get("/checkins/{id}", one),
            Route::post("/checkins/{id}/answer", answer),
        ],
    }
}

/// The scheduled delivery, with `N` showing local notifications.
pub fn jobs<N: Notify + Default + 'static>() -> JobModule {
    JobModule {
        name: "delivery",
        jobs: vec![JobSpec {
            name: "deliver",
            every: EVERY_5_MINUTES,
            stage: Stage::Review,
            run: scheduled::<N>,
        }],
    }
}

/// What delivery reads from `settings.toml`, in the machine's time zone.
pub fn config(s: &Settings) -> Config {
    let mut working_days = [false; 7];
    for d in &s.working_hours.days {
        working_days[d.monday_zero()] = true;
    }
    Config {
        daily_limit: s.advisor.daily_limit,
        batch_times: s.advisor.batch_times.iter().map(|t| t.minutes()).collect(),
        review: match s.advisor.review {
            Review::Off => None,
            Review::At { day, time } => Some((day.monday_zero(), time.minutes())),
        },
        notifications: s.notifications.enabled,
        due_within: Span(i64::from(s.notifications.due_within_hours) * 3_600),
        zone: TimeZone::system(),
        working_days,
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

/// The world and the trigger templates of the data folder's packs. A trigger template
/// that does not load is left out.
fn setup(db: &Db) -> Result<(World, Vec<triggers::Template>), String> {
    let world = wire::world(db)?;
    let packs = wire::packs(db.root())?;
    let (templates, _) = triggers::load(&packs);
    Ok((world, templates))
}

/// Run `f` on delivery over this data folder, holding the situations' lock: delivery
/// reads situations and writes check-ins, answers and the ledger.
fn with_delivery<T>(
    shared: &Shared,
    f: impl FnOnce(&Delivery<'_>) -> Result<T, Error>,
) -> Result<T, Response> {
    let db = shared.db();
    let lock = writing(db.root());
    let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
    let world = wire::world(db).map_err(internal)?;
    let d = Delivery::new(db, &world, config(&shared.settings())).map_err(error)?;
    f(&d).map_err(error)
}

/// `GET /delivery`.
async fn board(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        // A data folder that never delivered anything has no tables, and a read makes none.
        if !delivery::present(shared.db()).map_err(error)? {
            return Ok(Json(serde_json::json!({
                "today": [], "grouped": [], "later": [], "missed": [], "check_ins": [],
                "next_batch": null, "review_at": null,
                "daily_limit": shared.settings().advisor.daily_limit,
            }))
            .into_response());
        }
        let now = shared.now();
        let board = with_delivery(shared, |d| d.board(now))?;
        Ok(Json(board).into_response())
    })
    .await
}

/// `GET /checkins`.
async fn list(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        if !delivery::present(shared.db()).map_err(error)? {
            return Ok(Json(serde_json::json!({ "check_ins": [] })).into_response());
        }
        let all = with_delivery(shared, |d| d.check_ins())?;
        Ok(Json(serde_json::json!({ "check_ins": all })).into_response())
    })
    .await
}

/// `GET /checkins/{id}`.
async fn one(State(shared): State<Shared>, Path(id): Path<String>) -> Response {
    blocking(shared, move |shared| {
        if !delivery::present(shared.db()).map_err(error)? {
            return Err(error(Error::NotFound(format!("check-in {id}"))));
        }
        let c = with_delivery(shared, |d| d.check_in(&id))?;
        Ok(Json(c).into_response())
    })
    .await
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    answer: String,
}

/// `POST /checkins/{id}/answer`.
async fn answer(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let bytes = match axum::body::to_bytes(request.into_body(), BODY_LIMIT).await {
        Ok(b) => b,
        Err(e) => return refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()),
    };
    let b: AnswerBody = match serde_json::from_slice(&bytes) {
        Ok(b) => b,
        Err(e) => return refused(StatusCode::BAD_REQUEST, format!("the body: {e}")),
    };
    blocking(shared, move |shared| {
        if !delivery::present(shared.db()).map_err(error)? {
            return Err(error(Error::NotFound(format!("check-in {id}"))));
        }
        let now = shared.now();
        let c = with_delivery(shared, |d| d.answer(&id, &b.answer, now))?;
        shared.events().publish(
            "check_in",
            serde_json::json!({ "id": c.id, "state": c.state.name() }),
        );
        Ok(Json(c).into_response())
    })
    .await
}

/// The scheduled delivery: items linked to situations, then the tick, holding the
/// situations' lock.
fn scheduled<N: Notify + Default>(cx: &JobContext<'_>) -> Result<(), String> {
    let settings = wire::read_settings(cx.db.root());
    let hours = wire::yours(&settings);
    // The cards are read under the lock: a pass over older ones would take back what
    // another pass read off a card confirmed since.
    let lock = writing(cx.db.root());
    let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
    let (world, templates) = setup(cx.db)?;
    let confirmed = bindings(cx.db).map_err(|e| e.to_string())?;
    let named = named(&world, &confirmed);
    let d = Delivery::new(cx.db, &world, config(&settings))
        .map_err(|e| e.to_string())?
        .with_identifiers(&named);
    d.link(&templates, &hours, cx.now)
        .map_err(|e| e.to_string())?;
    d.tick(&templates, &N::default(), cx.now)
        .map_err(|e| e.to_string())?;
    Ok(())
}
