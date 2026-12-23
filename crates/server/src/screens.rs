//! The screens in the binary, and the routes they read (package 2.4, sentences 1, 3, 4
//! and 5):
//!
//! - Every screen's address (`/today`, `/ledger`, `/sources`, …) serves the page built
//!   by `web/`, from inside the binary, marked to read live data and naming the view
//!   models this server fills (issue 54): the page links only to those screens, asks for
//!   no other view, and opens `/` on Today once a module serves `/view/today`, on
//!   Sources until then. `/assets/…` serves its scripts, styles and fonts. Nothing is
//!   read from beside the binary.
//! - A page opened with `?token=<token>`, the link `rehearsal up` prints, sets this
//!   server's cookie and is sent on to the same address without the token.
//! - `GET /view/ledger` and `GET /view/sources`: the view models, filled from the store.
//! - `GET /export/ledger.csv` and `GET /export/ledger.json`: all rows, in screen order.
//! - `GET /settings.toml`: the settings file the screens' setting lines link to.
//! - `POST /drop?name=<file>`: a file dropped on Sources. Only unrestricted sources
//!   keep the original in `inbox/` after import.
//!   For mail, X-Rehearsal-Me lists your addresses, separated by commas.
//!
//! "Sync now" is `POST /sync` of package 2.1. Each change is published on the event
//! stream, and both screens fetch their view again when one arrives.

pub(crate) mod upload;
mod watch;

use std::collections::BTreeSet;

use ::sources::files::{Format, Options};
use axum::Json;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use ingest::files::{AddFile, add_file};
use ingest::job::Wire;
use kernel::nouns::SourceId;
use tokio::io::AsyncWriteExt;

use crate::settings::{self, SetError};
use crate::views::{Panel, ledger, sources};
use crate::{Route, RouteModule, Shared, folder, guard};

include!(concat!(env!("OUT_DIR"), "/screens.rs"));

/// The folder in the data folder that dropped files are kept in.
pub const INBOX: &str = "inbox";

/// The largest file a drop takes.
const DROP_LIMIT: u64 = 4 << 30;

/// The tag that tells the page to read the server, not its fixtures.
const LIVE: &str = r#"<meta name="rehearsal-data" content="live">"#;

/// The routes, with what `W` wires into a dropped file's forecast hooks.
pub fn routes<W: Wire + 'static>() -> RouteModule {
    let pages = ledger::Cache::default();
    let export = pages.clone();
    let csv = pages.clone();
    RouteModule {
        name: "screens",
        routes: vec![
            Route::get("/", page),
            Route::get("/today", page),
            Route::get("/s/{situation}", page),
            Route::get("/s/{situation}/runs/{run}", page),
            Route::get("/chat/{entity}", page),
            Route::get("/world", page),
            Route::get("/world/{kind}/{entity}", page),
            Route::get("/ledger", page),
            Route::get("/sources", page),
            Route::get("/assets/{file}", asset),
            Route::get("/pixel/{file}", illustration),
            Route::get("/view/ledger", move |state, uri| {
                ledger_view(state, uri, pages)
            }),
            Route::get("/export/ledger.json", move |state| {
                ledger_response(state, export, ledger::Selection::All)
            }),
            Route::get("/view/sources", sources_view),
            Route::get("/agent-watch", |state| watch::view(state, false)),
            Route::post("/agent-watch/stop", |state| watch::view(state, true)),
            Route::get("/export/ledger.csv", move |state| ledger_csv(state, csv)),
            Route::get("/settings.toml", settings_file),
            Route::post("/settings", set),
            Route::post("/drop", drop::<W>),
        ],
    }
}

/// The embedded file at `path` under `web/dist`.
pub fn file(path: &str) -> Option<&'static [u8]> {
    FILES
        .binary_search_by(|(p, _)| (*p).cmp(path))
        .ok()
        .map(|i| FILES[i].1)
}

/// The paths of every embedded file, in order.
pub fn files() -> impl Iterator<Item = &'static str> {
    FILES.iter().map(|(p, _)| *p)
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

fn private(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    r
}

/// The query without its `token` pair.
fn without_token(uri: &Uri) -> String {
    let rest: Vec<&str> = uri
        .query()
        .unwrap_or("")
        .split('&')
        .filter(|pair| !pair.is_empty() && !pair.starts_with("token="))
        .collect();
    if rest.is_empty() {
        uri.path().to_owned()
    } else {
        format!("{}?{}", uri.path(), rest.join("&"))
    }
}

/// The views this server fills, as the page names them: `ledger sources`. Each is the
/// first part after `/view/` of a GET route, whichever module registered it.
fn views(shared: &Shared) -> String {
    let names: BTreeSet<&str> = shared
        .gets()
        .iter()
        .filter_map(|path| path.strip_prefix("/view/")?.split('/').next())
        .filter(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .collect();
    names.into_iter().collect::<Vec<_>>().join(" ")
}

/// A screen: the built page, marked live. Opened with `?token=`, the cookie instead.
pub(crate) async fn page(State(shared): State<Shared>, uri: Uri) -> Response {
    if guard::query_token(&uri).is_some() {
        // The guard let this GET through only with the right token.
        let cookie = format!(
            "{}={}; Path=/; HttpOnly; SameSite=Strict",
            guard::cookie_name(shared.info().port),
            shared.info().token
        );
        let mut r = StatusCode::SEE_OTHER.into_response();
        let h = r.headers_mut();
        h.insert(
            header::LOCATION,
            HeaderValue::from_str(&without_token(&uri)).expect("a path is a header value"),
        );
        h.insert(
            header::SET_COOKIE,
            HeaderValue::from_str(&cookie).expect("a token is a header value"),
        );
        return private(r);
    }
    let Some(index) = file("index.html") else {
        return private(refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "this binary was built without its screens: build web/ (npm ci && npm run build), \
             then build the binary again",
        ));
    };
    let named = format!(
        r#"<meta name="rehearsal-views" content="{}">"#,
        views(&shared)
    );
    let html =
        String::from_utf8_lossy(index).replacen("<head>", &format!("<head>\n{LIVE}\n{named}"), 1);
    let mut r = html.into_response();
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    private(r)
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("json") => "application/json",
        Some("html") => "text/html; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// A script, style or font of the screens. Their names carry a hash of their bytes.
async fn asset(axum::extract::Path(name): axum::extract::Path<String>) -> Response {
    embedded(
        &format!("assets/{name}"),
        "private, max-age=31536000, immutable",
    )
}

/// Shared with the offline tour. A newer build can change the bytes at the same URL.
async fn illustration(axum::extract::Path(name): axum::extract::Path<String>) -> Response {
    embedded(&format!("pixel/{name}"), "no-store")
}

fn embedded(path: &str, cache: &'static str) -> Response {
    let Some(bytes) = file(path) else {
        return refused(StatusCode::NOT_FOUND, "there is no such file");
    };
    let mut r = Body::from(bytes).into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(path)),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    r
}

/// Run `work` off the async thread: it reads the database.
async fn blocking(
    shared: Shared,
    work: impl FnOnce(&Shared) -> Result<Response, Response> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(move || work(&shared)).await {
        Ok(Ok(r) | Err(r)) => private(r),
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

fn failed(why: String) -> Response {
    refused(StatusCode::INTERNAL_SERVER_ERROR, why)
}

/// `through` counts from the oldest forecast, so an append never shifts a page.
async fn ledger_view(state: State<Shared>, uri: Uri, cache: ledger::Cache) -> Response {
    let values = params(&uri, "through");
    let through = if values.is_empty() {
        None
    } else if let [value] = values.as_slice()
        && let Ok(n) = value.parse::<usize>()
        && n > 0
    {
        Some(n)
    } else {
        return refused(
            StatusCode::BAD_REQUEST,
            "through must be a positive forecast number",
        );
    };
    ledger_response(state, cache, ledger::Selection::Page(through)).await
}

async fn ledger_response(
    State(shared): State<Shared>,
    cache: ledger::Cache,
    selection: ledger::Selection,
) -> Response {
    blocking(shared, move |shared| {
        let (db, now) = (shared.db(), shared.now());
        let stale = sources::stale(db, now).map_err(failed)?;
        let view = cache.view(db, now, &stale, selection).map_err(failed)?;
        Ok(Json(view).into_response())
    })
    .await
}

/// `GET /view/sources`.
async fn sources_view(State(shared): State<Shared>) -> Response {
    blocking(shared, |shared| {
        let mut view = sources::view(shared.db(), shared.now()).map_err(failed)?;
        let Panel::Ready { data, .. } = &mut view.panels.sources;
        // Only a reason is missing if this fails. Sources must still open, to mend what did.
        data.once = crate::intake_routes::wrote_once(shared).unwrap_or_default();
        data.people = crate::intake_routes::unconfirmed_people(shared, None).unwrap_or_default();
        Ok(Json(view).into_response())
    })
    .await
}

/// `GET /export/ledger.csv`.
async fn ledger_csv(State(shared): State<Shared>, cache: ledger::Cache) -> Response {
    blocking(shared, move |shared| {
        let csv = cache.csv(shared.db(), shared.now()).map_err(failed)?;
        let mut r = csv.into_response();
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        );
        h.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment; filename=\"ledger.csv\""),
        );
        Ok(r)
    })
    .await
}

/// `GET /settings.toml`: the file as it is now.
async fn settings_file(State(shared): State<Shared>) -> Response {
    let path = shared.root().join(folder::SETTINGS_FILE);
    match tokio::task::spawn_blocking(move || std::fs::read_to_string(path)).await {
        Ok(Ok(text)) => {
            let mut r = text.into_response();
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            private(r)
        }
        _ => refused(StatusCode::NOT_FOUND, "there is no settings.toml yet"),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Setting {
    key: String,
    value: String,
}

/// `POST /settings`: write one setting, as `rehearsal set` does. The watch on the file then
/// reads it and tells the pages.
async fn set(State(shared): State<Shared>, Json(s): Json<Setting>) -> Response {
    let write = move || settings::set(shared.root(), &s.key, &s.value);
    match tokio::task::spawn_blocking(write).await {
        Ok(Ok(())) => Json(serde_json::json!({ "saved": true })).into_response(),
        Ok(Err(e @ (SetError::UnknownKey(_) | SetError::BadValue { .. }))) => {
            refused(StatusCode::BAD_REQUEST, e.to_string())
        }
        Ok(Err(e)) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        Err(_) => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The setting was not saved.",
        ),
    }
}

/// The values of `key` in a query, decoded.
pub(crate) fn params(uri: &Uri, key: &str) -> Vec<String> {
    uri.query()
        .unwrap_or("")
        .split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(k).as_deref() == Some(key)).then(|| decode(v))?
        })
        .collect()
}

/// Percent-decoding of a query part, `+` as a space. `None` when it is not UTF-8.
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

/// A dropped file's name as it is kept: its last part, of letters, digits, spaces and
/// `.-_()`, not hidden.
pub fn kept_name(given: &str) -> Option<String> {
    let last = given.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let ok = !last.is_empty()
        && !last.starts_with('.')
        && last.len() <= 200
        && last
            .chars()
            .all(|c| c.is_alphanumeric() || " .-_()".contains(c));
    ok.then(|| last.to_owned())
}

/// The importer a file's extension names, and the source it goes to unless the drop
/// names one.
pub fn importer_for(name: &str) -> Option<(Format, &'static str)> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mbox" => (Format::Mbox, "mail"),
        "pst" => (Format::Pst, "mail"),
        "ics" => (Format::Calendar, "calendar"),
        "ofx" => (Format::Ofx, "bank"),
        "qfx" => (Format::Qfx, "bank"),
        "beancount" => (Format::Beancount, "bank"),
        "journal" | "hledger" | "ledger" => (Format::Hledger, "bank"),
        "pdf" => (Format::Pdf, "documents"),
        _ => return None,
    })
}

/// Your own addresses and handles, as the records already stored mark them.
fn me(db: &store::Db) -> Result<Vec<String>, String> {
    db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT DISTINCT json_extract(fields, '$.sender_id') FROM observed
             WHERE erased = 0 AND json_extract(fields, '$.is_from_self') = 1
               AND json_extract(fields, '$.sender_id') IS NOT NULL",
        )?;
        q.query_map([], |r| r.get::<_, String>(0))?.collect()
    })
    .map_err(|e| e.0)
}

/// `POST /drop?name=<file>[&source=<source>]`: the body is the file.
async fn drop<W: Wire + 'static>(
    State(shared): State<Shared>,
    uri: Uri,
    request: Request,
) -> Response {
    let Some(name) = params(&uri, "name")
        .into_iter()
        .next()
        .and_then(|n| kept_name(&n))
    else {
        return refused(
            StatusCode::BAD_REQUEST,
            "the file needs a plain name: letters, digits, spaces and .-_()",
        );
    };
    let Some((format, default_source)) = importer_for(&name) else {
        return refused(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!(
                "no importer reads {name} by its name: add it with rehearsal add <file> --format <importer>"
            ),
        );
    };
    let source = params(&uri, "source")
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_source.to_owned());
    let mut options = Options::default();
    if matches!(format, Format::Mbox | Format::Pst) {
        options.me = request
            .headers()
            .get("x-rehearsal-me")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
    }
    let source = SourceId::new(source);
    let prepare = shared.clone();
    let id = source.clone();
    let mut upload = match tokio::task::spawn_blocking(move || {
        let scope = privacy::Book::open(prepare.db())
            .and_then(|book| book.get(&id))
            .map_err(|e| failed(e.0))?;
        if let Some(scope) = scope {
            scope
                .may_read(privacy::Route::Direct)
                .map_err(|why| refused(StatusCode::CONFLICT, why))?;
        }
        upload::Upload::begin(prepare, &id).map_err(|e| failed(e.to_string()))
    })
    .await
    {
        Ok(Ok(upload)) => upload,
        Ok(Err(r)) => return r,
        Err(e) => return failed(e.to_string()),
    };
    let file = match upload.file.try_clone() {
        Ok(f) => tokio::fs::File::from_std(f),
        Err(e) => return failed(e.to_string()),
    };
    if let Err(r) = save(request.into_body(), file).await {
        return r;
    }
    blocking(shared, move |shared| {
        let db = shared.db();
        if matches!(format, Format::Mbox | Format::Pst) && options.me.is_empty() {
            options.me = me(db).map_err(failed)?;
        }
        let add = AddFile {
            path: upload.path.clone(),
            format,
            options,
            source,
        };
        let hooks = W::hooks(db);
        let mut added = add_file(db, &add, hooks.as_ref(), shared.now())
            .map_err(|e| refused(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
        let file = if added.may_keep_archive {
            upload
                .publish(&name)
                .map_err(|e| failed(format!("Records imported, but the inbox copy failed: {e}")))?
        } else {
            name
        };
        upload.close().map_err(|e| failed(e.to_string()))?;
        added.receipt.file = file.clone();
        shared.events().publish(
            "drop",
            serde_json::json!({ "source": add.source, "counts": added.counts }),
        );
        Ok(Json(serde_json::json!({
            "file": file,
            "kept": added.may_keep_archive,
            "source": add.source,
            "receipt": added.receipt.to_string(),
            "counts": added.counts,
        }))
        .into_response())
    })
    .await
}

/// Write a request body to the private staging file, up to [`DROP_LIMIT`].
async fn save(body: Body, mut out: tokio::fs::File) -> Result<(), Response> {
    let io = |e: std::io::Error| refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    let mut stream = body.into_data_stream();
    let mut written: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| refused(StatusCode::BAD_REQUEST, e.to_string()))?;
        written += chunk.len() as u64;
        if written > DROP_LIMIT {
            return Err(refused(
                StatusCode::PAYLOAD_TOO_LARGE,
                "the file is larger than a drop takes: add it with rehearsal add",
            ));
        }
        out.write_all(&chunk).await.map_err(io)?;
    }
    out.flush().await.map_err(io)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_decoded_and_the_token_left_out_of_the_redirect() {
        let uri: Uri = "/drop?name=work%20mail.mbox&source=a+b&x".parse().unwrap();
        assert_eq!(params(&uri, "name"), ["work mail.mbox"]);
        assert_eq!(params(&uri, "source"), ["a b"]);
        assert!(params(&uri, "me").is_empty());
        let uri: Uri = "/ledger?token=abc&fixture=x".parse().unwrap();
        assert_eq!(without_token(&uri), "/ledger?fixture=x");
        let uri: Uri = "/today?token=abc".parse().unwrap();
        assert_eq!(without_token(&uri), "/today");
        assert_eq!(decode("%zz"), None);
        assert_eq!(decode("100%"), Some("100%".into()));
    }

    #[test]
    fn a_dropped_name_is_kept_plain_and_its_extension_names_the_importer() {
        assert_eq!(kept_name("../../etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(kept_name(".hidden.mbox"), None);
        assert_eq!(kept_name("a;b.mbox"), None);
        assert_eq!(kept_name("Mail (1).mbox").as_deref(), Some("Mail (1).mbox"));
        assert!(matches!(
            importer_for("x.MBOX"),
            Some((Format::Mbox, "mail"))
        ));
        assert!(importer_for("notes.txt").is_none());
    }
}
