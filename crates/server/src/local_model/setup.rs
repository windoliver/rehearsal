//! Issue #269: set up a local model from Sources, without writing `local-model.json` by
//! hand.
//!
//! - `GET /local-model`: what the folder's `local-model.json` allows now:
//!   `{"state":"off"}`, `{"state":"on","model","port","allow_records","evaluate_voice"}`,
//!   or `{"state":"invalid","error"}`.
//! - `GET /local-model/found?ports=11434,1234`: which of one to eight loopback ports
//!   answer `GET /v1/models` as a chat server does, each with the models it lists.
//! - `POST /local-model`: `{"model","port","allow_records","evaluate_voice"}`, held to the
//!   rules a file written by hand meets, then written to `local-model.json`.
//! - `POST /local-model/off`: removes `local-model.json`.
//!
//! Nothing here installs or starts a model server, and no prompt is sent: finding a server
//! only reads its list of models, on 127.0.0.1, with no proxy and no redirect.

use super::Config;
use axum::Json;
use axum::extract::{Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::time::Duration;

use crate::{Route, RouteModule, Shared};

const BODY_LIMIT: usize = 4 << 10;
/// The most ports one search reads.
const MOST_PORTS: usize = 8;
/// The most models listed for one server.
const MOST_MODELS: usize = 50;
/// How long one port has to answer.
const WAIT: Duration = Duration::from_millis(1500);
const FILE: &str = "local-model.json";

pub fn routes() -> RouteModule {
    RouteModule {
        name: "local-model",
        routes: vec![
            Route::get("/local-model", state),
            Route::get("/local-model/found", found),
            Route::post("/local-model", save),
            Route::post("/local-model/off", off),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(json!({ "error": why.into() }))).into_response()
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

/// The configuration as the adapter reads it.
fn shown(shared: &Shared) -> Value {
    match Config::read(shared.db()) {
        Ok(None) => json!({ "state": "off" }),
        Ok(Some(c)) => json!({
            "state": "on",
            "model": c.model,
            "port": c.port,
            "allow_records": c.allow_records,
            "evaluate_voice": c.evaluate_voice,
        }),
        Err(error) => json!({ "state": "invalid", "error": error }),
    }
}

/// `GET /local-model`.
async fn state(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| Ok(Json(shown(shared)).into_response())).await
}

/// The ports in `?ports=`: one to eight, none of them zero.
fn ports(uri: &Uri) -> Result<Vec<u16>, String> {
    let listed = uri
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("ports=")))
        .unwrap_or_default();
    let mut ports = Vec::new();
    for p in listed.split(',').filter(|p| !p.is_empty()) {
        match p.parse::<u16>() {
            Ok(n) if n > 0 => {
                if !ports.contains(&n) {
                    ports.push(n);
                }
            }
            _ => return Err(format!("{p} is not a port")),
        }
    }
    if ports.is_empty() || ports.len() > MOST_PORTS {
        return Err(format!(
            "name one to {MOST_PORTS} ports, separated by commas"
        ));
    }
    Ok(ports)
}

/// The models a chat server on this port lists, or `None` when nothing there answers as
/// one does.
fn models(http: &reqwest::blocking::Client, port: u16) -> Option<Vec<String>> {
    let reply = http
        .get(format!("http://127.0.0.1:{port}/v1/models"))
        .send()
        .ok()?;
    if !reply.status().is_success() {
        return None;
    }
    let listed: Value = reply.json().ok()?;
    let models: Vec<String> = listed["data"]
        .as_array()?
        .iter()
        .filter_map(|m| m["id"].as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 200)
        .take(MOST_MODELS)
        .map(str::to_owned)
        .collect();
    (!models.is_empty()).then_some(models)
}

/// `GET /local-model/found`.
async fn found(State(shared): State<Shared>, uri: Uri) -> Response {
    let ports = match ports(&uri) {
        Ok(p) => p,
        Err(why) => return refused(StatusCode::BAD_REQUEST, why),
    };
    blocking(shared, move |_| {
        let http = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(WAIT)
            .build()
            .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let found: Vec<Value> = std::thread::scope(|s| {
            let asked: Vec<_> = ports
                .iter()
                .map(|&port| {
                    let http = &http;
                    (port, s.spawn(move || models(http, port)))
                })
                .collect();
            asked
                .into_iter()
                .filter_map(|(port, a)| Some(json!({ "port": port, "models": a.join().ok()?? })))
                .collect()
        });
        Ok(Json(json!({ "found": found })).into_response())
    })
    .await
}

/// `POST /local-model`.
async fn save(State(shared): State<Shared>, request: Request) -> Response {
    let bytes = match axum::body::to_bytes(request.into_body(), BODY_LIMIT).await {
        Ok(b) => b,
        Err(e) => return refused(StatusCode::PAYLOAD_TOO_LARGE, e.to_string()),
    };
    let config = match serde_json::from_slice::<Config>(&bytes)
        .map_err(|_| "Give a model name, a port from 1 to 65535 and the two opt-ins".to_owned())
        .and_then(Config::checked)
    {
        Ok(c) => c,
        Err(why) => return refused(StatusCode::BAD_REQUEST, why),
    };
    blocking(shared, move |shared| {
        let root = shared.db().root();
        let text = serde_json::to_vec_pretty(&config)
            .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        // Written whole, then moved into place: a reader sees the old file or the new one.
        let draft = root.join(format!("{FILE}.new"));
        std::fs::write(&draft, text)
            .and_then(|()| std::fs::rename(&draft, root.join(FILE)))
            .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, format!("{FILE}: {e}")))?;
        Ok(Json(shown(shared)).into_response())
    })
    .await
}

/// `POST /local-model/off`.
async fn off(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        match std::fs::remove_file(shared.db().root().join(FILE)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(refused(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("{FILE}: {e}"),
                ));
            }
        }
        Ok(Json(shown(shared)).into_response())
    })
    .await
}
