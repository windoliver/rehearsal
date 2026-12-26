//! Rounds: what came back after each move by the next round, and each next move played
//! from there on the same runs; see `advisor::runs::Rounds`. A few rounds read off the
//! runs, never a game solved. Two routes, one answer:
//!
//! - `GET /view/compare/{id}/rounds`, for Compare's "A few rounds".
//! - `GET /situations/{id}/rounds`, for `rehearsal rounds` and the agent's `get_rounds`.
//!   It keeps the rule of the agent's read of a comparison (`/mcp/jobs/{job}`) first:
//!   where what is known about a person may only reach a local model and a person in the
//!   runs speaks through one, it gives the decision's address and nothing else.
//!
//! Information only: it changes no share, ranking or recommendation, and keeps nothing.
//! It is held back whenever Compare holds back the shares: your own guess is asked first
//! (issue 257), or a person in the runs may not be predicted. Before the runs are done it
//! says so, and it plays no model call.

use advisor::rehearse::Wire;
use advisor::runs::{self, Runner};
use advisor::situations::{self, Advisor, Error};
use anyhow::{Result, anyhow};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::decision::runs as held;
use crate::{Route, RouteModule, Shared, wire};

/// The routes, with `V` wiring the voices, so a comparison Compare holds back is held
/// back here too.
pub fn routes<V: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "rounds",
        routes: vec![
            Route::get("/view/compare/{id}/rounds", view::<V>),
            Route::get("/situations/{id}/rounds", door::<V>),
        ],
    }
}

/// The rounds of decision `id`; `door` for the terminal and the agent.
fn shown<V: Wire>(s: &Shared, id: &str, door: bool) -> Result<serde_json::Value> {
    let db = s.db();
    if !situations::present(db)? {
        return Err(Error::NotFound(id.to_owned()).into());
    }
    let w = wire::world(db).map_err(|e| anyhow!(e))?;
    let a = Advisor::new(db, &w, Vec::new())?;
    let sit = a.situation(id)?;
    // At the door, the rule of the agent's read of a comparison comes first, before even
    // a reason that names a person.
    if door
        && let Some(job) = &sit.job
        && crate::mcp::spoken_here(s, &Runner::new(db, &w)?.plan(job)?, job)?
    {
        let link = format!("http://127.0.0.1:{}/s/{}", s.info().port, sit.id);
        return Ok(json!({"local_only": true, "link": link}));
    }
    if let Some(why) = sit.cannot_choose() {
        return Ok(json!({"withheld": why}));
    }
    if crate::guesses::waits(s, &sit)? {
        return Ok(json!({
            "withheld": "Compare asks for your own guess first. The rounds wait until then."
        }));
    }
    let Some(job) = &sit.job else {
        return Ok(json!({"waiting": "The choices have not been played yet."}));
    };
    let runner = Runner::new(db, &w)?;
    let plan = runner.plan(job)?;
    // As Compare: the server's check, then the advisor's own.
    let found = match held::closed::<V>(s, &plan, job)? {
        None => a.closed(&plan, s.now())?,
        found => found,
    };
    if let Some(found) = found {
        return Ok(json!({"withheld": held::by_name(s, &w, found)?}));
    }
    match runner.rounds(job) {
        Ok(rounds) => Ok(json!({"rounds": rounds})),
        Err(runs::Error::Invalid(why)) => Ok(json!({"waiting": why})),
        Err(e) => Err(e.into()),
    }
}

/// `GET /view/compare/{id}/rounds`.
async fn view<V: Wire>(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    reply::<V>(s, id, false).await
}

/// `GET /situations/{id}/rounds`.
async fn door<V: Wire>(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    reply::<V>(s, id, true).await
}

async fn reply<V: Wire>(s: Shared, id: String, door: bool) -> Response {
    let (code, body) = match tokio::task::spawn_blocking(move || shown::<V>(&s, &id, door)).await {
        Ok(Ok(body)) => (StatusCode::OK, body),
        Ok(Err(e)) => {
            let code = match e.downcast_ref::<Error>() {
                Some(Error::NotFound(_)) => StatusCode::NOT_FOUND,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (code, json!({"error": format!("{e:#}")}))
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": "the rounds could not be read"}),
        ),
    };
    (code, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}
