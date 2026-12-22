//! Package 6.3's routes and job: erasure, export, snapshot and wipe, and each source's
//! retention period (design §04, §08 "Erasure", §11; builds 2, 3, 8, 10 and 11).
//!
//! Erasure and wipe are asked for twice. The first call shows what will go and hands
//! back a token for exactly that; the second runs only with that token, and only if what
//! would go has not changed since:
//!
//! - `POST /privacy/forget/plan` `{"person"}`, then `POST /privacy/forget`
//!   `{"person", "token"}`. The person is an entity's id or name, and every id merged
//!   into it goes too. The Entity card's "Forget this person" and `rehearsal forget` both
//!   call these.
//! - `POST /privacy/purge/plan` `{"source"}`, then `POST /privacy/purge`
//!   `{"source", "token"}`: the records only that source brought in. The source is
//!   turned off.
//! - `POST /privacy/wipe/plan`, then `POST /privacy/wipe` `{"token"}`: everything. The
//!   server stops, and `rehearsal serve` deletes the folder's content and its key once
//!   it has (see [`WIPE_ASKED`]).
//!
//! And in one step: `POST /privacy/export` `{"path"?}` writes an encrypted archive,
//! and `POST /privacy/snapshot` takes a snapshot now. [`home`] is what this package adds
//! to the Sources screen's "Where data lives" panel.
//!
//! None of these is an MCP tool, and no skill may call them (`integrations/`).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, ensure};
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use intake::Intake;
use kernel::nouns::{EntityId, SourceId, Span, Time};
use privacy::erase::{self, Needles, Plan, Subject};
use privacy::{Book, On, confirm, exports, keys, wipe};
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Route, RouteModule, Shared, settings, wire};

/// Beside the database once a wipe was asked for twice. It holds the token of the plan
/// that was shown; `rehearsal serve` wipes once the server has stopped, and removes a
/// marker it finds when it starts.
pub const WIPE_ASKED: &str = "wipe.asked";

pub fn routes() -> RouteModule {
    RouteModule {
        name: "privacy",
        routes: vec![
            Route::post("/privacy/forget/plan", forget_plan),
            Route::post("/privacy/forget", forget),
            Route::post("/privacy/purge/plan", purge_plan),
            Route::post("/privacy/purge", purge),
            Route::post("/privacy/export", export),
            Route::post("/privacy/snapshot", snapshot),
            Route::post("/privacy/wipe/plan", wipe_plan),
            Route::post("/privacy/wipe", wipe_asked),
            Route::get("/privacy/phrase", phrase),
            Route::post("/privacy/phrase/written", phrase_written),
        ],
    }
}

/// The job: each day, erase what each source's retention period has passed.
pub fn jobs() -> JobModule {
    JobModule {
        name: "privacy",
        jobs: vec![JobSpec {
            name: "retention",
            every: cadence::DAILY,
            stage: Stage::Upkeep,
            run: retention,
        }],
    }
}

fn retention(ctx: &JobContext<'_>) -> Result<(), String> {
    let periods = settings::read(ctx.db.root())?.retention;
    for (source, days) in periods {
        let before = Time(ctx.now.0 - Span(i64::from(days) * 86_400).0);
        let records = erase::records_of_source(ctx.db, &source, Some(before))
            .map_err(|e| format!("retention of {source}: {e}"))?;
        if records.is_empty() {
            continue;
        }
        erase::erase(ctx.db, &Subject::Records(records), ctx.now)
            .map_err(|e| format!("retention of {source}: {e}"))?;
    }
    Ok(())
}

async fn blocking(
    s: Shared,
    work: impl FnOnce(&Shared) -> Result<Value> + Send + 'static,
) -> Response {
    let (code, body) = match tokio::task::spawn_blocking(move || work(&s)).await {
        Ok(Ok(v)) => (StatusCode::OK, v),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            json!({ "error": format!("{e:#}") }),
        ),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": "the request could not be finished" }),
        ),
    };
    (code, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

/// A person, as the Entity card and `forget` name them: their id or name, and every id
/// merged into them.
struct Person {
    name: String,
    ids: Vec<EntityId>,
}

fn person(s: &Shared, query: &str) -> Result<Person> {
    let packs = wire::packs(s.root()).map_err(anyhow::Error::msg)?;
    let schema = wire::schema(&packs).map_err(anyhow::Error::msg)?;
    let i = Intake::open(s.db(), schema, s.now())?;
    let query = query.trim();
    let id = if i.profiles.contains_key(query) {
        query.to_owned()
    } else {
        let mut named = i
            .profiles
            .iter()
            .filter(|(_, p)| p.name.eq_ignore_ascii_case(query));
        let (id, _) = named.next().context("No one by that name or id")?;
        ensure!(
            named.next().is_none(),
            "More than one entity has that name. Use its id"
        );
        id.clone()
    };
    let id = i.merged.get(&id).cloned().unwrap_or(id);
    let p = i.profiles.get(&id).context("No one by that name or id")?;
    let mut ids = vec![p.entity.id.clone()];
    ids.extend(
        i.merged
            .iter()
            .filter(|(_, into)| **into == id)
            .map(|(from, _)| EntityId::new(from)),
    );
    Ok(Person {
        name: p.name.clone(),
        ids,
    })
}

fn shown(subject: &str, what: &str, plan: &Plan) -> Value {
    json!({
        "subject": subject,
        "what": what,
        "lines": plan.lines(),
        "plan": plan,
        "empty": plan.is_empty(),
        "token": confirm::token(subject, plan),
    })
}

/// What went, leaving out what there was none of, then what stays. `rules` are yours, each
/// said in words.
fn done_lines(done: &erase::Done, rules: Vec<String>) -> Vec<String> {
    let counted = |n: usize, one: &str, many: &str| {
        (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }))
    };
    let went: Vec<String> = [
        counted(done.store.records, "record", "records"),
        counted(
            done.store.ledger,
            "mark in the ledger",
            "marks in the ledger",
        ),
        counted(done.store.beliefs, "belief", "beliefs"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut lines = Vec::new();
    if !went.is_empty() {
        lines.push(format!("Erased {}.", went.join(", ")));
    }
    if let Some(runs) = counted(done.store.runs, "run", "runs") {
        lines.push(format!("{runs} will no longer replay."));
    }
    if let Some(cards) = counted(done.rebuilt.len(), "card", "cards") {
        lines.push(format!("Rebuilt {cards} without it."));
    }
    for file in &done.files {
        lines.push(format!("Deleted {file}."));
    }
    if done.left.is_empty() {
        let what = if rules.is_empty() {
            "nothing"
        } else {
            "nothing else"
        };
        lines.push(format!("Checked: {what} of it is left in the data folder."));
    } else {
        lines.push("Still found after erasing, in:".into());
        lines.extend(done.left.iter().map(|h| format!("  {h}")));
    }
    for e in done.exports.iter().filter(|e| e.here) {
        lines.push(format!(
            "Not erased: the export {}. It is yours to delete.",
            e.path
        ));
    }
    lines.extend(rules);
    lines
}

/// The rules you set for a source that name the person. Erasing leaves them, since they are
/// yours, and one that lets a source read the person would bring them back.
fn rules_about(s: &Shared, person: &Needles) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    for scope in Book::stored(s.db())? {
        let source = &scope.source;
        let theirs = |r: &&privacy::Rule| r.on == On::Person && person.exact.contains(&r.value);
        for r in scope.allow.iter().filter(theirs) {
            lines.push(format!(
                "You still let {source} read {}. To stop that: rehearsal scope remove {source} allow {r}",
                r.value
            ));
        }
        for r in scope.block.iter().filter(theirs) {
            lines.push(format!("You still keep {} out of {source}.", r.value));
        }
    }
    Ok(lines)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Who {
    person: String,
    #[serde(default)]
    token: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    source: String,
    #[serde(default)]
    token: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Token {
    #[serde(default)]
    token: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct To {
    #[serde(default)]
    path: Option<PathBuf>,
}

fn person_subject(p: &Person) -> (String, Subject) {
    let key = format!(
        "forget:{}",
        p.ids
            .iter()
            .map(EntityId::as_str)
            .collect::<Vec<_>>()
            .join(",")
    );
    (key, Subject::Person(p.ids.clone()))
}

/// `POST /privacy/forget/plan`.
async fn forget_plan(State(s): State<Shared>, Json(w): Json<Who>) -> Response {
    blocking(s, move |s| {
        let p = person(s, &w.person)?;
        let (key, subject) = person_subject(&p);
        let plan = erase::plan(s.db(), &subject)?;
        Ok(shown(&key, &p.name, &plan))
    })
    .await
}

/// `POST /privacy/forget`.
async fn forget(State(s): State<Shared>, Json(w): Json<Who>) -> Response {
    blocking(s, move |s| {
        let token = w
            .token
            .as_deref()
            .context("Forgetting asks twice: send the token the plan gave")?;
        let p = person(s, &w.person)?;
        let (key, subject) = person_subject(&p);
        let plan = erase::plan(s.db(), &subject)?;
        ensure!(
            confirm::matches(token, &key, &plan),
            "What would be erased changed since it was shown. Nothing was erased; ask again"
        );
        let rules = rules_about(s, &erase::needles(s.db(), &subject)?)?;
        let mut done = erase::erase(s.db(), &subject, s.now())?;
        // The read-back finds your rules as rows of a table. They are said in words instead.
        if !rules.is_empty() {
            done.left
                .retain(|h| h.table.as_deref() != Some("privacy_rules"));
        }
        s.events().publish("intake", json!({}));
        s.events().publish("privacy", json!({}));
        let lines = done_lines(&done, rules);
        Ok(json!({ "what": p.name, "lines": lines, "left": done.left }))
    })
    .await
}

fn source_subject(s: &Shared, source: &str) -> Result<(String, Subject)> {
    let source = source.trim();
    ensure!(!source.is_empty(), "Name a source");
    let known = Book::stored(s.db())?
        .iter()
        .any(|scope| scope.source.as_str() == source);
    let records = erase::records_of_source(s.db(), source, None)?;
    ensure!(known || !records.is_empty(), "No source is called {source}");
    Ok((format!("purge:{source}"), Subject::Records(records)))
}

/// `POST /privacy/purge/plan`.
async fn purge_plan(State(s): State<Shared>, Json(w): Json<Which>) -> Response {
    blocking(s, move |s| {
        let (key, subject) = source_subject(s, &w.source)?;
        let plan = erase::plan(s.db(), &subject)?;
        Ok(shown(&key, &w.source, &plan))
    })
    .await
}

/// `POST /privacy/purge`.
async fn purge(State(s): State<Shared>, Json(w): Json<Which>) -> Response {
    blocking(s, move |s| {
        let token = w
            .token
            .as_deref()
            .context("Purging asks twice: send the token the plan gave")?;
        let (key, subject) = source_subject(s, &w.source)?;
        let plan = erase::plan(s.db(), &subject)?;
        ensure!(
            confirm::matches(token, &key, &plan),
            "What would be erased changed since it was shown. Nothing was erased; ask again"
        );
        let done = erase::erase(s.db(), &subject, s.now())?;
        let book = Book::open(s.db())?;
        let source = SourceId::new(w.source.trim());
        if book.get(&source)?.is_some() {
            book.enable(&source, false)?;
        }
        s.events().publish("scope", json!({}));
        s.events().publish("privacy", json!({}));
        let mut lines = done_lines(&done, Vec::new());
        lines.push(format!(
            "{} is off. Turn it on again to read it from now on.",
            w.source.trim()
        ));
        Ok(json!({ "what": w.source.trim(), "lines": lines, "left": done.left }))
    })
    .await
}

/// `POST /privacy/export`: an encrypted archive, to the path given or beside the data
/// folder.
async fn export(State(s): State<Shared>, body: Option<Json<To>>) -> Response {
    let to = body.map(|Json(t)| t).unwrap_or_default();
    blocking(s, move |s| {
        let path = match to.path {
            Some(p) => {
                ensure!(p.is_absolute(), "Give the export's full path");
                p
            }
            None => exports::default_path(s.root(), s.now()),
        };
        let made = exports::export(s.db(), &path, s.now()).map_err(|e| anyhow!(e.0))?;
        s.events().publish("privacy", json!({}));
        Ok(json!({
            "path": made.path,
            "bytes": made.bytes,
            "line": format!("Exported to {}. It opens with this folder's recovery phrase.", made.path),
        }))
    })
    .await
}

/// `POST /privacy/snapshot`: a snapshot now, as the daily job takes one.
async fn snapshot(State(s): State<Shared>) -> Response {
    blocking(s, move |s| {
        let now = s.now();
        // A snapshot taken earlier in this same second, such as the daily one, may
        // predate what changed since: this one replaces it, as the database is now.
        let same = s
            .root()
            .join(store::folder::SNAPSHOTS)
            .join(format!("{}.db", now.to_string().replace(':', "-")));
        if same.is_file() {
            fs::remove_file(&same)?;
        }
        let path = s.db().snapshot(now).map_err(|e| anyhow!(e.0))?;
        let shown = path
            .strip_prefix(s.root())
            .unwrap_or(&path)
            .display()
            .to_string();
        s.events().publish("privacy", json!({}));
        Ok(json!({ "path": shown, "line": format!("Snapshot taken: {shown}.") }))
    })
    .await
}

fn wipe_of(s: &Shared) -> Result<wipe::WipePlan> {
    let made = exports::list(s.db())?;
    Ok(wipe::plan(s.root(), made)?)
}

/// `GET /privacy/phrase`: the recovery phrase of a key made with no terminal to show it
/// on, while it waits (first run in one chat, sentence 5). Today shows it until you say
/// you wrote it down. Reading it leaves it waiting, so a reload does not lose it.
async fn phrase(State(s): State<Shared>) -> Response {
    blocking(s, |s| {
        Ok(match keys::waiting_phrase(s.root()).map_err(|e| anyhow!(e))? {
            Some(words) => json!({
                "waiting": true,
                "words": words.split_whitespace().collect::<Vec<_>>(),
                "kept_in": keys::kept_in(),
            }),
            None => json!({ "waiting": false }),
        })
    })
    .await
}

/// `POST /privacy/phrase/written`: neither the page nor `rehearsal up` shows it again.
async fn phrase_written(State(s): State<Shared>) -> Response {
    blocking(s, |s| {
        keys::phrase_written(s.root()).map_err(|e| anyhow!(e))?;
        Ok(json!({ "waiting": false }))
    })
    .await
}

/// `POST /privacy/wipe/plan`.
async fn wipe_plan(State(s): State<Shared>) -> Response {
    blocking(s, move |s| {
        let plan = wipe_of(s)?;
        Ok(json!({
            "lines": plan.lines(),
            "plan": plan,
            "token": confirm::token("wipe", &wipe_key(&plan)),
        }))
    })
    .await
}

/// What a wipe's token names: the folder and the exports that stay. File counts move
/// while the server runs, so they are shown but not bound in.
fn wipe_key(plan: &wipe::WipePlan) -> Value {
    json!({ "folder": plan.folder, "exports": plan.exports })
}

/// `POST /privacy/wipe`: mark the wipe as asked, and stop. `rehearsal serve` wipes once
/// the server has stopped.
async fn wipe_asked(State(s): State<Shared>, body: Option<Json<Token>>) -> Response {
    let Token { token } = body.map(|Json(t)| t).unwrap_or_default();
    blocking(s, move |s| {
        let token =
            token.context("Deleting everything asks twice: send the token the plan gave")?;
        let plan = wipe_of(s)?;
        ensure!(
            confirm::matches(&token, "wipe", &wipe_key(&plan)),
            "What would be deleted changed since it was shown. Nothing was deleted; ask again"
        );
        fs::write(s.root().join(WIPE_ASKED), &token)?;
        s.request_stop();
        Ok(json!({
            "stopping": true,
            "lines": ["The server is stopping, and deletes everything once it has."],
        }))
    })
    .await
}

/// Called by `rehearsal serve` once the server has stopped: wipe, if a wipe was asked
/// for. The caller holds the folder lock.
pub fn wipe_if_asked(root: &Path) -> Result<bool> {
    let marker = root.join(WIPE_ASKED);
    if !marker.is_file() {
        return Ok(false);
    }
    wipe::wipe(root, &[crate::folder::LOCK_FILE]).map_err(anyhow::Error::msg)?;
    Ok(true)
}

/// Called by `rehearsal serve` as it starts: a wipe asked for by a server that stopped
/// before it could finish is not carried out later.
pub fn forget_stale_wipe(root: &Path) {
    let _ = fs::remove_file(root.join(WIPE_ASKED));
}

/// What "Where data lives" on Sources adds for this package: whether the folder is
/// encrypted, a recovery phrase still waiting to be shown, and the exports the app made,
/// which are yours to delete.
pub struct Home {
    pub encrypted: bool,
    pub phrase_waiting: bool,
    pub exports: Vec<String>,
}

pub fn home(db: &store::Db) -> Result<Home> {
    Ok(Home {
        encrypted: db.encrypted()?,
        phrase_waiting: keys::phrase_waiting(db.root()),
        exports: exports::list(db)?
            .into_iter()
            .filter(|e| e.here)
            .map(|e| e.path)
            .collect(),
    })
}
