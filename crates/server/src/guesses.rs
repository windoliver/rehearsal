//! Your own guess first (#257).
//!
//! - `POST /ledger/guesses`: `{"on": true}` or `{"on": false}`, the Ledger's switch
//!   "Score my own guesses too". It writes `ledger.own_guesses` in `settings.toml`, the
//!   same key `rehearsal set` takes. Off by default.
//! - `POST /situations/{id}/guess`: `{"answer": "<answer>"}`, one of `very_unlikely`,
//!   `unlikely`, `even`, `likely`, `very_likely` or `skip`, about the goal of the
//!   situation's comparison. Refused with the switch off, for a goal that is not a yes or
//!   no question, once an answer is saved, and once the shares were shown.
//!
//! Compare asks the question and withholds the shares until then (`decision`). Every
//! other route that sends a decision's shares asks [`card`] or [`result`] first: the
//! situation's card (`/recommend`, `/situations`, `/situations/{id}`) and its runs'
//! result (`/mcp/jobs/{job}`, `/simulate/{job}`). Shares sent by any of them close the
//! question. A guess is never a row of the ledger; Ledger scores it beside the forecast
//! it is paired with.

use advisor::runs::{Runner, Shown};
use advisor::situations::{self, Advisor, Card, Error, Situation, guess};
use advisor::triggers;
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kernel::engine::World;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Route, RouteModule, Shared, settings, wire};

/// The largest body the routes read.
const BODY_LIMIT: usize = 1 << 10;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "guesses",
        routes: vec![
            Route::post("/ledger/guesses", switch),
            Route::post("/situations/{id}/guess", answer),
        ],
    }
}

/// Whether your own guesses are asked and scored, as `settings.toml` says now. A file
/// that does not read keeps the last good settings.
pub(crate) fn on(s: &Shared) -> bool {
    settings::read(s.root())
        .map(|x| x.own_guesses)
        .unwrap_or_else(|_| s.settings().own_guesses)
}

/// What a route says in place of the shares while your own guess is owed.
pub(crate) const FIRST: &str =
    "Your own guess comes first: answer it in Compare choices, and the shares appear there.";

/// Whether your own guess on this situation is still owed: your guesses on, the decision
/// open, no guess saved and no share of it shown yet. Its goal must also be a yes or no
/// question, which [`asked`] reads from the runs' result. None is owed where no share will
/// be shown.
pub(crate) fn waits(s: &Shared, sit: &Situation) -> Result<bool, Error> {
    Ok(on(s)
        && sit.cannot_choose().is_none()
        && sit.state.pending()
        && s.now() <= sit.deadline
        && guess::of(s.db(), &sit.id)?.is_none()
        && guess::shown_at(s.db(), &sit.id)?.is_none())
}

/// The question your guess is asked on, as the routes send it, when the goal is a yes or
/// no question.
pub(crate) fn asked(w: &World, shown: &Shown) -> Option<Value> {
    let (question, outcome) = guess::question(w, shown)?;
    let text = w.schema.questions.get(&question).map(|q| q.text.clone());
    Some(json!({ "question": question, "outcome": outcome, "text": text }))
}

/// A situation's card as the situation routes send it. While your own guess is owed, it
/// holds back each choice's share, the gaps and the line that says what would flip the
/// lead, and says why. A card that sends a share marks the situation's shares shown.
/// `world` is read once, the first time a card needs it.
pub(crate) fn card(s: &Shared, world: &mut Option<World>, card: Card) -> Result<Value, Error> {
    let sit = &card.situation;
    if !card.choices.iter().any(|c| c.lead.is_some()) {
        return Ok(json!(card));
    }
    if let Some(job) = sit.job.as_deref()
        && waits(s, sit)?
    {
        let w = match world.take() {
            Some(w) => w,
            None => wire::world(s.db()).map_err(Error::Store)?,
        };
        let w = world.insert(w);
        let shown = Runner::new(s.db(), w).and_then(|r| r.shown(job, s.now()))?;
        if let Some(ask) = asked(w, &shown) {
            let mut held = json!(card);
            for c in held["choices"].as_array_mut().into_iter().flatten() {
                c["lead"] = Value::Null;
                c["questions"] = json!({});
            }
            held["sensitivity"] = Value::Null;
            held["gaps"] = json!([]);
            held["withheld"] = json!(FIRST);
            held["guess"] = ask;
            return Ok(held);
        }
    }
    guess::mark_shown(s.db(), &sit.id, s.now())?;
    Ok(json!(card))
}

/// [`card`] for each card.
pub(crate) fn cards(s: &Shared, cards: Vec<Card>) -> Result<Vec<Value>, Error> {
    let mut world = None;
    cards.into_iter().map(|c| card(s, &mut world, c)).collect()
}

/// A runs' result as the job routes send it. While your own guess is owed on the
/// situation the job plays, only its progress and why (`Some`). Otherwise `None`, to send
/// it as it is, and a result with a share marks that situation's shares shown. Its shares
/// are held back too where the simulation cannot choose between your options.
pub(crate) fn result(s: &Shared, shown: &Shown) -> Result<Option<Value>, Error> {
    let db = s.db();
    if !shown.choices.iter().any(|c| c.done > 0) || !situations::present(db)? {
        return Ok(None);
    }
    let w = wire::world(db).map_err(Error::Store)?;
    let packs = wire::packs(s.root()).map_err(Error::Store)?;
    let advisor = Advisor::new(db, &w, triggers::load(&packs).0)?;
    let job = &shown.job;
    let Some(sit) = advisor
        .situations()?
        .into_iter()
        .find(|x| x.job.as_ref() == Some(job) || x.jobs_before.contains(job))
    else {
        return Ok(None);
    };
    let held = |why: &str| {
        json!({"job": job, "state": shown.state, "partial": shown.partial, "runs": shown.runs,
            "withheld": why, "words": [why]})
    };
    if let Some(why) = sit.cannot_choose() {
        return Ok(Some(held(&why)));
    }
    if waits(s, &sit)?
        && let Some(ask) = asked(&w, shown)
    {
        let mut held = held(FIRST);
        held["guess"] = ask;
        return Ok(Some(held));
    }
    guess::mark_shown(db, &sit.id, s.now())?;
    Ok(None)
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(json!({ "error": why.into() }))).into_response()
}

fn error(e: Error) -> Response {
    match e {
        Error::Invalid(why) => refused(StatusCode::BAD_REQUEST, why),
        Error::NotFound(_) => refused(StatusCode::NOT_FOUND, e.to_string()),
        Error::Refused(why) => refused(StatusCode::CONFLICT, why),
        Error::Store(_) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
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

async fn body<T: serde::de::DeserializeOwned>(request: Request) -> Result<T, Response> {
    let bytes = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|e| refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    on: bool,
}

/// `POST /ledger/guesses`.
async fn switch(State(shared): State<Shared>, request: Request) -> Response {
    let b: Switch = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |s| {
        let value = if b.on { "on" } else { "off" };
        settings::set(s.root(), "ledger.own_guesses", value).map_err(|e| match e {
            settings::SetError::File(_) => {
                refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
            }
            _ => refused(StatusCode::BAD_REQUEST, e.to_string()),
        })?;
        s.events()
            .publish("settings", json!({ "ledger.own_guesses": b.on }));
        Ok(Json(json!({ "on": b.on })).into_response())
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answered {
    answer: String,
}

/// `POST /situations/{id}/guess`.
async fn answer(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let b: Answered = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |s| {
        let Some(answer) = guess::Answer::parse(&b.answer) else {
            return Err(refused(
                StatusCode::BAD_REQUEST,
                format!(
                    "`{}` is not an answer; the answers are {}",
                    b.answer,
                    guess::Answer::ALL.map(|a| a.name()).join(", ")
                ),
            ));
        };
        if !on(s) {
            return Err(refused(
                StatusCode::CONFLICT,
                "Your own guesses are off. Turn on “Score my own guesses too” in Ledger first.",
            ));
        }
        let (db, now) = (s.db(), s.now());
        if !situations::present(db).map_err(error)? {
            return Err(error(Error::NotFound(id)));
        }
        let w = wire::world(db).map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let packs =
            wire::packs(s.root()).map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let advisor = Advisor::new(db, &w, triggers::load(&packs).0).map_err(error)?;
        let sit = advisor.situation(&id).map_err(error)?;
        if !sit.state.pending() || now > sit.deadline {
            return Err(error(Error::Refused(
                "This decision is closed, so there is nothing left to guess.".into(),
            )));
        }
        let Some(job) = &sit.job else {
            return Err(error(Error::Refused(
                "This decision has no comparison to guess before.".into(),
            )));
        };
        let shown = Runner::new(db, &w)
            .and_then(|r| r.shown(job, now))
            .map_err(|e| error(e.into()))?;
        let Some((question, outcome)) = guess::question(&w, &shown) else {
            return Err(error(Error::Refused(
                "This comparison's goal is not a yes or no question.".into(),
            )));
        };
        let saved = guess::save(db, &id, &question, &outcome, answer, now).map_err(error)?;
        s.events().publish("situations", json!({ "guess": id }));
        Ok(Json(json!({ "guess": saved })).into_response())
    })
    .await
}
