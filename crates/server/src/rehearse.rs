//! The routes `rehearsal rehearse` and the Rehearse screen call (package 4.3): practise
//! the conversation with one person, one turn at a time.
//!
//! - `POST /rehearse`: `{"person": "<entity>", "draft": "…", "situation": "<id>",
//!   "choice": "<choice template>", "channel": "message" | "email", "ask": "<item>"}`.
//!   Syncs first when the last sync is over 30 minutes old (Build 9), starts a rehearsal
//!   and plays the first turn when a draft is given. With `ask`, the rehearsal answers
//!   that ask you owe the person (issue #270).
//! - `GET /rehearse/{id}`: the rehearsal as it stands, every turn checked against the gate
//!   now. `GET /rehearse/{id}/turns/{n}`: one saved turn, by its direct link.
//! - `POST /rehearse/{id}/turn`: `{"draft": "…", "channel": …}`, the next turn.
//! - `POST /rehearse/{id}/live`: the same turn for the browser, with a private
//!   JSON-lines response. A checked first reply can precede completion.
//! - `POST /rehearse/{id}/fork`: `{"from": n, "draft": "…"}`, a new rehearsal holding the
//!   turns up to `n`, replayed from the cache, then your draft.
//! - `POST /rehearse/{id}/vary`: `{"variation": "date_range" | "plan_first" | "email" |
//!   "brief_first", "turn": n}`, the draft rewritten; nothing is recorded.
//! - `POST /rehearse/{id}/resample`: `{"turn": n}`, "Re-run 20 samples": 409 unless the
//!   gate on the person is a current pass.
//! - `POST /rehearse/ask`: `{"person": "<entity>", "question": "…"}`, the "Ask about"
//!   tab: the question answered from the person's card and the records behind it, with
//!   the rows it used, the same with the gate open or closed. Syncs first like a start.
//! - `POST /rehearse/draft`: `{"situation": "<id>", "choice": "<choice template>",
//!   "channel": …}`, a first draft for a situation's choice that sends them a message or
//!   asks them (issue #132): a suggestion answering the ask in the record the situation
//!   cites, with what it assumed, written through the gateway `V::writer` gives. It
//!   commits nothing and sends nothing. The terminal gets the page's link alone for a
//!   folder whose records may only reach a local model, as for a turn.
//!
//! The guidance you accepted that applies (issue 337) comes with a turn, a first draft and
//! an answer to a question, under `guidance`: the points it used, each with where the
//! guide says it, and what they disagree with. When nothing applies the key is left out.
//! No simulated reply is given any of it.
//!
//! The fidelity gate is asked before anything is sampled and again before anything is
//! returned (Build 1): the payload is the same for the page, the command and a tool. A
//! request from the terminal says so with `"door": "terminal"` in its body, or
//! `?door=terminal` on a `GET`: for a person limited to a local model it is answered with
//! the page's link alone, and nothing is played or read (Build 10).
//!
//! "I'm taking this" and the if-then plan are 4.2's: the command sends them to
//! `POST /situations/{id}/take` and `/plan`. Nothing here sends anything to anyone.

use advisor::rehearse::{Advice, Channel, Error, Rehearse, Start, Variation};
pub use advisor::rehearse::{Unwired, Wire};
use advisor::situations::Advisor;
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use ingest::job::{self as sync_job, Wire as SyncWire};
use kernel::nouns::{ChoiceTemplateId, EntityId};
use serde::Deserialize;
use serde_json::json;

use crate::decision::guidance;
use crate::simulate::{SYNC_AFTER, last_sync};
use crate::{Route, RouteModule, Shared, settings, wire};

/// The largest body the routes read: a draft is at most 16 KiB.
const BODY_LIMIT: usize = 20 << 10;

/// The routes, with what `W` wires into the sync that runs first and what `V` wires in
/// for persona replies.
pub fn routes<W: SyncWire + 'static, V: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "rehearse",
        routes: vec![
            Route::post("/rehearse", start::<W, V>),
            Route::post("/rehearse/ask", ask::<W, V>),
            Route::post("/rehearse/draft", draft::<V>),
            Route::get("/rehearse/{id}", show::<V>),
            Route::get("/rehearse/{id}/turns/{n}", saved::<V>),
            Route::post("/rehearse/{id}/turn", turn::<V>),
            Route::post("/rehearse/{id}/live", live::<V>),
            Route::post("/rehearse/{id}/fork", fork::<V>),
            Route::post("/rehearse/{id}/vary", vary::<V>),
            Route::post("/rehearse/{id}/resample", resample::<V>),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(json!({ "error": why.into() }))).into_response()
}

fn internal(why: impl Into<String>) -> Response {
    refused(StatusCode::INTERNAL_SERVER_ERROR, why)
}

fn error(e: Error) -> Response {
    match e {
        Error::Invalid(why) => refused(StatusCode::BAD_REQUEST, why),
        Error::NotFound(_) => refused(StatusCode::NOT_FOUND, e.to_string()),
        Error::Refused(why) => refused(StatusCode::CONFLICT, why),
        Error::Store(_) => internal(e.to_string()),
    }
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

async fn body<T: serde::de::DeserializeOwned>(request: Request) -> Result<T, Response> {
    let bytes = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|e| refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()))?;
    let bytes: &[u8] = if bytes.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        &bytes
    };
    serde_json::from_slice(bytes)
        .map_err(|e| refused(StatusCode::BAD_REQUEST, format!("the body: {e}")))
}

/// Which door a request came by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Door {
    #[default]
    Page,
    Terminal,
}

pub(crate) fn door_of(uri: &Uri) -> Door {
    let terminal = uri
        .query()
        .is_some_and(|q| q.split('&').any(|kv| kv == "door=terminal"));
    if terminal { Door::Terminal } else { Door::Page }
}

/// The Rehearse screen's link for a person.
fn link(shared: &Shared, person: &EntityId) -> String {
    format!("http://127.0.0.1:{}/chat/{person}", shared.info().port)
}

/// Whether what is known about a person may only reach a local model, so the terminal
/// gets the page's link and no text. Settled conservatively, before anything about the
/// person is read: unless the settings can be read, every source is enabled and none is
/// marked sensitive, and no source, nor the default or work endpoint, names the local
/// model, the person is treated as local-only. Package 3.4's Entity card decides it per
/// source the person's records came from; this is never looser than that.
pub(crate) fn local_only(shared: &Shared) -> Result<bool, Response> {
    let Ok(settings) = settings::read(shared.root()) else {
        return Ok(true);
    };
    let scopes = privacy::Book::stored(shared.db()).map_err(|e| internal(e.0))?;
    if scopes.iter().any(|s| s.marks.sensitive || !s.enabled) {
        return Ok(true);
    }
    let local = |v: &String| v.trim().eq_ignore_ascii_case("local");
    let named = |key: &str| settings.endpoints.get(key);
    Ok(settings.endpoints.values().any(local)
        || named("default").is_none_or(local)
        || named("work").is_none_or(local))
}

/// The answer to the terminal for a local-only person: the link, and nothing else.
fn link_only(shared: &Shared, person: &EntityId) -> Response {
    Json(json!({ "local_only": true, "link": link(shared, person) })).into_response()
}

/// Run `f` on rehearsals over this data folder, with what `V` wires in.
fn rehearse<V: Wire, T: serde::Serialize>(
    shared: &Shared,
    f: impl FnOnce(&Rehearse<'_>) -> Result<T, Error>,
) -> Result<serde_json::Value, Response> {
    let db = shared.db();
    let world = wire::world(db).map_err(internal)?;
    let voice = V::voice(db);
    let r = Rehearse::open(db, &world, voice.as_deref()).map_err(error)?;
    let shown = f(&r).map_err(error)?;
    serde_json::to_value(shown).map_err(|e| internal(e.to_string()))
}

fn with_rehearse<V: Wire, T: serde::Serialize>(
    shared: &Shared,
    f: impl FnOnce(&Rehearse<'_>) -> Result<T, Error>,
) -> Result<Response, Response> {
    rehearse::<V, T>(shared, f).map(|v| Json(v).into_response())
}

/// A rehearsal as the doors get it, with what the guidance you accepted says of its last
/// draft.
fn guided<V: Wire, T: serde::Serialize>(
    shared: &Shared,
    f: impl FnOnce(&Rehearse<'_>) -> Result<T, Error>,
) -> Result<serde_json::Value, Response> {
    let mut shown = rehearse::<V, T>(shared, f)?;
    let world = wire::world(shared.db()).map_err(internal)?;
    let person = EntityId::new(shown["person"].as_str().unwrap_or_default());
    let choice = shown["choice"].as_str().map(ChoiceTemplateId::new);
    let turns = shown["turns"].as_array().map_or(&[][..], Vec::as_slice);
    let found = guidance::on_rehearsal(
        shared,
        &world,
        &person,
        shown["situation"].as_str(),
        choice.as_ref(),
        turns,
    )
    .map_err(|e| internal(e.to_string()))?;
    if let Some(found) = found {
        shown["guidance"] = found;
    }
    Ok(shown)
}

/// For the terminal, the link alone when the rehearsal's person is local-only.
fn terminal_gate(shared: &Shared, door: Door, id: &str) -> Result<Option<Response>, Response> {
    if door != Door::Terminal || !local_only(shared)? {
        return Ok(None);
    }
    let db = shared.db();
    let world = wire::world(db).map_err(internal)?;
    let r = Rehearse::open(db, &world, None).map_err(error)?;
    let person = r.rehearsal(id).map_err(error)?.person;
    Ok(Some(link_only(shared, &person)))
}

/// Sync first when the last sync is over 30 minutes old.
fn sync_if_stale<W: SyncWire>(shared: &Shared) -> Result<bool, Response> {
    let now = shared.now();
    let last = last_sync(shared.db()).map_err(internal)?;
    if last.is_some_and(|t| now.0 - t.0 <= SYNC_AFTER) {
        return Ok(false);
    }
    let report = sync_job::run::<W>(shared.db(), now).map_err(|e| internal(e.to_string()))?;
    shared.events().publish(
        "sync",
        json!({
            "sources": report.sources,
            "busy": report.busy,
            "off": report.off,
            "failed": report.failed.iter().map(|(s, _)| s).collect::<Vec<_>>(),
        }),
    );
    Ok(true)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Begin {
    person: EntityId,
    #[serde(default)]
    situation: Option<String>,
    #[serde(default)]
    choice: Option<ChoiceTemplateId>,
    #[serde(default)]
    channel: Channel,
    #[serde(default)]
    draft: Option<String>,
    #[serde(default)]
    ask: Option<String>,
    #[serde(default)]
    door: Door,
}

/// `POST /rehearse`.
async fn start<W: SyncWire + 'static, V: Wire + 'static>(
    State(shared): State<Shared>,
    request: Request,
) -> Response {
    let asked: Begin = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let synced = sync_if_stale::<W>(shared)?;
        if asked.door == Door::Terminal && local_only(shared)? {
            return Ok(link_only(shared, &asked.person));
        }
        let start = Start {
            person: asked.person,
            situation: asked.situation,
            choice: asked.choice,
            channel: asked.channel,
            draft: asked.draft,
            ask: asked.ask,
        };
        let now = shared.now();
        let mut shown = guided::<V, _>(shared, |r| r.start(&start, now))?;
        shown["synced"] = json!(synced);
        Ok(Json(shown).into_response())
    })
    .await
}

/// `GET /rehearse/{id}`.
async fn show<V: Wire + 'static>(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    uri: Uri,
) -> Response {
    let door = door_of(&uri);
    blocking(shared, move |shared| {
        if let Some(link) = terminal_gate(shared, door, &id)? {
            return Ok(link);
        }
        let now = shared.now();
        guided::<V, _>(shared, |r| r.show(&id, now)).map(|v| Json(v).into_response())
    })
    .await
}

/// `GET /rehearse/{id}/turns/{n}`.
async fn saved<V: Wire + 'static>(
    State(shared): State<Shared>,
    Path((id, n)): Path<(String, u32)>,
    uri: Uri,
) -> Response {
    let door = door_of(&uri);
    blocking(shared, move |shared| {
        if let Some(link) = terminal_gate(shared, door, &id)? {
            return Ok(link);
        }
        let now = shared.now();
        with_rehearse::<V, _>(shared, |r| r.saved_turn(&id, n, now))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Next {
    draft: String,
    #[serde(default)]
    channel: Option<Channel>,
    #[serde(default)]
    door: Door,
}

/// `POST /rehearse/{id}/turn`.
async fn turn<V: Wire + 'static>(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let asked: Next = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        if let Some(link) = terminal_gate(shared, asked.door, &id)? {
            return Ok(link);
        }
        let now = shared.now();
        guided::<V, _>(shared, |r| r.turn(&id, &asked.draft, asked.channel, now))
            .map(|v| Json(v).into_response())
    })
    .await
}

/// Never broadcast a reply over the folder's shared event stream. The browser
/// reads the saved turn through its ordinary gated view when the draw finishes.
async fn live<V: Wire + 'static>(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let asked: Next = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if asked.door != Door::Page {
        return refused(
            StatusCode::BAD_REQUEST,
            "Use the turn endpoint from a terminal",
        );
    }
    let (tx, rx) = tokio::sync::mpsc::channel::<String>(2);
    tokio::task::spawn_blocking(move || {
        let write = |data: serde_json::Value| {
            let _ = tx.try_send(format!("{data}\n"));
        };
        let run = || -> Result<(), String> {
            let db = shared.db();
            let world = wire::world(db)?;
            let voice = V::voice(db);
            let preview = |reply: &advisor::rehearse::SampleShown| {
                // A local model can be disabled or replaced during the call.
                let setup = voice.as_ref().and_then(|v| v.setup());
                if setup.is_some() && V::voice(db).and_then(|v| v.setup()) == setup {
                    write(json!({"reply":reply, "samples":advisor::rehearse::SAMPLES}));
                }
            };
            Rehearse::open(db, &world, voice.as_deref())
                .and_then(|r| {
                    r.with_preview(&preview)
                        .turn(&id, &asked.draft, asked.channel, shared.now())
                })
                .map_err(|e| e.to_string())?;
            Ok(())
        };
        match run() {
            Ok(()) => write(json!({"done":true})),
            Err(error) => write(json!({"error":error})),
        }
    });
    let lines = futures_util::stream::unfold(rx, |mut rx| async move {
        let line = rx.recv().await?;
        Some((Ok::<_, std::convert::Infallible>(line), rx))
    });
    (
        [
            ("content-type", "application/x-ndjson"),
            ("cache-control", "no-store"),
        ],
        axum::body::Body::from_stream(lines),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fork {
    from: u32,
    #[serde(default)]
    draft: Option<String>,
    #[serde(default)]
    door: Door,
}

/// `POST /rehearse/{id}/fork`.
async fn fork<V: Wire + 'static>(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let asked: Fork = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        if let Some(link) = terminal_gate(shared, asked.door, &id)? {
            return Ok(link);
        }
        let now = shared.now();
        guided::<V, _>(shared, |r| {
            r.fork(&id, asked.from, asked.draft.as_deref(), now)
        })
        .map(|v| Json(v).into_response())
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Vary {
    variation: Variation,
    #[serde(default)]
    turn: Option<u32>,
    #[serde(default)]
    door: Door,
}

/// `POST /rehearse/{id}/vary`.
async fn vary<V: Wire + 'static>(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let asked: Vary = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        if let Some(link) = terminal_gate(shared, asked.door, &id)? {
            return Ok(link);
        }
        with_rehearse::<V, _>(shared, |r| r.vary(&id, asked.variation, asked.turn))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rerun {
    #[serde(default)]
    turn: Option<u32>,
    #[serde(default)]
    door: Door,
}

/// `POST /rehearse/{id}/resample`.
async fn resample<V: Wire + 'static>(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let asked: Rerun = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        if let Some(link) = terminal_gate(shared, asked.door, &id)? {
            return Ok(link);
        }
        let now = shared.now();
        with_rehearse::<V, _>(shared, |r| r.resample(&id, asked.turn, now))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    person: EntityId,
    question: String,
    #[serde(default)]
    door: Door,
}

/// `POST /rehearse/ask`.
async fn ask<W: SyncWire + 'static, V: Wire + 'static>(
    State(shared): State<Shared>,
    request: Request,
) -> Response {
    let asked: Question = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let synced = sync_if_stale::<W>(shared)?;
        if asked.door == Door::Terminal && local_only(shared)? {
            return Ok(link_only(shared, &asked.person));
        }
        let now = shared.now();
        crate::remember::for_lookup(shared.db(), now).map_err(internal)?;
        let mut answer = rehearse::<V, _>(shared, |r| r.ask(&asked.person, &asked.question, now))?;
        answer["synced"] = json!(synced);
        let db = shared.db();
        let world = wire::world(db).map_err(internal)?;
        let found = guidance::look(shared, &world, guidance::About::Person(&asked.person))
            .map_err(|e| internal(e.to_string()))?
            .bearing_on(&asked.question, &asked.person);
        if let Some(found) = guidance::shown(&found) {
            answer["guidance"] = found;
        }
        Ok(Json(answer).into_response())
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drafting {
    situation: String,
    choice: ChoiceTemplateId,
    #[serde(default)]
    channel: Channel,
    #[serde(default)]
    door: Door,
}

/// The most points one draft is asked to follow. The ones that helped more come first.
const MOST_ADVICE: usize = 12;

/// A query value, percent-encoded.
pub(crate) fn query(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `POST /rehearse/draft`.
async fn draft<V: Wire + 'static>(State(shared): State<Shared>, request: Request) -> Response {
    let asked: Drafting = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        if asked.door == Door::Terminal && local_only(shared)? {
            // The page opened on the choice, where the draft fills your draft box.
            let db = shared.db();
            let world = wire::world(db).map_err(internal)?;
            let person = Advisor::new(db, &world, Vec::new())
                .and_then(|a| a.situation(&asked.situation))
                .map_err(|e| error(e.into()))?
                .subject;
            let link = format!(
                "{}?situation={}&choice={}",
                link(shared, &person),
                query(&asked.situation),
                query(asked.choice.as_str())
            );
            return Ok(Json(json!({ "local_only": true, "link": link })).into_response());
        }
        let now = shared.now();
        let db = shared.db();
        let writer = V::writer(db);
        let world = wire::world(db).map_err(internal)?;
        let situation = Advisor::new(db, &world, Vec::new())
            .and_then(|a| a.situation(&asked.situation))
            .map_err(|e| error(e.into()))?;
        let about = guidance::About::Decision(&situation, Some(&asked.choice));
        let found = guidance::look(shared, &world, about).map_err(|e| internal(e.to_string()))?;
        let advice: Vec<Advice> = found
            .followed()
            .take(MOST_ADVICE)
            .map(|p| Advice {
                id: p.quote.id.clone(),
                text: p.quote.text.clone(),
            })
            .collect();
        let mut written = rehearse::<V, _>(shared, |r| {
            r.first_draft_with(
                writer.as_ref(),
                &asked.situation,
                &asked.choice,
                asked.channel,
                &advice,
                now,
            )
        })?;
        let used: Vec<String> = written["followed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect();
        if let Some(found) = guidance::cited(&found, &used) {
            written["guidance"] = found;
        }
        if let Some(fields) = written.as_object_mut() {
            fields.remove("followed");
        }
        Ok(Json(written).into_response())
    })
    .await
}
