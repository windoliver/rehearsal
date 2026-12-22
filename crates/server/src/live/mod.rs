//! Live sources (#32). Only provider configuration and connection status
//! live here. Scope, leases, deduplication and cursor commits belong to ingest.
pub mod handoff;
pub mod oauth;
use crate::{Route, RouteModule, Shared, folder::write_private, settings};
use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use ingest::{Hooks, job::Wire};
use kernel::{
    api::{Cursor, Page, Source, SourceError},
    nouns::{SourceId, Time},
};
use privacy::{Book, Marks, On, Rule};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sources::live::{Config, Http, Kind, Reader};
use std::{
    cell::Cell,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use store::Db;

#[derive(Clone, Deserialize, Serialize)]
struct Saved {
    config: Config,
    error: Option<String>,
    generation: u64,
    /// The Claude account a hand-off reads with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claude: Option<handoff::Account>,
}
fn path(root: &Path, id: &SourceId) -> PathBuf {
    root.join(format!(
        "live-{}.json",
        sources::files::envelope::id_of(id.as_str())
    ))
}
pub(crate) fn configured(root: &Path, id: &SourceId) -> std::io::Result<bool> {
    path(root, id).try_exists()
}
fn load(root: &Path, id: &SourceId) -> Result<Option<Saved>, String> {
    match fs::read(path(root, id)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "Damaged connection settings. Reconnect the source.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("Cannot read the connection settings.".into()),
    }
}
fn save(root: &Path, id: &SourceId, s: &Saved) -> Result<(), String> {
    write_private(&path(root, id), &serde_json::to_vec(s).unwrap())
        .map_err(|_| "Cannot save the connection settings.".into())
}
static EDIT: Mutex<()> = Mutex::new(());
fn update(root: &Path, id: &SourceId, s: &Saved, f: impl FnOnce(&mut Saved)) -> Result<(), String> {
    let _guard = EDIT.lock().unwrap();
    let Some(mut current) = load(root, id)? else {
        return Err("Source was removed.".into());
    };
    if current.generation != s.generation {
        return Err("Source changed. Sync again.".into());
    }
    f(&mut current);
    save(root, id, &current)
}

pub fn describe(
    root: &Path,
    scope: &privacy::SourceScope,
    now: Time,
    row: &mut crate::views::sources::SourceRow,
) -> Result<(), String> {
    let Some(s) = load(root, &scope.source)? else {
        return Ok(());
    };
    let c = &s.config;
    row.how = c.kind.label().into();
    let endpoint = settings::read(root)?
        .endpoints
        .get(scope.source.as_str())
        .cloned()
        .unwrap_or_else(|| "local".into());
    let state = if c.kind == Kind::Handoff && scope.marks.sensitive {
        "Blocked for sensitive sources"
    } else if c.kind == Kind::Handoff {
        "Agent sign-in"
    } else if c.kind == Kind::Imessage {
        "Local database"
    } else if c.kind.oauth() && c.token.is_empty() {
        "Sign-in needed"
    } else if c.kind.oauth() && c.expires <= now.0 && c.refresh.is_empty() {
        "Sign-in expired"
    } else if s.error.is_some() {
        "Check connection"
    } else if c.token.is_empty() && c.kind != Kind::Simplefin {
        "Read only"
    } else {
        "Connected"
    };
    row.how_note = Some(if c.kind == Kind::Handoff {
        let account = s.claude.clone().unwrap_or_default().name;
        format!("{state} · {account} · {endpoint}")
    } else {
        format!("{state} · {endpoint}")
    });
    if !scope.enabled {
        row.state_note = Some(if scope.marks.work {
            "Work source".into()
        } else {
            "Disabled".into()
        });
    }
    if let Some(why) = s
        .error
        .or_else(|| (state == "Sign-in expired").then(|| "Sign in again from Add a source.".into()))
    {
        row.state_note = Some(why.into());
        if scope.enabled {
            row.state = crate::views::StateBadge {
                text: "Needs attention".into(),
                tone: "serious",
            };
        }
    }
    Ok(())
}

pub struct Live;
impl Wire for Live {
    fn readers(db: &Db) -> Vec<(SourceId, Box<dyn Source>)> {
        Book::stored(db)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|scope| {
                let id = scope.source;
                let saved = match load(db.root(), &id) {
                    Ok(None) => return None,
                    Ok(Some(s)) if s.config.kind == Kind::Handoff => return None,
                    Ok(Some(s)) => Ok(s),
                    Err(e) => Err(e),
                };
                let reader = Connected {
                    root: db.root().into(),
                    saved,
                    done: Cell::new(false),
                };
                Some((id, Box::new(reader) as Box<dyn Source>))
            })
            .collect()
    }
    fn hooks(db: &Db) -> Box<dyn Hooks + '_> {
        crate::wire::Scored::<crate::wire::Played>::hooks(db)
    }
}
struct Connected {
    root: PathBuf,
    saved: Result<Saved, String>,
    done: Cell<bool>,
}
impl Source for Connected {
    fn read(&self, from: &Cursor) -> Result<Page, SourceError> {
        let mut s = self.saved.clone().map_err(SourceError)?;
        let now = Time(jiff::Timestamp::now().as_second());
        if self.done.get()
            || (s.config.kind == Kind::Simplefin && now.0.saturating_sub(from.watermark.0) < 3600)
        {
            return Ok(Page {
                events: vec![],
                next: from.clone(),
            });
        }
        let result = (|| {
            if s.config.kind.oauth()
                && (s.config.token.is_empty() || s.config.expires <= now.0 + 60)
            {
                oauth::refresh(&mut s.config, now)?;
                update(&self.root, &from.source, &s, |next| {
                    next.config = s.config.clone()
                })?;
            }
            Reader::new(s.config.clone(), &Http, now)
                .read(from)
                .map_err(|e| e.0)
        })();
        if s.error.is_some() || result.is_err() {
            update(&self.root, &from.source, &s, |next| {
                next.error = result.as_ref().err().cloned()
            })
            .map_err(SourceError)?;
        }
        self.done.set(result.is_ok());
        result.map_err(SourceError)
    }
}
pub fn routes() -> RouteModule {
    RouteModule {
        name: "live",
        routes: vec![
            Route::post("/live/connect", connect),
            Route::get("/live/accounts", accounts),
        ],
    }
}
async fn work(
    s: Shared,
    f: impl FnOnce(&Shared) -> Result<Value, String> + Send + 'static,
) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        let result = f(&s);
        s.events().publish("scope", json!({}));
        result
    })
    .await;
    match result {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(why)) => (StatusCode::BAD_REQUEST, Json(json!({"error":why}))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    source: String,
    config: Config,
    work: bool,
    sensitive: bool,
    on: On,
    value: String,
    endpoint: String,
    /// For a hand-off, the Claude account it reads with: `usual` or `other`. Without it a
    /// new source takes the one the Claude panel uses, and one set up again keeps its own.
    #[serde(default)]
    claude: Option<String>,
}

/// The Claude accounts a hand-off can read with, the usual one and the other if you made
/// one; which of them the panel uses, and which each hand-off source has.
async fn accounts(State(s): State<Shared>) -> Response {
    let read = move || -> Result<Value, String> {
        let root = s.root();
        let mut list = vec![];
        for other in [false, true] {
            if other && !crate::agent::other_made() {
                continue;
            }
            let now = crate::agent::auth(root, other);
            list.push(json!({
                "use": handoff::which(other),
                "name": crate::agent::called(other, &now),
                "signed_out": now.signed_in == Some(false),
            }));
        }
        let mut sources = serde_json::Map::new();
        for scope in Book::stored(s.db()).map_err(|e| e.0)? {
            if let Ok(Some(saved)) = load(root, &scope.source)
                && saved.config.kind == Kind::Handoff
            {
                let account = saved.claude.unwrap_or_default();
                sources.insert(scope.source.to_string(), account.which().into());
            }
        }
        let panel = handoff::which(crate::agent::uses_other(&s));
        Ok(json!({"panel": panel, "accounts": list, "sources": sources}))
    };
    match tokio::task::spawn_blocking(read).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(why)) => (StatusCode::BAD_REQUEST, Json(json!({"error":why}))).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn connect(State(s): State<Shared>, Json(q): Json<Connect>) -> Response {
    work(s, move |s| configure(s, q)).await
}
fn configure(s: &Shared, q: Connect) -> Result<Value, String> {
    let other = match q.claude.as_deref() {
        _ if q.config.kind != Kind::Handoff => None,
        Some("usual") => Some(false),
        Some("other") => Some(true),
        Some(_) => return Err("Say which Claude account to use: usual or other.".into()),
        None if configured(s.root(), &SourceId::new(&q.source)).unwrap_or(false) => None,
        None => Some(crate::agent::uses_other(s)),
    };
    let claude = other
        .map(|other| handoff::Account::chosen(s.root(), other))
        .transpose()?;
    let _guard = EDIT.lock().unwrap();
    let mut c = q.config;
    if q.source.is_empty()
        || q.source.len() > 64
        || matches!(q.source.as_str(), "default" | "work")
        || !q
            .source
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(
            "Use a unique source name with lowercase letters, numbers, hyphens or underscores."
                .into(),
        );
    }
    let id = SourceId::new(&q.source);
    let book = Book::open(s.db()).map_err(|e| e.0)?;
    let prev = load(s.root(), &id)?;
    let existing = book.get(&id).map_err(|e| e.0)?;
    let work = q.work
        || matches!(
            c.kind,
            Kind::Slack
                | Kind::GraphMail
                | Kind::GraphCalendar
                | Kind::Teams
                | Kind::Handoff
                | Kind::AgentSessions
        );
    let settings = settings::read(s.root())?;
    if !matches!(q.endpoint.as_str(), "local" | "work" | "default")
        || (work && q.endpoint == "default")
    {
        return Err("Choose local or your approved work endpoint.".into());
    }
    let endpoint = if q.endpoint == "local" {
        "local"
    } else {
        settings
            .endpoints
            .get(&q.endpoint)
            .map(String::as_str)
            .unwrap_or("local")
    };
    let rule = Rule::new(q.on, &q.value);
    if q.on != On::All && rule.value.is_empty() {
        return Err("Specify who or which channel to read.".into());
    }
    if c.account.trim().is_empty() {
        return Err("Enter the account for this source.".into());
    }
    match c.kind {
        Kind::Handoff => {
            handoff::arguments(&c.tool)?;
        }
        Kind::Link => return Err("Give links to ingest_file.".into()),
        Kind::Imessage => {
            if !cfg!(target_os = "macos") {
                return Err("iMessage requires macOS.".into());
            }
            c.address = PathBuf::from(std::env::var_os("HOME").ok_or("No home folder.")?)
                .join("Library/Messages/chat.db")
                .to_string_lossy()
                .into_owned();
        }
        // The agents write their logs under your home folder.
        Kind::AgentSessions if c.address.trim().is_empty() => {
            c.address = std::env::var("HOME").map_err(|_| "No home folder.")?;
        }
        Kind::Slack if c.token.is_empty() => return Err("Sign in with a Slack user token.".into()),
        kind if kind.oauth() => {
            if c.client_id.is_empty() {
                return Err("Supply your application's client ID.".into());
            }
            c.token.clear();
            c.refresh.clear();
            c.expires = 0;
        }
        _ => {}
    }
    c.validate()?;
    if let Some(old) = &prev {
        if (old.config.kind, &old.config.account, &old.config.container)
            != (c.kind, &c.account, &c.container)
        {
            return Err("Use a new source name for another account or container.".into());
        }
    } else if existing.is_some() {
        return Err("That name is already in use. Choose another source name.".into());
    }
    let next = Saved {
        error: c
            .kind
            .oauth()
            .then(|| "Finish signing in from Add a source.".into()),
        config: c,
        generation: prev.as_ref().map_or(1, |s| s.generation + 1),
        claude: claude.or_else(|| prev.and_then(|s| s.claude)),
    };
    if let Some(scope) = existing {
        // Reconnection cannot silently weaken an existing privacy mark.
        let marks = Marks {
            work: scope.marks.work || work,
            sensitive: scope.marks.sensitive || q.sensitive,
        };
        if work && !scope.marks.work {
            settings::set(s.root(), &format!("endpoints.{id}"), endpoint)
                .map_err(|e| e.to_string())?;
        }
        if marks != scope.marks {
            book.mark(&id, marks).map_err(|e| e.0)?;
        }
    } else {
        settings::set(s.root(), &format!("endpoints.{id}"), endpoint).map_err(|e| e.to_string())?;
        book.add(
            &id,
            Marks {
                work,
                sensitive: q.sensitive,
            },
            s.now(),
        )
        .map_err(|e| e.0)?;
        book.allow(&id, &rule).map_err(|e| e.0)?;
    }
    save(s.root(), &id, &next)?;
    if next.config.kind.oauth() {
        return oauth::start(s, id, next);
    }
    Ok(json!({"source":id,"enabled":book.get(&id).map_err(|e|e.0)?.map(|v|v.enabled)}))
}
