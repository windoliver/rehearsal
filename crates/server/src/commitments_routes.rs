//! The routes the `items` command calls (package 4.4, Builds 3, 8 and 11):
//!
//! - `GET /items`: open items in both directions, the "maybe" list, each owner's record
//!   on dated promises, extraction's score per source, and `unconfirmed_people`: how
//!   many people your records name that you have not confirmed.
//! - `POST /items/{id}/confirm`: `{}`, or `{"owner": "<name>"}` to say who owes an item
//!   whose owner has no name. The item is open.
//! - `POST /items/{id}/dismiss`: `{}`. It was not a promise.
//! - `POST /items/{id}/correct`: `{"owner": "<name>", "due": "YYYY-MM-DD"}`, either or
//!   both.
//!
//! Each answer is stored as your action, an observed event from "you, in the app", and
//! returns the item as it now stands. Nothing here sends anything to anyone.

use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use commitments::extract::{NoPeople, People};
use commitments::view::Lists;
use commitments::{Commitments, CommitmentsError, Correction};
use scoring::observe::Handles;
use serde::Deserialize;
use store::Db;

use crate::{Route, RouteModule, Shared};

/// The largest body an answer route reads.
const BODY_LIMIT: usize = 4 << 10;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "commitments",
        routes: vec![
            Route::get("/items", list),
            Route::post("/items/{id}/confirm", confirm),
            Route::post("/items/{id}/dismiss", dismiss),
            Route::post("/items/{id}/correct", correct),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn error(e: CommitmentsError) -> Response {
    match e {
        CommitmentsError::NotFound(_) => refused(StatusCode::NOT_FOUND, e.to_string()),
        CommitmentsError::Refused(why) => refused(StatusCode::BAD_REQUEST, why),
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

/// Whose a name is, from the entities the data folder holds; no one, if its packs do
/// not load.
pub fn people(db: &Db) -> Box<dyn People> {
    match crate::wire::world(db) {
        Ok(world) => Box::new(Handles::of_world(&world)),
        Err(_) => Box::new(NoPeople),
    }
}

/// `GET /items`, with how many people your records name that you have not confirmed:
/// asks from them are not listed yet (#261).
async fn list(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        let db = shared.db();
        let unconfirmed = crate::intake_routes::unconfirmed_people(shared, None)
            .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
        let lists = if commitments::present(db).map_err(error)? {
            let hours = crate::wire::yours(&shared.settings());
            Commitments::open(db)
                .and_then(|c| c.lists(&hours, shared.now()))
                .map_err(error)?
        } else {
            // A data folder that never held an item has no tables, and a read makes none. A
            // session waiting for your answer is read from the records alone (#274).
            Lists {
                you_owe: Vec::new(),
                waiting_sessions: commitments::view::waiting_sessions(db).map_err(error)?,
                owed_to_you: Vec::new(),
                maybe: Vec::new(),
                sources: Vec::new(),
            }
        };
        let mut body = serde_json::json!(lists);
        body["unconfirmed_people"] = unconfirmed.into();
        Ok(Json(body).into_response())
    })
    .await
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    owner: Option<String>,
    due: Option<String>,
}

async fn body(request: Request) -> Result<Answer, Response> {
    let bytes = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|e| refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()))?;
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Answer::default());
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")))
}

#[derive(Clone, Copy)]
enum Act {
    Confirm,
    Dismiss,
    Correct,
}

async fn act(shared: Shared, id: String, request: Request, act: Act) -> Response {
    let answer = match body(request).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let db = shared.db();
        if !commitments::present(db).map_err(error)? {
            return Err(refused(StatusCode::NOT_FOUND, format!("no item {id}")));
        }
        let c = Commitments::open(db).map_err(error)?;
        let people = people(db);
        let now = shared.now();
        let item = match act {
            Act::Confirm if answer.due.is_some() => {
                return Err(refused(
                    StatusCode::BAD_REQUEST,
                    "a confirmation names an owner at most",
                ));
            }
            Act::Confirm => c.confirm(&id, answer.owner.as_deref(), &*people, now),
            Act::Dismiss if answer.owner.is_some() || answer.due.is_some() => {
                return Err(refused(
                    StatusCode::BAD_REQUEST,
                    "a dismissal takes no fields",
                ));
            }
            Act::Dismiss => c.dismiss(&id, &*people, now),
            Act::Correct => {
                let fix = Correction {
                    owner: answer.owner,
                    due: answer.due,
                };
                c.correct(&id, &fix, &*people, now)
            }
        }
        .map_err(error)?;
        let shown = c
            .shown(item, &crate::wire::yours(&shared.settings()), now)
            .map_err(error)?;
        Ok(Json(shown).into_response())
    })
    .await
}

/// `POST /items/{id}/confirm`.
async fn confirm(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    act(shared, id, request, Act::Confirm).await
}

/// `POST /items/{id}/dismiss`.
async fn dismiss(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    act(shared, id, request, Act::Dismiss).await
}

/// `POST /items/{id}/correct`.
async fn correct(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    act(shared, id, request, Act::Correct).await
}
