//! The inbox's routes (package 6.2, sentences 7 to 11). Every way in ends here:
//!
//! - `POST /inbox/file?name=<file>[&way=drop|mcp]`: the body is the file. The Sources
//!   screen's drop and the MCP tool's data.
//! - `POST /inbox/add`: `{"path": …}`, `{"link": …}` or `{"text": …}`, with `"way"`
//!   `add` (the default) or `mcp`. `rehearsal add` and the MCP tool's link and text. A
//!   link must be public; it is read once.
//! - `GET /inbox`: every item and its receipt, a meeting's speakers and the names its
//!   invite suggests, and the consent note.
//! - `POST /inbox/{id}/confirm` (`{}` or `{"route": …}`), `/discard`, `/audio`
//!   (`{"keep": true|false}`) and `/speaker` (`{"speaker": 2, "entity": "…"}`).
//!
//! A recording handed in on a request is only queued, and the request answers at once;
//! it is transcribed on a thread of its own, one at a time, and an `inbox` event tells
//! the screens when it is filed. The job `inbox` sweeps the data folder's `inbox/` in the
//! sync stage. Nothing here sends anything: a link is read, never posted to.

use std::path::PathBuf;

use axum::Json;
use axum::body::to_bytes;
use axum::extract::{Path, Request, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use ingest::inbox::{
    Arrival, By, CONSENT, Deps, Hold, Inbox, Item, Namer, NoModel, Place, Route,
    State as ItemState, Way,
};
use ingest::{Hooks, IngestError};
use kernel::nouns::{EntityId, Time};
use serde::Deserialize;
use serde_json::{Value, json};
use sources::files::audio::{self, Speech};
use sources::live::{Http, Request as Fetch, Transport, link};
use store::Db;

use crate::{Route as HttpRoute, RouteModule, Shared};

/// The largest file the inbox takes through the browser or the MCP tool. A larger one
/// goes in through `rehearsal add` or the data folder's `inbox/`.
const FILE_LIMIT: usize = 1 << 30;

/// The largest JSON body an answer route reads.
const BODY_LIMIT: usize = 1 << 20;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "inbox",
        routes: vec![
            HttpRoute::get("/inbox", list),
            HttpRoute::post("/inbox/file", file),
            HttpRoute::post("/inbox/add", add),
            HttpRoute::post("/inbox/{id}/confirm", confirm),
            HttpRoute::post("/inbox/{id}/discard", discard),
            HttpRoute::post("/inbox/{id}/audio", keep_audio),
            HttpRoute::post("/inbox/{id}/speaker", speaker),
        ],
    }
}

// ---------------------------------------------------------------------------
// What filing is wired to

/// The app's parts: the sync's forecast hooks, no model to name a route until a gateway
/// is set up, the speech engine over the data folder's models, and the method library.
pub struct Live;

impl ingest::inbox::sweep::Wire for Live {
    fn hooks(db: &Db) -> Box<dyn Hooks + '_> {
        <crate::live::Live as ingest::job::Wire>::hooks(db)
    }

    fn namer(_: &Db) -> Box<dyn Namer + '_> {
        Box::new(NoModel)
    }

    fn speech(db: &Db) -> Box<dyn Speech> {
        Box::new(audio::Local::new(audio::models_dir(db.root())))
    }

    fn place(_: &Db) -> Box<dyn Place + '_> {
        Box::new(Library)
    }
}

/// A method or background becomes draft method statements, each tied to its passage.
/// Reference data and definitions are kept for the steps that draft from them.
pub struct Library;

impl Place for Library {
    /// The library keeps the text of a guide.
    fn keeps(&self, route: Route) -> bool {
        route == Route::Method
    }

    fn place(
        &self,
        db: &Db,
        item: &Item,
        text: &str,
        route: Route,
        now: Time,
    ) -> Result<String, String> {
        if route != Route::Method {
            return Hold.place(db, item, text, route, now);
        }
        if text.trim().is_empty() {
            return Err("there is no text in it to draft method statements from".into());
        }
        let source = intake::methods::Source {
            name: item.name.clone(),
            origin: intake::methods::Origin::Given,
            text: text.into(),
        };
        let drafts = intake::methods::Library::new(db, now)
            .draft(source)
            .map_err(|e| format!("{e:#}"))?;
        Ok(format!(
            "{} draft method statements, each tied to its passage; none is used until you accept it",
            drafts.len()
        ))
    }
}

fn with_deps<T>(db: &Db, work: impl FnOnce(&Inbox<'_>, &Deps<'_>) -> T) -> Result<T, IngestError> {
    use ingest::inbox::sweep::Wire;
    let inbox = Inbox::open(db)?;
    let (hooks, namer, place) = (Live::hooks(db), Live::namer(db), Live::place(db));
    let speech = Queue(audio::Local::new(audio::models_dir(db.root())));
    let deps = Deps {
        hooks: hooks.as_ref(),
        namer: namer.as_ref(),
        speech: &speech,
        place: place.as_ref(),
    };
    Ok(work(&inbox, &deps))
}

/// On a request a recording is only queued, so the request answers at once; it is
/// transcribed away from it ([`transcribe_later`]).
struct Queue(audio::Local);

impl Speech for Queue {
    fn transcribe(&self, _: &[u8], _: &str) -> Result<audio::Transcript, audio::NotTranscribed> {
        self.0.ready()?;
        Err(audio::NotTranscribed::Queued)
    }
}

/// Transcribe the recordings waiting in the inbox, on a thread of their own, and tell
/// the screens when they are filed. The inbox runs one transcription at a time, so a
/// sweep at the same moment waits rather than doing the work twice.
fn transcribe_later(shared: Shared) {
    std::thread::spawn(move || {
        let done = (|| {
            use ingest::inbox::sweep::Wire;
            let db = shared.db();
            let inbox = Inbox::open(db)?;
            let (hooks, namer, place) = (Live::hooks(db), Live::namer(db), Live::place(db));
            let speech = Live::speech(db);
            let deps = Deps {
                hooks: hooks.as_ref(),
                namer: namer.as_ref(),
                speech: speech.as_ref(),
                place: place.as_ref(),
            };
            inbox.retry(&deps, shared.now())
        })();
        if let Err(e) = done {
            // The item stays waiting; the next sweep tries it again.
            eprintln!("inbox: a recording was not transcribed: {e}");
        }
        shared.events().publish("inbox", json!({}));
    });
}

// ---------------------------------------------------------------------------
// Answers

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(json!({ "error": why.into() }))).into_response()
}

fn error(e: IngestError) -> Response {
    match e {
        IngestError::Refused(why) | IngestError::Invalid(why) => {
            refused(StatusCode::BAD_REQUEST, why)
        }
        other => refused(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
    }
}

async fn blocking(
    shared: Shared,
    work: impl FnOnce(&Shared) -> Result<Value, Response> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || {
        let answer = work(&shared)?;
        shared.events().publish("inbox", json!({}));
        Ok(answer)
    })
    .await
    {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(r)) => r,
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

/// An item as the Sources screen and `rehearsal add` show it: its receipt, and for a
/// meeting its speakers and the names its invite suggests.
fn shown(inbox: &Inbox<'_>, item: &Item) -> Value {
    let mut v = json!(item);
    v["receipt"] = json!(item.to_string());
    v["screen_receipt"] = json!(match filed(item) {
        Some(detail) => {
            let name = if item.name == "pasted text" {
                "Pasted text"
            } else {
                &item.name
            };
            format!("{name}, {detail}")
        }
        None => item.to_string(),
    });
    if item.meeting.is_some() {
        v["speakers"] = json!(inbox.speakers(&item.id).unwrap_or_default());
        v["suggestions"] = json!(inbox.suggestions(&item.id).unwrap_or_default());
    }
    v
}

fn take(s: &Shared, arrival: Arrival) -> Result<Value, Response> {
    let db = s.db();
    let now = s.now();
    let (shown, queued) = with_deps(db, |inbox, deps| {
        let item = inbox.take(arrival, deps, now)?;
        let queued = item.state == ItemState::Waiting
            && audio::Local::new(audio::models_dir(db.root()))
                .ready()
                .is_ok();
        Ok((shown(inbox, &item), queued))
    })
    .and_then(|r| r)
    .map_err(error)?;
    if queued {
        transcribe_later(s.clone());
    }
    Ok(shown)
}

// ---------------------------------------------------------------------------
// Ways in

/// One query value, percent-decoded.
fn query(uri: &Uri, key: &str) -> Option<String> {
    uri.query()?.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        (k == key).then(|| decode(v)).flatten()
    })
}

fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn way_of(text: Option<&str>, default: Way) -> Result<Way, Response> {
    match text {
        None | Some("") => Ok(default),
        Some("drop") => Ok(Way::Drop),
        Some("add") => Ok(Way::Add),
        Some("mcp") => Ok(Way::Mcp),
        Some(_) => Err(refused(StatusCode::BAD_REQUEST, "way is drop, add or mcp")),
    }
}

/// `POST /inbox/file?name=<file>[&way=drop|mcp]`.
async fn file(State(shared): State<Shared>, uri: Uri, request: Request) -> Response {
    let Some(name) = query(&uri, "name").and_then(|n| crate::screens::kept_name(&n)) else {
        return refused(
            StatusCode::BAD_REQUEST,
            "the file needs a plain name: letters, digits, spaces and .-_()",
        );
    };
    let way = match way_of(query(&uri, "way").as_deref(), Way::Drop) {
        Ok(Way::Add) => Way::Drop,
        Ok(w) => w,
        Err(r) => return r,
    };
    let Ok(bytes) = to_bytes(request.into_body(), FILE_LIMIT).await else {
        return refused(
            StatusCode::PAYLOAD_TOO_LARGE,
            "the file is larger than a drop takes: add it with rehearsal add, or put it in the inbox folder",
        );
    };
    blocking(shared, move |s| {
        take(
            s,
            Arrival {
                name,
                way,
                bytes: bytes.to_vec(),
                modified: None,
            },
        )
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    path: Option<PathBuf>,
    link: Option<String>,
    text: Option<String>,
    way: Option<String>,
}

/// Read a public link once: its bytes, under the link's own name.
pub fn fetch(transport: &dyn Transport, address: &str) -> Result<Vec<u8>, String> {
    let url = link::public_url(address)?;
    let response = transport.send(Fetch {
        url: url.to_string(),
        public: true,
        ..Default::default()
    })?;
    response.check()?;
    Ok(response.bytes)
}

/// `POST /inbox/add`.
async fn add(State(shared): State<Shared>, request: Request) -> Response {
    let Ok(body) = to_bytes(request.into_body(), 64 << 20).await else {
        return refused(
            StatusCode::PAYLOAD_TOO_LARGE,
            "the text is longer than 64 MiB",
        );
    };
    let add: Add = match serde_json::from_slice(&body) {
        Ok(a) => a,
        Err(e) => return refused(StatusCode::BAD_REQUEST, e.to_string()),
    };
    let way = match way_of(add.way.as_deref(), Way::Add) {
        Ok(Way::Drop) => Way::Add,
        Ok(w) => w,
        Err(r) => return r,
    };
    blocking(shared, move |s| {
        let arrival = match (add.path, add.link, add.text) {
            (Some(path), None, None) => {
                if !path.is_absolute() {
                    return Err(refused(
                        StatusCode::BAD_REQUEST,
                        "give the file's absolute path",
                    ));
                }
                let meta = path.metadata().map_err(|e| {
                    refused(StatusCode::BAD_REQUEST, format!("{}: {e}", path.display()))
                })?;
                let bytes = std::fs::read(&path).map_err(|e| {
                    refused(StatusCode::BAD_REQUEST, format!("{}: {e}", path.display()))
                })?;
                Arrival {
                    name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    way,
                    bytes,
                    modified: meta
                        .modified()
                        .ok()
                        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                        .and_then(|d| i64::try_from(d.as_secs()).ok())
                        .map(Time),
                }
            }
            (None, Some(address), None) => Arrival {
                bytes: fetch(&Http, &address)
                    .map_err(|why| refused(StatusCode::BAD_REQUEST, why))?,
                name: address,
                way,
                modified: None,
            },
            (None, None, Some(text)) if !text.trim().is_empty() => Arrival {
                name: "pasted text".into(),
                way,
                bytes: text.into_bytes(),
                modified: None,
            },
            _ => {
                return Err(refused(
                    StatusCode::BAD_REQUEST,
                    "give one file path, one link or some text",
                ));
            }
        };
        take(s, arrival)
    })
    .await
}

// ---------------------------------------------------------------------------
// The list and your answers

/// `GET /inbox`.
async fn list(State(shared): State<Shared>) -> Response {
    match tokio::task::spawn_blocking(move || {
        let inbox = Inbox::open(shared.db())?;
        let items: Vec<Value> = inbox.items()?.iter().map(|i| shown(&inbox, i)).collect();
        Ok::<_, IngestError>(json!({ "items": items, "consent": CONSENT }))
    })
    .await
    {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => error(e),
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn body<T: for<'de> Deserialize<'de>>(request: Request) -> Result<T, Response> {
    let bytes = to_bytes(request.into_body(), BODY_LIMIT)
        .await
        .map_err(|_| refused(StatusCode::PAYLOAD_TOO_LARGE, "the answer is too long"))?;
    let bytes = if bytes.is_empty() {
        &b"{}"[..]
    } else {
        &bytes[..]
    };
    serde_json::from_slice(bytes).map_err(|e| refused(StatusCode::BAD_REQUEST, e.to_string()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirm {
    route: Option<String>,
}

/// `POST /inbox/{id}/confirm`.
async fn confirm(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let answer: Confirm = match body(request).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    let route = match answer.route.as_deref().map(Route::parse) {
        None => None,
        Some(Some(r)) => Some(r),
        Some(None) => {
            return refused(
                StatusCode::BAD_REQUEST,
                "route is record, method, reference or definition",
            );
        }
    };
    blocking(shared, move |s| {
        let now = s.now();
        with_deps(s.db(), |inbox, deps| {
            inbox
                .confirm(&id, route, deps, now)
                .map(|item| shown(inbox, &item))
        })
        .and_then(|r| r)
        .map_err(error)
    })
    .await
}

/// `POST /inbox/{id}/discard`.
async fn discard(State(shared): State<Shared>, Path(id): Path<String>) -> Response {
    blocking(shared, move |s| {
        let inbox = Inbox::open(s.db()).map_err(error)?;
        let item = inbox.discard(&id, s.now()).map_err(error)?;
        Ok(shown(&inbox, &item))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keep {
    keep: bool,
}

/// `POST /inbox/{id}/audio`.
async fn keep_audio(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let Keep { keep } = match body(request).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    blocking(shared, move |s| {
        let inbox = Inbox::open(s.db()).map_err(error)?;
        let item = inbox.keep_audio(&id, keep, s.now()).map_err(error)?;
        Ok(shown(&inbox, &item))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    speaker: u32,
    entity: String,
}

/// `POST /inbox/{id}/speaker`.
async fn speaker(
    State(shared): State<Shared>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let Named { speaker, entity } = match body(request).await {
        Ok(a) => a,
        Err(r) => return r,
    };
    blocking(shared, move |s| {
        let inbox = Inbox::open(s.db()).map_err(error)?;
        inbox
            .name_speaker(&id, speaker, &EntityId::new(entity), s.now())
            .map_err(error)?;
        let item = inbox.item(&id).map_err(error)?;
        Ok(shown(&inbox, &item))
    })
    .await
}

// ---------------------------------------------------------------------------
// The Sources screen's inbox panel

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// The confirmation and the saved row describe the same outcome. Keep counts
/// and next steps, but leave the document's storage key to the CLI receipt.
fn filed(item: &Item) -> Option<String> {
    if item.state != ItemState::Filed {
        return None;
    }
    let what = match item.route? {
        Route::Record => "a record",
        Route::Method => "a method",
        Route::Reference => "reference data",
        Route::Definition => "a definition",
        Route::Unclassified => return None,
    };
    if item.route == Some(Route::Method)
        && let Some(count) = item
            .stored
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<usize>().ok())
    {
        let noun = if count == 1 {
            "statement"
        } else {
            "statements"
        };
        return Some(format!(
            "filed as {what} · {count} draft method {noun} ready for review. \
             Only accepted statements are used"
        ));
    }
    // This includes receipts already saved in older folders. Preserve the
    // explanation when an image was stored but could not be read.
    if item.stored.contains("sha256:") {
        let mut out = format!("filed as {what}");
        if item.source.as_deref() == Some("documents") {
            out.push_str(" · Saved as a document");
        }
        if let Some((_, note)) = item.stored.split_once("; ") {
            out.push_str(&format!(" · {note}"));
        }
        return Some(out);
    }
    Some(format!("filed as {what} · {}", item.stored))
}

/// One item as the Sources screen lists it: its receipt and what it waits for.
fn row(inbox: &Inbox<'_>, item: &Item) -> Value {
    use ingest::inbox::Audio;
    let route = item.route.map(Route::name).unwrap_or_default();
    let detail = match item.state {
        ItemState::Filed => sentence(&filed(item).unwrap_or_else(|| "filed".into())),
        ItemState::Proposed if item.by == Some(By::Code) => {
            "It reads like a guide. File it in Methods to draft its points for your review".into()
        }
        ItemState::Proposed => format!("Proposed: {route} · it waits for your yes"),
        _ => sentence(&item.stored),
    };
    let speakers: Vec<Value> = if item.meeting.is_some() {
        let suggestions = inbox.suggestions(&item.id).unwrap_or_default();
        inbox
            .speakers(&item.id)
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.named.is_none())
            .map(|s| {
                json!({
                    "speaker": s.speaker,
                    "label": s.label,
                    "suggestions": suggestions
                        .iter()
                        .map(|g| json!({"attendee": g.attendee, "entity": g.entity.as_str()}))
                        .collect::<Vec<_>>(),
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let (badge, tone) = match (item.state, item.audio) {
        (_, Some(Audio::Undecided)) => ("Keep the audio?".to_owned(), "warn"),
        (ItemState::Filed, _) if !speakers.is_empty() => (
            format!(
                "Name {} speaker{}",
                speakers.len(),
                if speakers.len() == 1 { "" } else { "s" }
            ),
            "warn",
        ),
        (ItemState::Filed, _) => ("Filed".to_owned(), "good"),
        (ItemState::Proposed, _) => (format!("Confirm {route}"), "neutral"),
        (ItemState::Unclassified, _) => ("Unclassified".to_owned(), "neutral"),
        (ItemState::Waiting, _) => ("Waiting".to_owned(), "warn"),
        (ItemState::Discarded, _) => ("Discarded".to_owned(), "neutral"),
        (ItemState::Expired, _) => ("Discarded after 30 days".to_owned(), "neutral"),
    };
    let mut answers = serde_json::Map::new();
    if item.state == ItemState::Proposed {
        answers.insert("confirm".into(), json!(route));
    }
    if matches!(item.state, ItemState::Proposed | ItemState::Unclassified) {
        answers.insert("place".into(), json!(true));
    }
    if item.state.open() {
        answers.insert("discard".into(), json!(true));
    }
    if item.audio == Some(Audio::Undecided) {
        answers.insert("audio".into(), json!(CONSENT));
    }
    if !speakers.is_empty() {
        answers.insert("speakers".into(), json!(speakers));
    }
    let mut v = json!({
        "id": item.id,
        "name": item.name,
        "type": item.taken,
        "detail": detail,
        "badge": {"text": badge, "tone": tone},
    });
    if !answers.is_empty() {
        v["answers"] = Value::Object(answers);
    }
    v
}

/// Every inbox item as the Sources screen lists it, newest first.
pub fn panel(db: &Db) -> Result<Vec<Value>, IngestError> {
    let inbox = Inbox::open(db)?;
    Ok(inbox.items()?.iter().map(|i| row(&inbox, i)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sources::live::Response as Fetched;

    struct Page(&'static [u8]);

    impl Transport for Page {
        fn send(&self, r: Fetch) -> Result<Fetched, String> {
            assert!(r.public, "a link is read as a public page");
            assert!(
                r.token.is_empty() && r.rpc.is_none(),
                "nothing is sent but the request"
            );
            Ok(Fetched {
                status: 200,
                bytes: self.0.to_vec(),
                content_type: "text/html".into(),
                ..Default::default()
            })
        }
    }

    #[test]
    fn a_link_is_read_once_and_only_if_it_is_public() {
        assert_eq!(
            fetch(&Page(b"<html>rates</html>"), "https://example.org/rates").unwrap(),
            b"<html>rates</html>"
        );
        for private in [
            "http://localhost:8080/x",
            "http://127.0.0.1/x",
            "http://10.0.0.2/x",
            "file:///etc/passwd",
            "https://user:pw@example.org/",
        ] {
            assert!(fetch(&Page(b""), private).is_err(), "{private}");
        }
    }

    struct Heard;

    impl Speech for Heard {
        fn transcribe(
            &self,
            _: &[u8],
            _: &str,
        ) -> Result<audio::Transcript, audio::NotTranscribed> {
            let turn = |speaker, start_ms, text: &str| audio::Turn {
                speaker,
                start_ms,
                end_ms: start_ms + 2000,
                text: text.into(),
            };
            Ok(audio::Transcript {
                turns: vec![turn(1, 0, "Morning."), turn(2, 3000, "Morning, all.")],
                duration_ms: 600_000,
            })
        }
    }

    struct Says(Route);

    impl Namer for Says {
        fn name(&self, _: &Item, _: &str) -> Option<Route> {
            Some(self.0)
        }
    }

    const INVITE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:sync@example.org\r\n\
        DTSTART:20251208T100000Z\r\nDTEND:20251208T110000Z\r\nSUMMARY:Atlas sync\r\n\
        ATTENDEE:mailto:maya@example.org\r\nATTENDEE:mailto:bob@example.net\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn m4a(made: Time) -> Vec<u8> {
        let mut b = b"\0\0\0\x20ftypM4A \0\0\0\0isomM4A \0\0\0\x6cmoov\0\0\0\x64mvhd".to_vec();
        b.extend([0, 0, 0, 0]);
        b.extend(u32::try_from(made.0 + 2_082_844_800).unwrap().to_be_bytes());
        b.extend([0u8; 64]);
        b
    }

    fn arrival(name: &str, bytes: impl Into<Vec<u8>>) -> Arrival {
        Arrival {
            name: name.into(),
            way: Way::Drop,
            bytes: bytes.into(),
            modified: None,
        }
    }

    #[test]
    fn the_sources_screen_lists_each_receipt_and_what_it_waits_for() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::create(dir.path()).unwrap();
        let inbox = Inbox::open(&db).unwrap();
        let now = Time::parse("2026-01-05T09:00:00Z").unwrap();
        let method = Says(Route::Method);
        let deps = Deps {
            hooks: &ingest::NoHooks,
            namer: &method,
            speech: &Heard,
            place: &Hold,
        };
        inbox.take(arrival("work.ics", INVITE), &deps, now).unwrap();
        let image = inbox
            .take(arrival("map.png", b"\x89PNG\r\n\x1a\n"), &deps, now)
            .unwrap();
        let message = shown(&inbox, &image);
        assert!(message["receipt"].as_str().unwrap().contains("sha256:"));
        for text in [
            message["screen_receipt"].clone(),
            row(&inbox, &image)["detail"].clone(),
        ] {
            let text = text.as_str().unwrap();
            assert!(text.contains("content was not read"), "{text}");
            assert!(!text.contains("sha256:"), "{text}");
        }
        ingest::Identities::open(&db)
            .unwrap()
            .link(
                "maya@example.org",
                &EntityId::new("person/maya"),
                &["you"],
                now,
            )
            .unwrap();
        let call = inbox
            .take(
                arrival(
                    "atlas-sync.m4a",
                    m4a(Time::parse("2025-12-08T10:00:00Z").unwrap()),
                ),
                &deps,
                now,
            )
            .unwrap();
        inbox
            .take(arrival("guide.txt", "How we run retros."), &deps, now)
            .unwrap();
        inbox
            .take(arrival("odd.bin", [0u8, 200, 1, 2]), &deps, now)
            .unwrap();

        let view = serde_json::to_value(crate::views::sources::view(&db, now).unwrap()).unwrap();
        let schema: Value = serde_json::from_str(
            &std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../web/schema/sources.schema.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let errors: Vec<String> = validator
            .iter_errors(&view)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{errors:#?}\n{view:#}");

        let items = view["panels"]["inbox"]["data"]["items"]
            .as_array()
            .unwrap()
            .clone();
        let by = |name: &str| items.iter().find(|i| i["name"] == name).unwrap().clone();
        let invite = by("work.ics");
        assert_eq!(
            (invite["badge"]["text"].as_str(), invite["type"].as_str()),
            (Some("Filed"), Some("calendar export"))
        );
        assert!(
            invite["detail"]
                .as_str()
                .unwrap()
                .starts_with("Filed as a record · 1 records in calendar"),
            "{invite}"
        );
        assert!(
            invite.get("answers").is_none(),
            "a filed export waits for nothing"
        );

        let recording = by("atlas-sync.m4a");
        assert_eq!(
            recording["badge"],
            json!({"text": "Keep the audio?", "tone": "warn"})
        );
        assert_eq!(recording["answers"]["audio"], CONSENT);
        assert!(CONSENT.contains("consent") && CONSENT.contains("does not check"));
        let speakers = recording["answers"]["speakers"].as_array().unwrap();
        assert_eq!(speakers.len(), 2);
        assert_eq!(
            speakers[1]["suggestions"],
            json!([{"attendee": "maya@example.org", "entity": "person/maya"}]),
            "only the people on the invite: Bob's address is linked to no one"
        );

        let guide = by("guide.txt");
        assert_eq!(guide["badge"]["text"], "Confirm method");
        assert_eq!(
            guide["answers"],
            json!({"confirm": "method", "place": true, "discard": true})
        );
        let odd = by("odd.bin");
        assert_eq!(odd["badge"]["text"], "Unclassified");
        assert_eq!(odd["answers"], json!({"place": true, "discard": true}));

        // Once the audio is chosen, the voices still to name are what it waits for.
        inbox.keep_audio(&call.id, false, now).unwrap();
        inbox
            .name_speaker(&call.id, 1, &EntityId::new("person/maya"), now)
            .unwrap();
        let items = panel(&db).unwrap();
        let recording = items
            .iter()
            .find(|i| i["name"] == "atlas-sync.m4a")
            .unwrap();
        assert_eq!(recording["badge"]["text"], "Name 1 speaker");
        assert_eq!(recording["answers"]["speakers"][0]["label"], "speaker 2");
        assert!(recording["answers"].get("audio").is_none());
    }

    #[test]
    fn a_query_value_is_decoded() {
        let uri: Uri = "/inbox/file?name=atlas%20sync.m4a&way=mcp".parse().unwrap();
        assert_eq!(query(&uri, "name").as_deref(), Some("atlas sync.m4a"));
        assert_eq!(query(&uri, "way").as_deref(), Some("mcp"));
        assert_eq!(query(&uri, "other"), None);
    }
}
