//! The routes the `voice` command calls (issue #133): your own card, read only from
//! messages you sent.
//!
//! - `GET /voice`: the card as of now, each line with the records it was read from, the
//!   keys of the lines you removed, and whether a first draft uses it yet.
//! - `POST /voice/edit`: `{"line": "<key>", "text": "<your words>"}`. Returns the line as
//!   it now stands.
//! - `POST /voice/remove`: `{"line": "<key>"}`. The line is left out of the card.
//!
//! Nothing here writes a belief, a card version or a forecast.

use axum::Json;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use memory::voice::VoiceCard;
use memory::{Memory, MemoryError};
use serde::Deserialize;
use store::Db;

use crate::{Route, RouteModule, Shared};

/// The largest body an edit reads.
const BODY_LIMIT: usize = 4 << 10;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "voice",
        routes: vec![
            Route::get("/voice", card),
            Route::post("/voice/edit", edit),
            Route::post("/voice/remove", remove),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn error(e: MemoryError) -> Response {
    match e {
        MemoryError::Invalid(why) | MemoryError::Refused(why) => {
            refused(StatusCode::BAD_REQUEST, why)
        }
        other => refused(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
    }
}

async fn blocking(
    shared: Shared,
    work: impl FnOnce(&Shared) -> Result<Response, Response> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || work(&shared)).await {
        Ok(Ok(r) | Err(r)) => r,
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// Whether this data folder holds memory's tables. A read makes none.
fn present(db: &Db) -> Result<bool, Response> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 1 FROM sqlite_schema WHERE name = 'memory_lines'",
            [],
            |r| r.get(0),
        )
    })
    .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.0))
}

/// `GET /voice`.
async fn card(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        let (db, now) = (shared.db(), shared.now());
        if !present(db)? {
            let empty = VoiceCard {
                as_of: now,
                sent: 0,
                enough: false,
                needed: memory::voice::ENOUGH,
                lines: Vec::new(),
                removed: Vec::new(),
            };
            return Ok(Json(empty).into_response());
        }
        let card = Memory::open(db).and_then(|m| m.voice(now)).map_err(error)?;
        Ok(Json(card).into_response())
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    line: String,
    #[serde(default)]
    text: Option<String>,
}

async fn body(request: Request) -> Result<Change, Response> {
    let bytes = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|e| refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")))
}

/// `POST /voice/edit`.
async fn edit(State(shared): State<Shared>, request: Request) -> Response {
    let change = match body(request).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    let Some(text) = change.text else {
        return refused(StatusCode::BAD_REQUEST, "an edit needs your words in text");
    };
    blocking(shared, move |shared| {
        let line = Memory::open(shared.db())
            .and_then(|m| m.edit_voice(&change.line, &text, shared.now()))
            .map_err(error)?;
        Ok(Json(line).into_response())
    })
    .await
}

/// `POST /voice/remove`.
async fn remove(State(shared): State<Shared>, request: Request) -> Response {
    let change = match body(request).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    if change.text.is_some() {
        return refused(StatusCode::BAD_REQUEST, "a removal takes no text");
    }
    blocking(shared, move |shared| {
        Memory::open(shared.db())
            .and_then(|m| m.remove_voice(&change.line, shared.now()))
            .map_err(error)?;
        Ok(Json(serde_json::json!({ "removed": change.line })).into_response())
    })
    .await
}
