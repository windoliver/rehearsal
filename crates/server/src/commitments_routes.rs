//! The routes the `items` command calls (package 4.4, Builds 3, 8 and 11):
//!
//! - `GET /items`: open items in both directions, the "maybe" list, each owner's record
//!   on dated promises, extraction's score per source, and `unconfirmed_people`: how
//!   many people your records name that you have not confirmed. It is for the terminal
//!   and the agent door; the screen reads the lists on Today. An item kept on this
//!   machine is counted in `withheld`, by list, and not shown, and `address` opens Today
//!   (issue 263).
//! - `POST /items/{id}/confirm`: `{}`, or `{"owner": "<name>"}` to say who owes an item
//!   whose owner has no name. The item is open.
//! - `POST /items/{id}/dismiss`: `{}`. It was not a promise.
//! - `POST /items/{id}/correct`: `{"owner": "<name>", "due": "YYYY-MM-DD"}`, either or
//!   both.
//!
//! Each answer is stored as your action, an observed event from "you, in the app", and
//! returns the item as it now stands. Nothing here sends anything to anyone.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use commitments::extract::{NoPeople, People};
use commitments::view::{Lists, Shown};
use commitments::{Commitments, CommitmentsError, Correction, Party};
use kernel::api::{Cut, LogId, Row, Rows, Store};
use kernel::nouns::{EntityId, Event};
use scoring::observe::Handles;
use serde::Deserialize;
use store::Db;

use crate::intake_routes::access;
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
        let mut lists = if commitments::present(db).map_err(error)? {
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
        let withheld = hold_back(shared, &mut lists)
            .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
        let [you_owe, owed_to_you, maybe] = withheld;
        let mut body = serde_json::json!(lists);
        body["unconfirmed_people"] = unconfirmed.into();
        body["withheld"] =
            serde_json::json!({"you_owe":you_owe,"owed_to_you":owed_to_you,"maybe":maybe});
        body["address"] = format!("http://127.0.0.1:{}/today", shared.info().port).into();
        Ok(Json(body).into_response())
    })
    .await
}

/// Take each item kept on this machine out of `lists`, and count them by list. A session
/// waiting for your answer (#274) is counted under "You owe", where it is listed. An item
/// whose record the log no longer holds is kept: what it came by cannot be told.
fn hold_back(shared: &Shared, lists: &mut Lists) -> anyhow::Result<[usize; 3]> {
    if lists.you_owe.is_empty()
        && lists.waiting_sessions.is_empty()
        && lists.owed_to_you.is_empty()
        && lists.maybe.is_empty()
    {
        return Ok([0; 3]);
    }
    let db = shared.db();
    let world = crate::wire::world(db).map_err(anyhow::Error::msg)?;
    let kept = access::Kept::stored(shared, world.schema.clone())?;
    let Rows { rows, .. } = db.read(
        LogId::Observed,
        &Cut {
            recorded_at: shared.now(),
        },
    )?;
    let records: HashMap<&str, &Event> = rows
        .iter()
        .filter_map(|r| match r {
            Row::Event(e) if !e.erased => Some((e.id.as_str(), e)),
            _ => None,
        })
        .collect();
    let people = Handles::of_world(&world);
    let here = |shown: &Shown| {
        let item = &shown.item;
        let Some(record) = records.get(item.record.as_str()) else {
            return true;
        };
        let parties: Vec<EntityId> = [&item.owner, &item.to]
            .into_iter()
            .filter_map(|p| match p {
                Party::Person { entity, handle } => {
                    entity.clone().or_else(|| people.entity(handle))
                }
                _ => None,
            })
            .collect();
        kept.here(parties.iter().map(EntityId::as_str), &[*record])
    };
    let count = |list: &mut Vec<Shown>| {
        let all = list.len();
        list.retain(|s| !here(s));
        all - list.len()
    };
    let sessions = lists.waiting_sessions.len();
    lists.waiting_sessions.retain(|w| {
        records
            .get(w.record.as_str())
            .is_some_and(|record| !kept.here([], &[*record]))
    });
    let sessions = sessions - lists.waiting_sessions.len();
    Ok([
        count(&mut lists.you_owe) + sessions,
        count(&mut lists.owed_to_you),
        count(&mut lists.maybe),
    ])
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
