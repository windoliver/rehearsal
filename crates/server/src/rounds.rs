//! Rounds: `GET /view/compare/{id}/rounds`, for Compare. What came back after each move by
//! the next round, and each next move played from there on the same runs; see
//! `advisor::runs::Rounds`. A few rounds read off the runs, never a game solved.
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

use crate::{Route, RouteModule, Shared, wire};

/// The route, with `V` wiring the voices, so a comparison Compare holds back is held
/// back here too.
pub fn routes<V: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "rounds",
        routes: vec![Route::get("/view/compare/{id}/rounds", view::<V>)],
    }
}

fn shown<V: Wire>(s: &Shared, id: &str) -> Result<serde_json::Value> {
    let db = s.db();
    if !situations::present(db)? {
        return Err(Error::NotFound(id.to_owned()).into());
    }
    let w = wire::world(db).map_err(|e| anyhow!(e))?;
    let a = Advisor::new(db, &w, Vec::new())?;
    let sit = a.situation(id)?;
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
    if let Some(why) = crate::decision::runs::withheld::<V>(s, &plan, job)? {
        return Ok(json!({"withheld": why}));
    }
    match runner.rounds(job) {
        Ok(rounds) => Ok(json!({"rounds": rounds})),
        Err(runs::Error::Invalid(why)) => Ok(json!({"waiting": why})),
        Err(e) => Err(e.into()),
    }
}

/// `GET /view/compare/{id}/rounds`.
async fn view<V: Wire>(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    let (code, body) = match tokio::task::spawn_blocking(move || shown::<V>(&s, &id)).await {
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
