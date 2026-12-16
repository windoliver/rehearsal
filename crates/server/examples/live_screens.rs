//! A server for the screens' live end-to-end test (`web/e2e/live.spec.ts`, package 2.4):
//! the app's own routes and screens over an invented world, with what a test needs to
//! see the loop move.
//!
//!     live_screens <empty data folder> <crates/server/tests/fixtures>
//!
//! With a final `--calibration`, prepare only the three-month replay and exit.
//! No example routes or connectors run in that mode. Otherwise it prints one line, `ready <url> <token>`, and serves until killed.
//!
//! - The world: the invented pack `fx` in `packs/`, and two invented people, Maya and
//!   Dan, in the store.
//! - A fixed model, so the test sees which probability reached the screen: 62% that
//!   Maya replies, 27% that Dan does. The app's own model is the kernel's engine.
//! - One source the app reads by itself, `mailbox`: a file in the data folder, read by
//!   the mbox importer when "Sync now" runs a sync.
//! - A clock that moves only when told, from 2026-12-07T10:30:00Z: `POST
//!   /test/clock?at=<time>`. `GET /test/committed`: each forecast's committed
//!   probability of yes, from the store.
//! - Bursts on the event stream (issue #55): `POST /test/events?kind=<kind>&n=<n>`
//!   sends `n` events of one kind back to back. `POST /test/add?then=<n>` imports a
//!   file as `POST /add` does and sends its `add` event, then `n` events of kind
//!   `test`, which no screen reads on. Each runs inside one turn of the server's one
//!   thread, so no event stream sends anything in between: with `n` past the stream's
//!   buffer, every open stream falls behind and the `add` is among what it misses.
//!
//! Nothing here is in the app. Every name, address and message is invented.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use ingest::Hooks;
use ingest::files::{AddFile, add_file};
use ingest::job::Wire;
use kernel::api::Source;
use kernel::engine::Frame;
use kernel::nouns::{Entity, EntityId, Event, KindId, SourceId, Time};
use kernel::questions::{Distribution, Question};
use privacy::{Book, Marks, On, Rule};
use schedule::ManualClock;
use scoring::{Predictor, Scoring, Seen};
use serde::Deserialize;
use server::wire::{self, Model};
use server::{Bind, Options, Route, RouteModule, Shared};
use sources::files::{FileSource, Format, Options as FileOptions};
use store::Db;

const MAILBOX: &str = "mailbox.mbox";

static CLOCK: OnceLock<Arc<ManualClock>> = OnceLock::new();

/// The fixed model: 62% that Maya replies, 27% that Dan does.
struct Fixed;

struct Says;

impl Predictor for Says {
    fn predict(&self, q: &Question, _: &Frame, _: &Seen) -> Result<Option<Distribution>, String> {
        let yes = match q.subject.as_str() {
            "maya" => 0.62,
            "dan" => 0.27,
            _ => 0.5,
        };
        Ok(Some(Distribution::Outcomes(BTreeMap::from([
            ("yes".into(), yes),
            ("no".into(), 1.0 - yes),
        ]))))
    }
}

impl Model for Fixed {
    fn open(
        scoring: &Scoring<'_>,
        db: &Db,
        record: &Event,
        now: Time,
    ) -> Result<Vec<server::remember::Cite>, String> {
        scoring
            .open(db, record, now, &Says)
            .map(|_| Vec::new())
            .map_err(|e| e.to_string())
    }
}

/// The mailbox reader and the scoring hooks with the fixed model.
struct Live;

impl Wire for Live {
    fn readers(db: &Db) -> Vec<(SourceId, Box<dyn Source>)> {
        let id = SourceId::new("mailbox");
        let fetched = CLOCK
            .get()
            .map(|c| schedule::Clock::now(&**c))
            .unwrap_or(Time(0));
        let reader = FileSource::new(id.clone(), db.root().join(MAILBOX), Format::Mbox, fetched)
            .with_options(FileOptions {
                me: vec!["sam@example.com".into()],
                ..FileOptions::default()
            });
        vec![(id, Box::new(reader))]
    }

    fn hooks(db: &Db) -> Box<dyn Hooks + '_> {
        wire::hooks::<Fixed>(db)
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

fn setup(root: &Path, fixtures: &Path, replay: bool) {
    let db = Db::create(root).expect("an empty data folder");
    copy_dir(&fixtures.join("packs/fx"), &root.join("packs/fx"));
    let at = Time::parse("2026-09-01T09:00:00Z").unwrap();
    let packs = wire::packs(root).expect("the fixture pack loads");
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    for (id, email) in [("maya", "maya@example.org"), ("dan", "dan@example.org")] {
        db.put_entity(
            &Entity {
                id: EntityId::new(id),
                kind: KindId::new("fx/person"),
                keys: BTreeMap::from([("email".to_owned(), email.into())]),
                stated: BTreeMap::new(),
            },
            at,
        )
        .unwrap();
    }
    if replay {
        calibration::populate(&db);
        return;
    }
    fs::copy(fixtures.join("mail/mailbox.mbox"), root.join(MAILBOX)).unwrap();
    ingest::Ingest::open(&db).unwrap();
    let book = Book::open(&db).unwrap();
    let mailbox = SourceId::new("mailbox");
    book.add(&mailbox, Marks::default(), at).unwrap();
    book.allow(&mailbox, &Rule::new(On::All, "")).unwrap();
}

/// `POST /test/clock?at=<time>`.
async fn set_clock(uri: Uri) -> Response {
    let at = uri
        .query()
        .and_then(|q| q.strip_prefix("at="))
        .and_then(|t| Time::parse(t).ok());
    match (at, CLOCK.get()) {
        (Some(at), Some(clock)) => {
            clock.set(at);
            Json(serde_json::json!({ "now": at.to_string() })).into_response()
        }
        _ => (StatusCode::BAD_REQUEST, "at=<RFC 3339 time>").into_response(),
    }
}

/// `GET /test/committed`: each forecast's committed probability of yes, by subject.
async fn committed(State(shared): State<Shared>) -> Response {
    let ledger = scoring::ledger::Ledger::read(shared.db(), Time::LATEST).unwrap();
    let out: Vec<serde_json::Value> = ledger
        .rows()
        .iter()
        .map(|f| {
            let p = match &f.said {
                Distribution::Outcomes(p) => p.get("yes").copied(),
                Distribution::Quantiles { .. } | Distribution::Decimal { .. } => None,
            };
            serde_json::json!({ "subject": f.subject, "p": p, "live": f.live })
        })
        .collect();
    Json(out).into_response()
}

/// One parameter of a query, `name=<value>`.
fn param<'a>(uri: &'a Uri, name: &str) -> Option<&'a str> {
    uri.query()?
        .split('&')
        .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
}

/// `POST /test/events?kind=<kind>&n=<n>`: `n` events of one kind, back to back.
async fn events(State(shared): State<Shared>, uri: Uri) -> Response {
    let kind = param(&uri, "kind").filter(|k| !k.is_empty());
    let n = param(&uri, "n").and_then(|n| n.parse::<usize>().ok());
    let (Some(kind), Some(n)) = (kind, n) else {
        return (StatusCode::BAD_REQUEST, "kind=<kind>&n=<count>").into_response();
    };
    for i in 0..n {
        shared
            .events()
            .publish(kind, serde_json::json!({ "test": i }));
    }
    Json(serde_json::json!({ "sent": n })).into_response()
}

/// What `POST /test/add` reads: the mbox to import, as `POST /add` takes it.
#[derive(Deserialize)]
struct AddMbox {
    path: PathBuf,
    source: String,
    me: Vec<String>,
}

/// `POST /test/add?then=<n>`: `POST /add`'s import and its `add` event, then `n`
/// events of kind `test`. Nothing here waits, so the whole of it is one turn of the
/// server's one thread and no event stream sends a thing until it is done.
async fn add_then(State(shared): State<Shared>, uri: Uri, Json(asked): Json<AddMbox>) -> Response {
    let Some(then) = param(&uri, "then").and_then(|n| n.parse::<usize>().ok()) else {
        return (StatusCode::BAD_REQUEST, "then=<count>").into_response();
    };
    let db = shared.db();
    let add = AddFile {
        path: asked.path,
        format: Format::Mbox,
        options: FileOptions {
            me: asked.me,
            ..FileOptions::default()
        },
        source: SourceId::new(asked.source),
    };
    let hooks = Live::hooks(db);
    let added = match add_file(db, &add, hooks.as_ref(), shared.now()) {
        Ok(added) => added,
        Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };
    shared.events().publish(
        "add",
        serde_json::json!({ "source": add.source, "counts": added.counts }),
    );
    for i in 0..then {
        shared
            .events()
            .publish("test", serde_json::json!({ "test": i }));
    }
    Json(serde_json::json!({ "added": added.counts.added })).into_response()
}

#[path = "../tests/fixtures/calibration.rs"]
mod calibration;

#[path = "../tests/fixtures/history.rs"]
mod history;

/// Seed a long history without timing import, then append while the reader is away
/// from the newest page. Both use the same store and event stream as a sync.
async fn seed_history(State(shared): State<Shared>, uri: Uri) -> StatusCode {
    match uri.query() {
        Some("more") => history::newest(shared.db(), shared.now()),
        Some("correction") => {
            use kernel::api::{LogId, Row, Store};
            use kernel::ledger::{Correction, Resolved, SettledBy};
            let db = shared.db();
            let now = shared.now();
            let ledger = scoring::ledger::Ledger::read(db, now).unwrap();
            let f = ledger
                .forecasts()
                .iter()
                .find(|f| f.question.subject.as_str() == "reader48")
                .unwrap();
            let correction = Correction {
                id: "changed".into(),
                forecast: f.id.clone(),
                replaces: ledger.current(&f.id).unwrap().id.clone(),
                found: Resolved::Value(kernel::nouns::Value::Text("no".into())),
                by: SettledBy::Rule,
                cites: vec![],
                as_of: now,
                recorded_at: now,
            };
            db.append(LogId::Ledger, now, &[Row::Correction(correction)], None)
                .unwrap();
        }
        Some("benchmark") => history::populate(shared.db(), shared.now(), 10_000),
        _ => history::populate(shared.db(), shared.now(), 103),
    }
    shared.events().publish("sync", serde_json::json!({}));
    StatusCode::OK
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, root, fixtures, mode] = args.as_slice()
        && mode == "--calibration"
    {
        setup(Path::new(root), Path::new(fixtures), true);
        return;
    }
    let [_, root, fixtures] = args.as_slice() else {
        eprintln!("usage: live_screens <empty data folder> <crates/server/tests/fixtures>");
        std::process::exit(2);
    };
    let (root, fixtures) = (PathBuf::from(root), PathBuf::from(fixtures));
    setup(&root, &fixtures, false);
    let clock = Arc::new(ManualClock::new(
        Time::parse("2026-12-07T10:30:00Z").unwrap(),
    ));
    let _ = CLOCK.set(clock.clone());
    let options = Options::new(&root, "0.1.0-live").clock(clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Live>(),
        server::screens::routes::<Live>(),
        // 6.2: the inbox on the Sources screen.
        server::inbox_routes::routes(),
        // #269: Sources reads /local-model on load, as the app's own server serves it.
        server::local_model::setup::routes(),
        RouteModule {
            name: "test",
            routes: vec![
                Route::post("/test/clock", set_clock),
                Route::post("/test/history", seed_history),
                Route::get("/test/committed", committed),
                Route::post("/test/events", events),
                Route::post("/test/add", add_then),
            ],
        },
    ]);
    let running = match server::bind(options) {
        Ok(Bind::Bound(bound)) => bound.publish().expect("the server publishes"),
        Ok(Bind::Held) => panic!("the folder is held by another server"),
        Err(e) => panic!("{e}"),
    };
    println!("ready {} {}", running.info().url, running.info().token);
    running.wait();
}
