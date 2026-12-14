//! The route `rehearsal note` calls (issue 137): a draft status note of the week, for
//! someone else.
//!
//! - `GET /status-note[?lines=N]`: from the week's records, what landed, what is waiting
//!   and on whom since when, what you decided and what is next, at most N lines (12
//!   unless set), grouped by project, each line citing its record; the rule that orders
//!   them; how many lines were left out; and the text you edit and copy.
//!
//! It reads only, under the situations' lock, since it reads the decisions they write.
//! Nothing here stores or sends anything.

use advisor::situations::Error;
use advisor::status_note::{self, LINES, MAX_LINES};
use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use jiff::tz::TimeZone;

use crate::situations::writing;
use crate::{Route, RouteModule, Shared, wire};

pub fn routes() -> RouteModule {
    RouteModule {
        name: "status note",
        routes: vec![Route::get("/status-note", note)],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

/// The `lines` asked for, or the default.
fn lines(query: Option<&str>) -> Result<usize, Response> {
    let asked = query
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("lines="));
    let Some(asked) = asked else {
        return Ok(LINES);
    };
    match asked.parse::<usize>() {
        Ok(n) if (1..=MAX_LINES).contains(&n) => Ok(n),
        _ => Err(refused(
            StatusCode::BAD_REQUEST,
            format!("lines takes a whole number from 1 to {MAX_LINES}"),
        )),
    }
}

/// `GET /status-note`.
async fn note(State(shared): State<Shared>, RawQuery(query): RawQuery) -> Response {
    let lines = match lines(query.as_deref()) {
        Ok(n) => n,
        Err(r) => return r,
    };
    let work = move || -> Result<Response, Response> {
        let internal = |why: String| refused(StatusCode::INTERNAL_SERVER_ERROR, why);
        let db = shared.db();
        let world = wire::world(db).map_err(internal)?;
        let lock = writing(db.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let now = shared.now();
        let note = status_note::draft(db, &world, &TimeZone::system(), lines, now)
            .map_err(|e: Error| internal(e.to_string()))?;
        Ok(Json(note).into_response())
    };
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(r) | Err(r)) => r,
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}
