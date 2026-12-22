//! Futures (issue 258) over real HTTP, on a server started in this process with a clock
//! that moves only when told: name a future of your own, refused with the reason when it
//! names a change the pack does not allow; Today says which future a trigger is an early
//! sign of; Compare lists the futures for its kind and plays its choices under them only
//! when asked, one row per future.
//!
//! The world is the people pack in the data folder's `packs/`, its invented people in
//! the store, its invented fortnight in the observed log and a source read past it. Its
//! reply behaviour is assumed, so no run calls a model.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernel::api::{Cursor, LogId, Row, Store};
use kernel::nouns::{EntityId, SourceId, Span, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, ManualClock};
use serde_json::{Value, json};
use server::{ServerFile, wire};
use store::Db;
use support::*;

const REPLY: &str = "people/reply_assumed-v1";
const UNANSWERED: &str = "people/unanswered_ask-v1";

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

/// A data folder with the people pack, its people, its fortnight of records, and the
/// source "mail" read to `read_to` and synced ten minutes before it.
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
    let synced = read_to.plus(Span(-10 * 60));
    let ingest::job::Claim::Taken(lease) =
        ingest::job::claim(&db, &SourceId::new("mail"), synced).unwrap()
    else {
        panic!("no other sync runs");
    };
    ingest::job::finish(&db, lease, Ok(()), synced).unwrap();
    root
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::situations::routes::<ingest::Unwired>(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
        server::simulate::routes::<ingest::Unwired>(),
        server::futures::routes::<advisor::rehearse::Unwired>(),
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

/// Wait until `done` says yes of what `path` reads.
fn until(file: &ServerFile, path: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let (code, body) = read(file, path);
        assert_eq!(code, 200, "{path}: {body}");
        if done(&body) {
            return body;
        }
        assert!(Instant::now() < deadline, "{path} never got there: {body}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Every run set in the folder.
fn run_sets(root: &Path) -> i64 {
    Db::open(root)
        .unwrap()
        .read_sql(|c| c.query_row("SELECT count(*) FROM advisor_run_sets", [], |r| r.get(0)))
        .unwrap()
}

fn future(about: &str, chance: f64) -> Value {
    json!({
        "for": "people/person",
        "about": about,
        "changes": [{"set": {"behaviour": REPLY, "input": "chance", "value": chance}}],
    })
}

#[test]
fn a_future_is_named_refused_with_its_reason_and_played_only_when_asked() {
    let clock = clock();
    let root = people_folder("futures", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();

    // A change the pack does not allow is refused with the reason, and nothing is kept.
    let (code, refused) = post(
        &file,
        "/futures",
        &json!({
            "for": "people/person",
            "about": "Tomas takes a week to answer",
            "changes": [{"set": {"behaviour": REPLY, "input": "delay", "value": 168}}],
        }),
    );
    assert_eq!(code, 400, "{refused}");
    let why = refused["error"].as_str().unwrap();
    assert!(
        why.contains("it sets `delay`, which people/reply_assumed-v1 does not declare settable"),
        "{why}"
    );
    let (code, refused) = post(
        &file,
        "/futures",
        &json!({
            "for": "people/person",
            "about": "Tomas goes quiet",
            "changes": [{"inject": {"event": "people/on_leave", "after": "1d"}}],
        }),
    );
    assert_eq!(code, 400, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("people/on_leave, which is not declared"),
        "{refused}"
    );

    // One the pack allows, with the unanswered ask as its early sign.
    let mut quiet = future("Nobody answers for a while", 0.0);
    quiet["sign"] = json!(UNANSWERED);
    let (code, named) = post(&file, "/futures", &quiet);
    assert_eq!(code, 200, "{named}");
    assert_eq!(named["future"]["future"], "yours/1", "{named}");

    // The trigger raises Tomas's decision. Today says which future it points to.
    let (code, fresh) = post(&file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{fresh}");
    let id = fresh["raised"][0].as_str().unwrap().to_owned();
    until(&file, &format!("/situations/{id}"), |c| {
        c["situation"]["state"] == "shown"
    });
    let (code, today) = read(&file, "/view/today");
    assert_eq!(code, 200, "{today}");
    let card = today["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id.as_str())
        .unwrap_or_else(|| panic!("{today}"));
    assert_eq!(card["trigger"], UNANSWERED);
    assert_eq!(
        card["signs"],
        json!([{"future": "yours/1", "about": "Nobody answers for a while"}]),
        "{card}"
    );

    // Compare lists it, what a future of this kind may change, and no row: nothing is
    // played until asked.
    let view_path = format!("/view/compare/{id}/futures");
    let (code, view) = read(&file, &view_path);
    assert_eq!(code, 200, "{view}");
    assert_eq!(view["kind"], "people/person");
    assert_eq!(view["most"], 3);
    assert_eq!(view["named"][0]["future"], "yours/1", "{view}");
    assert_eq!(view["named"][0]["yours"], true);
    assert_eq!(
        view["named"][0]["sign_text"],
        "A request is waiting for your reply."
    );
    assert_eq!(view["rows"], json!([]), "{view}");
    assert_eq!(view["unplayed"], 1);
    assert_eq!(view["held"], Value::Null, "{view}");
    assert!(
        view["allowed"]["set"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["behaviour"] == REPLY && s["input"] == "chance" && s["now"] == 0.5),
        "{view}"
    );
    assert!(
        view["allowed"]["signs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["trigger"] == UNANSWERED),
        "{view}"
    );
    let before = run_sets(&root);

    // Asked, the choices are played under it, and the row says no choice leads: nobody
    // answers anything.
    let (code, ran) = post(&file, &format!("/situations/{id}/futures"), &json!({}));
    assert_eq!(code, 200, "{ran}");
    assert_eq!(ran["jobs"].as_array().unwrap().len(), 1, "{ran}");
    assert_eq!(run_sets(&root), before + 1);
    let view = until(&file, &view_path, |v| v["rows"][0]["state"] == "done");
    let row = &view["rows"][0];
    assert_eq!(row["future"]["future"], "yours/1");
    assert_eq!(row["says"]["says"], "no_lead", "{row}");
    assert_eq!(row["says"]["tied"].as_array().unwrap().len(), 3, "{row}");
    assert!(
        row["shares"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s[1] == 0.0),
        "{row}"
    );
    assert_eq!(view["unplayed"], 0, "{view}");

    // Asked again, nothing new is played.
    let (code, again) = post(&file, &format!("/situations/{id}/futures"), &json!({}));
    assert_eq!(code, 200, "{again}");
    assert_eq!(again["jobs"], json!([]));
    assert_eq!(run_sets(&root), before + 1);
}

#[test]
fn a_kind_takes_three_futures_and_a_removed_one_keeps_its_row() {
    let clock = clock();
    let root = people_folder("futures-three", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    for (i, about) in ["First", "Second", "Third"].iter().enumerate() {
        let (code, named) = post(&file, "/futures", &future(about, 0.1 * i as f64));
        assert_eq!(code, 200, "{named}");
    }
    let (code, refused) = post(&file, "/futures", &future("Fourth", 0.9));
    assert_eq!(code, 409, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("already has 3 futures"),
        "{refused}"
    );

    let (code, fresh) = post(&file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{fresh}");
    let id = fresh["raised"][0].as_str().unwrap().to_owned();
    until(&file, &format!("/situations/{id}"), |c| {
        c["situation"]["state"] == "shown"
    });
    let (code, ran) = post(&file, &format!("/situations/{id}/futures"), &json!({}));
    assert_eq!(code, 200, "{ran}");
    assert_eq!(ran["jobs"].as_array().unwrap().len(), 3, "{ran}");
    let view_path = format!("/view/compare/{id}/futures");
    until(&file, &view_path, |v| {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["state"] == "done")
    });

    // Removing one makes room for another, and the row played under it stays.
    let (code, removed) = post(&file, "/futures/remove", &json!({"future": "yours/1"}));
    assert_eq!(code, 200, "{removed}");
    let (code, named) = post(&file, "/futures", &future("Fourth", 0.9));
    assert_eq!(code, 200, "{named}");
    assert_eq!(named["future"]["future"], "yours/4", "{named}");
    let (_, view) = read(&file, &view_path);
    let rows: Vec<&str> = view["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["future"]["future"].as_str().unwrap())
        .collect();
    assert_eq!(rows, ["yours/1", "yours/2", "yours/3"], "{view}");
    let named: Vec<&str> = view["named"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["future"].as_str().unwrap())
        .collect();
    assert_eq!(named, ["yours/2", "yours/3", "yours/4"], "{view}");
    assert_eq!(view["unplayed"], 1);

    let (code, refused) = post(&file, "/futures/remove", &json!({"future": "yours/1"}));
    assert_eq!(code, 400, "{refused}");
}

#[test]
fn while_compare_asks_for_your_guess_a_future_shows_nothing_it_found() {
    let clock = clock();
    let root = people_folder("futures-guess", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let (code, named) = post(
        &file,
        "/futures",
        &future("Nobody answers for a while", 0.0),
    );
    assert_eq!(code, 200, "{named}");
    let (code, fresh) = post(&file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{fresh}");
    let id = fresh["raised"][0].as_str().unwrap().to_owned();
    until(&file, &format!("/situations/{id}"), |c| {
        c["situation"]["state"] == "shown"
    });
    let (code, ran) = post(&file, &format!("/situations/{id}/futures"), &json!({}));
    assert_eq!(code, 200, "{ran}");
    let view_path = format!("/view/compare/{id}/futures");
    let view = until(&file, &view_path, |v| v["rows"][0]["state"] == "done");
    assert!(
        view["withheld"]
            .as_str()
            .unwrap()
            .contains("your own guess first"),
        "{view}"
    );
    let row = view["rows"][0].as_object().unwrap();
    for found in ["says", "shares", "order"] {
        assert!(
            !row.contains_key(found),
            "{found} is sent before your guess: {view}"
        );
    }

    // Once you answer, the row says what it found.
    let (code, answered) = post(
        &file,
        &format!("/situations/{id}/guess"),
        &json!({"answer": "likely"}),
    );
    assert_eq!(code, 200, "{answered}");
    let (_, view) = read(&file, &view_path);
    assert_eq!(view["withheld"], Value::Null, "{view}");
    assert_eq!(view["rows"][0]["says"]["says"], "no_lead", "{view}");
}

/// Issue 329: a person who speaks through a model and has not passed holds back what the
/// futures found. The screen names them by their card. The terminal's and the agent's
/// card does not check what is kept on this machine, so it keeps the identifier.
#[test]
fn a_person_who_holds_the_futures_back_is_named_by_their_card_on_the_screen_only() {
    let clock = clock();
    let root = people_folder("futures-named", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let (code, fresh) = post(&file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{fresh}");
    let id = fresh["raised"][0].as_str().unwrap().to_owned();
    let path = format!("/situations/{id}");
    let card = until(&file, &path, |c| c["situation"]["state"] == "shown");
    let who = card["situation"]["subject"].as_str().unwrap();
    let job = card["situation"]["job"].as_str().unwrap();

    // The run set as one in which they spoke through a model. No model is called.
    let db = Db::open(&root).unwrap();
    let changed = db
        .write_sql(|tx| {
            tx.execute(
                "UPDATE advisor_run_sets
                 SET plan = json_set(plan, '$.frame.setup.behaviours[0].form', 'voice')
                 WHERE job = ? AND json_type(plan, '$.frame.setup.behaviours[0].form') = 'text'",
                [job],
            )
        })
        .unwrap();
    assert_eq!(changed, 1);
    let mut world = wire::world(&db).unwrap();
    let mut entity = world.entities.remove(&EntityId::new(who)).unwrap();
    let name = kernel::nouns::Value::Text("Noor Haddad".into());
    entity.stated.insert("name".into(), name);
    db.put_entity(&entity, clock.now()).unwrap();

    let (_, view) = read(&file, &format!("/view/compare/{id}/futures"));
    let why = view["withheld"]
        .as_str()
        .unwrap_or_else(|| panic!("{view}"));
    assert!(why.starts_with("Noor Haddad · "), "{why}");
    let (_, card) = read(&file, &path);
    let why = card["withheld"]
        .as_str()
        .unwrap_or_else(|| panic!("{card}"));
    assert!(why.starts_with(&format!("{who}: ")), "{why}");
    assert!(!card.to_string().contains("Noor Haddad"), "{card}");
}
