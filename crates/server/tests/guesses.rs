//! Issue #257 over real HTTP: your own guess, asked before Compare shows the shares of a
//! yes or no question.
//!
//! - Off by default: Compare asks nothing, shows the shares, and a guess is refused.
//! - The Ledger's switch turns it on. Compare then asks one question and withholds the
//!   shares until you answer or skip.
//! - The guess is saved before the shares appear and cannot be changed. A guess after the
//!   shares were shown is refused. It is never a row of the ledger.
//!
//! The world is the people pack with its invented people and fortnight. Its reply
//! behaviour is assumed, so no run calls a model.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernel::api::{Cursor, Cut, LogId, Row, Store};
use kernel::nouns::{SourceId, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, ManualClock};
use serde_json::{Value, json};
use server::{ServerFile, wire};
use store::Db;
use support::*;

fn pack() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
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

/// A data folder with the people pack, its people and its fortnight of records, read to
/// `read_to`.
fn people_folder(name: &str, read_to: Time) -> PathBuf {
    let root = folder(name);
    copy_dir(&pack(), &root.join("packs/people"));
    let db = Db::open(&root).unwrap();
    let packs = wire::packs(&root).expect("the people pack loads");
    let at = t("2026-03-01T00:00:00Z");
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack(), &[]).unwrap()).unwrap();
    for entity in fixtures.world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    let mut by_time: BTreeMap<Time, Vec<Row>> = BTreeMap::new();
    for e in fixtures.events.iter().filter(|e| e.recorded_at <= read_to) {
        by_time
            .entry(e.recorded_at)
            .or_default()
            .push(Row::Event(e.clone()));
    }
    for (at, rows) in by_time {
        db.append(LogId::Observed, at, &rows, None).unwrap();
    }
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: read_to.to_string(),
        watermark: read_to,
    };
    db.append(LogId::Observed, read_to, &[], Some(&cursor))
        .unwrap();
    let ingest::job::Claim::Taken(lease) =
        ingest::job::claim(&db, &SourceId::new("mail"), read_to).unwrap()
    else {
        panic!("no other sync runs");
    };
    ingest::job::finish(&db, lease, Ok(()), read_to).unwrap();
    root
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::screens::routes::<ingest::Unwired>(),
        server::situations::routes::<ingest::Unwired>(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
        server::guesses::routes(),
    ]))
}

fn post(file: &ServerFile, path: &str, body: &Value) -> (u16, Value) {
    send_json(file, "POST", path, body)
}

fn read(file: &ServerFile, path: &str) -> (u16, Value) {
    let (code, body) = get(file, path);
    (code, serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// A situation from your own words about `about`.
fn describe(file: &ServerFile, text: &str, about: &str) -> String {
    let (code, reply) = post(
        file,
        "/recommend",
        &json!({"text": text, "about": about, "wait_ms": 0}),
    );
    assert_eq!(code, 200, "{reply}");
    reply["described"].as_str().unwrap().to_owned()
}

/// Wait until the situation's runs are done, reading only the situation, never Compare.
fn played(file: &ServerFile, id: &str) {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let (code, card) = read(file, &format!("/situations/{id}"));
        assert_eq!(code, 200, "{card}");
        if card["situation"]["state"] == "shown" {
            return;
        }
        assert!(Instant::now() < deadline, "it was never shown: {card}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Compare's view once its runs are done.
fn compare(file: &ServerFile, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let (code, view) = read(file, &format!("/view/compare/{id}"));
        assert_eq!(code, 200, "{view}");
        if view["progress"]["state"] == "done" {
            return view;
        }
        assert!(Instant::now() < deadline, "its runs never ended: {view}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn shows_shares(view: &Value) -> bool {
    view["shown"]["choices"]
        .as_array()
        .is_some_and(|c| c.iter().any(|c| c["done"].as_u64() > Some(0)))
}

fn guess(file: &ServerFile, id: &str, answer: &str) -> (u16, Value) {
    post(
        file,
        &format!("/situations/{id}/guess"),
        &json!({"answer": answer}),
    )
}

fn ledger_rows(root: &Path) -> usize {
    Db::open(root)
        .unwrap()
        .read(
            LogId::Ledger,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap()
        .rows
        .len()
}

#[test]
fn compare_asks_for_your_guess_only_when_the_switch_is_on_and_never_after_the_shares() {
    let clock = clock();
    let root = people_folder("guesses", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let seen = describe(&file, "Maya asked me to move our Thursday call", "maya");
    let fresh = describe(&file, "Ask Tomas about the venue", "tomas");
    played(&file, &seen);
    played(&file, &fresh);

    // Off by default: Compare asks nothing and shows the shares.
    let (code, ledger) = read(&file, "/view/ledger");
    assert_eq!(code, 200, "{ledger}");
    assert_eq!(ledger["panels"]["guesses"]["data"]["on"], false, "{ledger}");
    let view = compare(&file, &seen);
    assert!(view.get("guess").is_none(), "{view}");
    assert!(shows_shares(&view), "{view}");
    let (code, off) = guess(&file, &fresh, "likely");
    assert_eq!(code, 409, "with the switch off a guess is refused: {off}");

    // The Ledger's switch.
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let (_, ledger) = read(&file, "/view/ledger");
    assert_eq!(ledger["panels"]["guesses"]["data"]["on"], true, "{ledger}");

    // The first comparison's shares were shown: it asks nothing, and a guess is refused.
    let view = compare(&file, &seen);
    assert!(view.get("guess").is_none(), "{view}");
    assert!(shows_shares(&view), "{view}");
    let (code, late) = guess(&file, &seen, "likely");
    assert_eq!(code, 409, "{late}");
    assert!(
        late["error"].as_str().unwrap().contains("shown"),
        "refused because the shares were shown: {late}"
    );

    // The second asks one question about its yes or no goal, and shows no share yet.
    let view = compare(&file, &fresh);
    let asked = view["guess"].clone();
    assert!(
        asked["outcome"].is_string() && asked["text"].is_string(),
        "{view}"
    );
    for withheld in ["shown", "gaps", "sensitivity", "basis", "verdict", "goals"] {
        assert!(
            view.get(withheld).is_none(),
            "{withheld} before the guess: {view}"
        );
    }
    let (code, unknown) = guess(&file, &fresh, "certain");
    assert_eq!(code, 400, "{unknown}");

    let rows = ledger_rows(&root);
    let (code, saved) = guess(&file, &fresh, "likely");
    assert_eq!(code, 200, "{saved}");
    assert_eq!(ledger_rows(&root), rows, "a guess is never a ledger row");
    let view = compare(&file, &fresh);
    assert!(shows_shares(&view), "{view}");
    assert!(view.get("guess").is_none(), "{view}");
    assert_eq!(view["guessed"]["answer"], "likely", "{view}");
    assert_eq!(
        (&asked["question"], &asked["outcome"]),
        (
            &view["shown"]["lead"]["question"],
            &view["shown"]["lead"]["outcome"]
        ),
        "the question asked is the goal the shares are of: {view}"
    );
    let (code, again) = guess(&file, &fresh, "very_likely");
    assert_eq!(code, 409, "a saved guess cannot be changed: {again}");
    assert_eq!(compare(&file, &fresh)["guessed"]["answer"], "likely");
}

#[test]
fn a_skip_shows_the_shares_and_closes_the_question() {
    let clock = clock();
    let root = people_folder("guess-skip", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let id = describe(&file, "Maya asked me to move our Thursday call", "maya");
    played(&file, &id);

    assert!(compare(&file, &id)["guess"].is_object());
    let (code, skipped) = guess(&file, &id, "skip");
    assert_eq!(code, 200, "{skipped}");
    let view = compare(&file, &id);
    assert!(shows_shares(&view), "{view}");
    assert!(view.get("guessed").is_none(), "a skip is no guess: {view}");
    let (code, late) = guess(&file, &id, "likely");
    assert_eq!(code, 409, "{late}");
}
