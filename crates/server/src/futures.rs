//! Futures (issue 258): named worlds that differ in kind, and a decision's choices played
//! under them only when you ask.
//!
//! - `GET /view/compare/{id}/futures`, for Compare, which is on this machine: the futures
//!   named for the decision's kind, a pack's and yours, what a future of that kind may
//!   change, one row per future played beside the current comparison (the lead holds, or
//!   it changes to another choice), and why none can be played now, if so.
//! - `POST /futures`: `{"for": "<kind>", "about": "…", "changes": [{"set": {"behaviour":
//!   "…", "input": "…", "value": 0.2}}, {"inject": {"event": "…", "after": "1d"}}],
//!   "sign": "<trigger>"}`: name one of yours. Refused with a 400 and the reason when a
//!   change is not one its pack allows, and with a 409 once its kind has three.
//! - `POST /futures/remove`: `{"future": "yours/1"}`: remove one of yours. A comparison
//!   already played under it keeps its row.
//! - `POST /situations/{id}/futures`: `{}`: play the decision's choices under each future
//!   named for its kind not yet played beside its comparison, one run set each, on a
//!   worker thread.
//!
//! Today names the future a trigger is an early sign of on the decision it raises; see
//! [`signs`]. Nothing here changes a share, a ranking or a recommendation of the
//! comparison itself, and nothing is sent anywhere.

use advisor::futures::{self, Draft, Future};
use advisor::rehearse::Wire;
use advisor::runs::Runner;
use advisor::situations::{self, Advisor, Error, Situation};
use advisor::triggers::{self, Raises, Template};
use anyhow::{Result, anyhow};
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::engine::World;
use kernel::nouns::{EventType, KindId, Value};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::simulate::Working;
use crate::{Route, RouteModule, Shared, wire};

/// The largest body the routes read.
const BODY_LIMIT: usize = 16 << 10;

/// The routes, with `V` wiring the voices, so a comparison Compare holds back is held
/// back here too.
pub fn routes<V: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "futures",
        routes: vec![
            Route::get("/view/compare/{id}/futures", view::<V>),
            Route::post("/futures", name),
            Route::post("/futures/remove", remove),
            Route::post("/situations/{id}/futures", run),
        ],
    }
}

/// The futures named in the data folder's packs and yours, the trigger templates their
/// early signs are checked against, and why any pack future did not load.
pub(crate) fn named(s: &Shared) -> Result<(Vec<Future>, Vec<Template>, Vec<String>)> {
    let packs = wire::packs(s.root()).map_err(|e| anyhow!(e))?;
    let (templates, _) = triggers::load(&packs);
    let (found, problems) = futures::load(&packs, &templates);
    Ok((futures::named(s.db(), found)?, templates, problems))
}

/// What Today says of a decision a trigger raised: the futures that trigger is an early
/// sign of, each by its name and its words.
pub(crate) fn signs(named: &[Future], w: &World, s: &Situation) -> Vec<serde_json::Value> {
    let Some(kind) = w.entities.get(&s.subject).map(|e| &e.kind) else {
        return Vec::new();
    };
    futures::signs(named, &s.trigger, kind)
        .into_iter()
        .map(|f| json!({"future": f.future, "about": f.about}))
        .collect()
}

/// A future named for the decision's kind, as Compare lists it.
#[derive(Serialize)]
struct Named<'f> {
    #[serde(flatten)]
    future: &'f Future,
    yours: bool,
    /// The words of its early sign's trigger.
    sign_text: Option<&'f str>,
}

/// An input a future of this kind may set.
#[derive(Serialize)]
struct Settable {
    behaviour: String,
    input: String,
    /// What the behaviour does, in its pack's words.
    about: String,
    /// Its value in the pack, when it is a number.
    now: Option<f64>,
    /// Its unit, for the input the pack gives one.
    unit: Option<String>,
}

/// An event a future of this kind may put on the clock.
#[derive(Serialize)]
struct Puttable {
    event: EventType,
    about: String,
}

#[derive(Serialize)]
struct Sign {
    trigger: String,
    text: String,
}

#[derive(Serialize)]
struct Allowed {
    set: Vec<Settable>,
    inject: Vec<Puttable>,
    signs: Vec<Sign>,
}

#[derive(Serialize)]
struct View<'f> {
    kind: KindId,
    most: usize,
    changes: usize,
    named: Vec<Named<'f>>,
    allowed: Allowed,
    /// With what they found left out while it is withheld.
    rows: Vec<serde_json::Value>,
    /// Why what the runs found is not shown, as Compare holds it back: your own guess is
    /// asked first, or a person in the runs may not be predicted.
    withheld: Option<String>,
    /// Named futures not yet played beside the current comparison.
    unplayed: usize,
    /// Why none can be played now, when none can.
    held: Option<String>,
    /// Pack futures that did not load, and why.
    problems: Vec<String>,
}

/// What a future of `kind` may change: each settable input of its kind's behaviours, each
/// event its kind declares, and each trigger about it that raises a decision.
fn allowed(w: &World, templates: &[Template], kind: &KindId) -> Allowed {
    let set = w
        .schema
        .behaviours_of(kind)
        .flat_map(|b| {
            b.settable.iter().map(move |input| Settable {
                behaviour: b.behaviour.to_string(),
                input: input.to_string(),
                about: b.about.clone(),
                now: b.params.get(input.as_str()).and_then(Value::as_number),
                unit: b
                    .assumed
                    .as_ref()
                    .filter(|a| a.param == input.as_str())
                    .and_then(|_| b.params.get("unit")?.as_text().map(str::to_owned)),
            })
        })
        .collect();
    let inject = w
        .schema
        .kinds
        .get(kind)
        .map(|k| {
            k.events
                .iter()
                .map(|(event, def)| Puttable {
                    event: event.clone(),
                    about: def.about.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    let signs = templates
        .iter()
        .filter(|t| t.about == *kind && t.raises == Raises::Situation)
        .map(|t| Sign {
            trigger: t.trigger.clone(),
            text: t.text.clone(),
        })
        .collect();
    Allowed { set, inject, signs }
}

/// Why what the runs under a decision's futures found may not be shown, if so: the
/// simulation cannot choose between your options, Compare waits for your own guess (issue 257), or a run set has a person speak whom the
/// fidelity gate does not let the app predict.
fn withheld<V: Wire>(
    s: &Shared,
    a: &Advisor<'_>,
    w: &World,
    sit: &Situation,
) -> Result<Option<String>> {
    if let Some(why) = sit.cannot_choose() {
        return Ok(Some(why));
    }
    if crate::guesses::waits(s, sit)? {
        return Ok(Some(
            "Compare asks for your own guess first. What a future shows waits until then.".into(),
        ));
    }
    if let Some(found) = a.futures_closed(sit, s.now())? {
        return Ok(Some(crate::decision::runs::by_name(s, w, found)?));
    }
    let runner = Runner::new(s.db(), w)?;
    for job in sit.job.iter().chain(sit.futures.iter().map(|r| &r.job)) {
        let plan = runner.plan(job)?;
        if let Some(why) = crate::decision::runs::withheld::<V>(s, w, &plan, job)? {
            return Ok(Some(why));
        }
    }
    Ok(None)
}

fn shown<V: Wire>(s: &Shared, id: &str) -> Result<serde_json::Value> {
    let db = s.db();
    if !situations::present(db)? {
        return Err(Error::NotFound(id.to_owned()).into());
    }
    let w = wire::world(db).map_err(|e| anyhow!(e))?;
    let (named, templates, problems) = named(s)?;
    let now = s.now();
    let a = Advisor::new(db, &w, Vec::new())?;
    let sit = a.situation(id)?;
    let Some(kind) = w.entities.get(&sit.subject).map(|e| e.kind.clone()) else {
        return Err(anyhow!("{} is not in the world", sit.subject));
    };
    let mine = futures::of_kind(&named, &kind);
    let hidden = withheld::<V>(s, &a, &w, &sit)?;
    let rows = a
        .future_rows(&sit, now)?
        .into_iter()
        .map(|row| {
            let mut row = json!(row);
            if hidden.is_some()
                && let Some(row) = row.as_object_mut()
            {
                for found in ["says", "shares", "order"] {
                    row.remove(found);
                }
            }
            row
        })
        .collect();
    let unplayed = match &sit.job {
        Some(job) => mine
            .iter()
            .filter(|f| !sit.futures.iter().any(|r| r.of == *job && r.future == ***f))
            .count(),
        None => 0,
    };
    let view = View {
        named: mine
            .iter()
            .map(|f| Named {
                future: f,
                yours: f.yours(),
                sign_text: f.sign.as_ref().and_then(|sign| {
                    templates
                        .iter()
                        .find(|t| t.trigger == *sign)
                        .map(|t| t.text.as_str())
                }),
            })
            .collect(),
        allowed: allowed(&w, &templates, &kind),
        kind,
        most: futures::PER_KIND,
        changes: futures::CHANGES,
        rows,
        withheld: hidden,
        unplayed,
        held: a.futures_held(&sit, now)?,
        problems,
    };
    Ok(json!(view))
}

fn status(e: &anyhow::Error) -> StatusCode {
    match e.downcast_ref::<Error>() {
        Some(Error::NotFound(_)) => StatusCode::NOT_FOUND,
        Some(Error::Refused(_)) => StatusCode::CONFLICT,
        Some(Error::Store(_)) => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    }
}

async fn answer(
    s: Shared,
    f: impl FnOnce(&Shared) -> Result<serde_json::Value> + Send + 'static,
) -> Response {
    let (code, body) = match tokio::task::spawn_blocking(move || f(&s)).await {
        Ok(Ok(body)) => (StatusCode::OK, body),
        Ok(Err(e)) => (status(&e), json!({"error": format!("{e:#}")})),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": "the futures could not be read"}),
        ),
    };
    (code, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

async fn body<T: serde::de::DeserializeOwned>(request: Request) -> Result<T, Response> {
    let bytes = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|e| {
            (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        })?;
    let bytes: &[u8] = if bytes.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        &bytes
    };
    serde_json::from_slice(bytes).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("the body: {e}")})),
        )
            .into_response()
    })
}

/// `GET /view/compare/{id}/futures`.
async fn view<V: Wire>(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    answer(s, move |s| shown::<V>(s, &id)).await
}

/// `POST /futures`.
async fn name(State(s): State<Shared>, request: Request) -> Response {
    let draft: Draft = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    answer(s, move |s| {
        let w = wire::world(s.db()).map_err(|e| anyhow!(e))?;
        let packs = wire::packs(s.root()).map_err(|e| anyhow!(e))?;
        let (templates, _) = triggers::load(&packs);
        let (found, _) = futures::load(&packs, &templates);
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let f = futures::name(s.db(), &w.schema, &templates, &found, draft, s.now())?;
        s.events().publish("futures", json!({"future": f.future}));
        Ok(json!({"future": f}))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveBody {
    future: String,
}

/// `POST /futures/remove`.
async fn remove(State(s): State<Shared>, request: Request) -> Response {
    let b: RemoveBody = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    answer(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        futures::remove(s.db(), &b.future, s.now())?;
        s.events().publish("futures", json!({"removed": b.future}));
        Ok(json!({"ok": true}))
    })
    .await
}

/// `POST /situations/{id}/futures`.
async fn run(State(s): State<Shared>, Path(id): Path<String>, request: Request) -> Response {
    if let Err(r) = body::<serde_json::Map<String, serde_json::Value>>(request).await {
        return r;
    }
    answer(s, move |s| {
        let w = wire::world(s.db()).map_err(|e| anyhow!(e))?;
        let (named, _, _) = named(s)?;
        let made = {
            let lock = crate::situations::writing(s.root());
            let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
            let a = Advisor::new(s.db(), &w, Vec::new())?;
            a.run_futures(&id, &named, s.now())?.1
        };
        play(s, made.clone());
        Ok(json!({"jobs": made}))
    })
    .await
}

/// Play the run sets on one worker thread, one after another, each claimed so no other
/// worker plays it at the same time.
fn play(s: &Shared, jobs: Vec<String>) {
    if jobs.is_empty() {
        return;
    }
    let s = s.clone();
    std::thread::spawn(move || {
        for job in jobs {
            let Some(_claim) = Working::claim(s.root().to_path_buf(), &job) else {
                continue;
            };
            let played = wire::world(s.db()).and_then(|world| {
                Runner::new(s.db(), &world)
                    .and_then(|r| r.work(&job, || s.now()))
                    .map_err(|e| e.to_string())
            });
            let state = match played {
                Ok(_) => "played".to_owned(),
                Err(e) => format!("error: {e}"),
            };
            s.events()
                .publish("simulate", json!({"job": job, "state": state}));
        }
    });
}
