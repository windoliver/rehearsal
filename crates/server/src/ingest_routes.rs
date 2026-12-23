//! The routes of package 2.1 (records in), which `rehearsal sync`, `add`, `ingest
//! --stdin` and `scope` call, and "Sync now" on the Sources screen:
//!
//! - `POST /sync`: one sync of every source the app reads by itself, then settle.
//! - `POST /ingest`: one hand-off page; returns the ids stored, in page order.
//! - `POST /add`: one file, read through an importer and stored. An importer is one of
//!   the app's, or a column mapping a pack in `packs/` ships, named as its `source`
//!   (issue 63: a pack's dated events come in through its own layout).
//! - `GET /scope`: who and what may be read, with cursors and watermarks.
//! - `POST /scope`: one change to the allow-list, the block rules or a source's marks.
//! - `POST /senders`: your word on a sender, a machine or a person, or taken back
//!   (issue #128).
//!
//! Each publishes what it did on the event stream: counts and source names, never
//! content. What a sync reads and its forecast hooks come from a [`Wire`].

use std::path::PathBuf;

use axum::Json;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use ingest::files::{AddFile, add_file};
use ingest::handoff::{Page, hand_in};
use ingest::job::{self, Wire};
use ingest::{Ingest, IngestError, Senders};
use kernel::nouns::SourceId;
use privacy::{Book, Change};
use serde::Deserialize;
use sources::files::{Format, Options};

use crate::{Route, RouteModule, Shared};

/// The largest body a route reads: a hand-off page with its attachments.
const BODY_LIMIT: usize = 64 << 20;

/// The routes, with what `W` wires in.
pub fn routes<W: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "ingest",
        routes: vec![
            Route::post("/sync", sync::<W>),
            Route::post("/ingest", ingest_page::<W>),
            Route::post("/add", add::<W>),
            Route::get("/scope", show_scope),
            Route::post("/scope", change_scope),
            Route::post("/senders", overrule_sender),
        ],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn error(e: IngestError) -> Response {
    let status = match &e {
        IngestError::Invalid(_) => StatusCode::BAD_REQUEST,
        IngestError::Refused(_) => StatusCode::CONFLICT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    refused(status, e.to_string())
}

/// Run `work` off the async thread: everything here reads and writes the database.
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

/// `POST /sync`.
async fn sync<W: Wire + 'static>(
    State(shared): State<Shared>,
    headers: axum::http::HeaderMap,
) -> Response {
    // Both Sync now buttons use this route. The guard checked the page's
    // origin and its session cookie. A CLI, MCP or automatic sync has neither.
    let attended = headers.contains_key("origin")
        && headers.contains_key("cookie")
        && !headers.contains_key("authorization");
    blocking(shared, move |shared| {
        let launches = if attended {
            crate::live::handoff::run(shared.db(), shared.now(), true)
                .map_err(|why| refused(StatusCode::INTERNAL_SERVER_ERROR, why))?
        } else {
            Vec::new()
        };
        let report = job::run::<W>(shared.db(), shared.now()).map_err(error)?;
        shared.events().publish(
            "sync",
            serde_json::json!({
                "sources": report.sources,
                "busy": report.busy,
                "off": report.off,
                "failed": report.failed.iter().map(|(s, _)| s).collect::<Vec<_>>(),
            }),
        );
        let mut data = serde_json::json!(report);
        if !launches.is_empty() {
            data["handoff"] = serde_json::json!(launches);
        }
        // The page asks your agent for these.
        if attended {
            let handed = crate::views::sources::handed_in(shared.db())
                .map_err(|why| refused(StatusCode::INTERNAL_SERVER_ERROR, why))?;
            if !handed.is_empty() {
                let names: Vec<_> = handed.iter().map(|(id, _)| id).collect();
                data["handed"] = serde_json::json!(names);
            }
        }
        Ok(Json(data).into_response())
    })
    .await
}

/// `POST /ingest`: one page, `{source, account_id, cursor?, records}`.
async fn ingest_page<W: Wire + 'static>(
    State(shared): State<Shared>,
    request: Request,
) -> Response {
    let page: Page = match body(request).await {
        Ok(page) => page,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let hooks = W::hooks(shared.db());
        let account =
            crate::live::handoff::account(shared.root(), &SourceId::new(page.source.as_str()))
                .map_err(|why| refused(StatusCode::CONFLICT, why))?;
        if account.is_some_and(|a| a != page.account_id) {
            return Err(refused(
                StatusCode::CONFLICT,
                "Use the account listed in get_scope.",
            ));
        }
        let done = hand_in(shared.db(), &page, hooks.as_ref(), shared.now()).map_err(error)?;
        let records = crate::situations::handed_in(shared, &page, &done);
        shared.events().publish(
            "ingest",
            serde_json::json!({ "source": done.source, "counts": done.counts }),
        );
        let mut receipt = serde_json::json!(done);
        if records > 0 {
            receipt["pass"] = serde_json::json!({
                "records": records, "model_reads": "next_scheduled_run"
            });
        }
        Ok(Json(receipt).into_response())
    })
    .await
}

/// What `POST /add` reads.
#[derive(Debug, Deserialize)]
struct AddBody {
    path: PathBuf,
    /// The importer: mbox, takeout, pst, whatsapp, telegram, calendar, ofx, qfx,
    /// beancount, hledger, pdf or agent-session.
    format: String,
    source: String,
    #[serde(default)]
    me: Vec<String>,
    #[serde(default)]
    zone: Option<String>,
    #[serde(default)]
    account: Option<String>,
    #[serde(default)]
    day_first: Option<bool>,
}

/// The importer a name asks for.
pub fn format(name: &str) -> Option<Format> {
    Some(match name {
        "mbox" => Format::Mbox,
        "takeout" => Format::Takeout,
        "pst" => Format::Pst,
        "whatsapp" => Format::WhatsApp,
        "telegram" => Format::Telegram,
        "calendar" | "ics" => Format::Calendar,
        "ofx" => Format::Ofx,
        "qfx" => Format::Qfx,
        "beancount" => Format::Beancount,
        "hledger" | "ledger" => Format::Hledger,
        "pdf" => Format::Pdf,
        "agent-session" => Format::AgentSession,
        _ => return None,
    })
}

/// The column mapping named `name` among those the packs in `packs/` ship, checked
/// against its pack. None when no pack ships one by that name.
pub fn pack_format(root: &std::path::Path, name: &str) -> Result<Option<Format>, String> {
    for pack in crate::wire::packs(root)? {
        let mappings = sources::files::table::pack_mappings(&pack)
            .map_err(|reasons| format!("pack {}: {}", pack.manifest.pack, reasons.join("; ")))?;
        if let Some(m) = mappings.into_iter().find(|m| m.source == name) {
            return Ok(Some(Format::Table(Box::new(m))));
        }
    }
    Ok(None)
}

/// `POST /add`.
async fn add<W: Wire + 'static>(State(shared): State<Shared>, request: Request) -> Response {
    let asked: AddBody = match body(request).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let format = match format(&asked.format) {
            Some(f) => f,
            None => pack_format(shared.db().root(), &asked.format)
                .map_err(|why| refused(StatusCode::CONFLICT, why))?
                .ok_or_else(|| {
                    refused(
                        StatusCode::BAD_REQUEST,
                        format!("there is no importer `{}`", asked.format),
                    )
                })?,
        };
        let add = AddFile {
            path: asked.path,
            format,
            options: Options {
                me: asked.me,
                zone: asked.zone,
                account: asked.account,
                day_first: asked.day_first,
            },
            source: SourceId::new(asked.source),
        };
        let hooks = W::hooks(shared.db());
        let added = add_file(shared.db(), &add, hooks.as_ref(), shared.now()).map_err(error)?;
        shared.events().publish(
            "add",
            serde_json::json!({ "source": add.source, "counts": added.counts }),
        );
        Ok(Json(serde_json::json!({
            "source": add.source,
            "source_added": added.source_added,
            "receipt": added.receipt.to_string(),
            "read": added.receipt.read,
            "skipped": added.receipt.skipped.len(),
            "sha256": added.receipt.sha256,
            "counts": added.counts,
        }))
        .into_response())
    })
    .await
}

/// One source as `GET /scope` shows it.
fn shown(shared: &Shared, scope: privacy::SourceScope) -> Result<serde_json::Value, Response> {
    let ingest = Ingest::open(shared.db()).map_err(error)?;
    let cursor = ingest.cursor(&scope.source).map_err(error)?;
    let mut json = serde_json::to_value(&scope).expect("a scope is JSON");
    match crate::live::handoff::account(shared.root(), &scope.source) {
        Ok(Some(id)) => json["account_id"] = id.into(),
        Err(_) => json["direct"] = true.into(),
        Ok(None) => {}
    }
    json["allow"] = scope.allow.iter().map(ToString::to_string).collect();
    json["block"] = scope.block.iter().map(ToString::to_string).collect();
    json["added_at"] = scope.added_at.to_string().into();
    json["cursor"] = cursor.position.into();
    json["watermark"] = if cursor.watermark == kernel::nouns::Time::EARLIEST {
        serde_json::Value::Null
    } else {
        cursor.watermark.to_string().into()
    };
    Ok(json)
}

/// `GET /scope`.
async fn show_scope(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        let book =
            Book::open(shared.db()).map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.0))?;
        let list = book
            .list()
            .map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.0))?;
        let sources = list
            .into_iter()
            .map(|s| shown(shared, s))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Json(serde_json::json!({ "sources": sources })).into_response())
    })
    .await
}

/// `POST /scope`: one change, `{"action": …, "source": …}`.
async fn change_scope(State(shared): State<Shared>, request: Request) -> Response {
    let change: Change = match body(request).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let book =
            Book::open(shared.db()).map_err(|e| refused(StatusCode::INTERNAL_SERVER_ERROR, e.0))?;
        let scope = book
            .apply(&change, shared.now())
            .map_err(|e| refused(StatusCode::BAD_REQUEST, e.0))?;
        shared
            .events()
            .publish("scope", serde_json::json!({ "source": scope.source }));
        Ok(Json(shown(shared, scope)?).into_response())
    })
    .await
}

/// How you say a sender's records are read.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReadAs {
    /// A machine: every record from it is read as automated.
    Automated,
    /// A person: none is.
    Person,
    /// As ingest marked each record: your word taken back.
    Detected,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Overrule {
    sender: String,
    #[serde(rename = "as")]
    read_as: ReadAs,
}

/// `POST /senders`: `{"sender": "…", "as": "automated" | "person" | "detected"}`.
async fn overrule_sender(State(shared): State<Shared>, request: Request) -> Response {
    let o: Overrule = match body(request).await {
        Ok(o) => o,
        Err(r) => return r,
    };
    blocking(shared, move |shared| {
        let (word, line) = match o.read_as {
            ReadAs::Automated => (Some(true), "is read as automated"),
            ReadAs::Person => (Some(false), "is read as a person"),
            ReadAs::Detected => (None, "is read as its records were marked"),
        };
        Senders::open(shared.db())
            .and_then(|s| s.overrule(&o.sender, word, shared.now()))
            .map_err(error)?;
        // Which sender is not said: an event carries counts and names of sources only.
        shared.events().publish("scope", serde_json::json!({}));
        let sender = sources::files::envelope::handle(&o.sender);
        Ok(Json(serde_json::json!({ "line": format!("{sender} {line}.") })).into_response())
    })
    .await
}
