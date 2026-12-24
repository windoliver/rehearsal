//! A draft you confirmed, over HTTP (issue #232; design §11 "Sending a draft you
//! confirmed"). The app sends nothing: your own agent may, when you tell it to.
//!
//! For the Rehearse screen alone:
//!
//! - `POST /rehearse/goes`: `{"situation": "<id>", "choice": "<choice template>"}`, where
//!   a draft for this choice would go, or why it cannot be confirmed, and the draft that
//!   is confirmed for the situation now.
//! - `POST /rehearse/confirm`: the same with `"text"`: confirm these exact words.
//! - `POST /rehearse/withdraw`: `{"situation": "<id>"}`, as editing the words does.
//!
//! Confirming is yours, so these three answer the page, which a browser signs in by its
//! cookie, and refuse a program that calls with the token, as the command and the agent
//! door do.
//!
//! For the agent door:
//!
//! - `GET /rehearse/confirmed/{situation}`: the confirmed draft, or none and the page to
//!   confirm one on. For a folder whose records may only reach a local model, the page's
//!   link and nothing else, whether a draft is confirmed or not.

use advisor::situations::{Advisor, Confirmed, Error, Goes};
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::nouns::{ChoiceTemplateId, Time};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::rehearse::local_only;
use crate::situations::writing;
use crate::{Route, RouteModule, Shared, wire};

/// The largest body the routes read: a draft is at most 16 KiB.
const BODY_LIMIT: usize = 20 << 10;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "confirmed draft",
        routes: vec![
            Route::post("/rehearse/goes", goes),
            Route::post("/rehearse/confirm", confirm),
            Route::post("/rehearse/withdraw", withdraw),
            Route::get("/rehearse/confirmed/{situation}", confirmed),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(json!({ "error": why.into() }))).into_response()
}

fn error(e: Error) -> Response {
    let status = match &e {
        Error::Invalid(_) => StatusCode::BAD_REQUEST,
        Error::NotFound(_) => StatusCode::NOT_FOUND,
        Error::Refused(_) => StatusCode::CONFLICT,
        Error::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    refused(status, e.to_string())
}

/// Whether the page sent this: a browser names its origin, which the guard has checked,
/// and carries its cookie, never the token in a header.
fn from_page(headers: &HeaderMap) -> bool {
    headers.contains_key(header::ORIGIN) && !headers.contains_key(header::AUTHORIZATION)
}

/// Run `f` on the situations, one request at a time, as every write to them is.
async fn with<T: Serialize>(
    shared: Shared,
    f: impl FnOnce(&Shared, &Advisor<'_>, Time) -> Result<T, Response> + Send + 'static,
) -> Response {
    let work = move || -> Result<Response, Response> {
        let db = shared.db();
        let internal = |why| refused(StatusCode::INTERNAL_SERVER_ERROR, why);
        let world = wire::world(db).map_err(internal)?;
        let lock = writing(db.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let advisor = Advisor::new(db, &world, Vec::new()).map_err(error)?;
        f(&shared, &advisor, shared.now()).map(|t| Json(t).into_response())
    };
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(r) | Err(r)) => r,
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// A body the page sent.
async fn page_body<T: serde::de::DeserializeOwned>(request: Request) -> Result<T, Response> {
    if !from_page(request.headers()) {
        return Err(refused(
            StatusCode::FORBIDDEN,
            "only you can confirm a draft, on the Rehearse screen",
        ));
    }
    let bytes = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|e| refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    situation: String,
    choice: ChoiceTemplateId,
}

/// What the Rehearse screen shows under the draft box.
#[derive(Serialize)]
struct Shown {
    /// Where a draft for this choice would go.
    goes: Option<Goes>,
    /// Why one cannot be confirmed.
    why: Option<String>,
    /// The choice in the words Compare shows: yours when you described it, or the pack's.
    called: Option<String>,
    /// The draft confirmed for the situation now, for this choice or another.
    draft: Option<Confirmed>,
    /// The agent door gives only the page's link, so the draft is copied by hand.
    by_hand: bool,
}

/// `POST /rehearse/goes`.
async fn goes(State(shared): State<Shared>, request: Request) -> Response {
    let asked: Which = match page_body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    with(shared, move |shared, a, now| {
        let (goes, why) = match a.draft_goes(&asked.situation, &asked.choice, now) {
            Ok(goes) => (Some(goes), None),
            Err(Error::Refused(why) | Error::Invalid(why)) => (None, Some(why)),
            Err(e) => return Err(error(e)),
        };
        let decision = a.situation(&asked.situation).map_err(error)?;
        let mut choices = decision.choices.into_iter();
        let choice = choices.find(|c| c.choice == asked.choice);
        Ok(Shown {
            goes,
            why,
            called: choice.map(|c| c.words().to_owned()),
            draft: a.confirmed_draft(&asked.situation, now).map_err(error)?,
            by_hand: local_only(shared)?,
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Words {
    situation: String,
    choice: ChoiceTemplateId,
    text: String,
}

/// `POST /rehearse/confirm`.
async fn confirm(State(shared): State<Shared>, request: Request) -> Response {
    let asked: Words = match page_body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    with(shared, move |_, a, now| {
        a.confirm_draft(&asked.situation, &asked.choice, &asked.text, now)
            .map_err(error)
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Withdrawn {
    situation: String,
}

/// `POST /rehearse/withdraw`.
async fn withdraw(State(shared): State<Shared>, request: Request) -> Response {
    let asked: Withdrawn = match page_body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    with(shared, move |_, a, now| {
        a.withdraw_draft(&asked.situation, now).map_err(error)?;
        Ok(json!({ "withdrawn": asked.situation }))
    })
    .await
}

/// `GET /rehearse/confirmed/{situation}`.
async fn confirmed(State(shared): State<Shared>, Path(id): Path<String>) -> Response {
    with(shared, move |shared, a, now| -> Result<Value, Response> {
        let s = a.situation(&id).map_err(error)?;
        // Its choices, where you pick the one to rehearse and confirm a draft for.
        let page = format!("http://127.0.0.1:{}/s/{}", shared.info().port, s.id);
        if local_only(shared)? {
            return Ok(json!({ "local_only": true, "link": page }));
        }
        Ok(match a.confirmed_draft(&id, now).map_err(error)? {
            Some(draft) => json!({ "draft": draft }),
            None => json!({
                "draft": null,
                "why": "no draft is confirmed for this situation: only you can confirm one, \
                        on the Rehearse screen",
                "page": page,
            }),
        })
    })
    .await
}
