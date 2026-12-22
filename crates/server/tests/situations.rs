//! Package 4.2 over real HTTP, on a server started in this process with a clock that
//! moves only when told: `POST /recommend` syncs first when the last sync is over 30
//! minutes old (Build 17), runs the triggers (Build 1), plays the new situation's choices
//! in the background (Build 6) and shows it held back with no pick (Done when 2); a
//! situation from your own words (Build 3); `take` and `dismiss` (Builds 13 and 14); and
//! the scheduled pass that runs the triggers after every sync.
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
use kernel::nouns::{SourceId, Span, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, JobTable, Jobs, ManualClock, Scheduler, SeedState};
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

/// A data folder with the people pack, its people, its fortnight of records, and the
/// source "mail" read to `read_to`.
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
    root
}

/// A sync of one source that ended at `at`, as `ingest` records it.
fn synced_at(root: &Path, at: Time) {
    let db = Db::open(root).unwrap();
    let ingest::job::Claim::Taken(lease) =
        ingest::job::claim(&db, &SourceId::new("mail"), at).unwrap()
    else {
        panic!("no other sync runs");
    };
    ingest::job::finish(&db, lease, Ok(()), at).unwrap();
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::situations::routes::<ingest::Unwired>(),
    ]))
}

fn post(file: &ServerFile, path: &str, body: &Value) -> (u16, Value) {
    send_json(file, "POST", path, body)
}

fn read(file: &ServerFile, path: &str) -> (u16, Value) {
    let (code, body) = get(file, path);
    (code, serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// The situation once its choices have been played and it is shown.
fn shown(file: &ServerFile, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let (code, card) = read(file, &format!("/situations/{id}"));
        assert_eq!(code, 200, "{card}");
        if card["situation"]["state"] == "shown" {
            return card;
        }
        assert!(Instant::now() < deadline, "it was never shown: {card}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn recommend_syncs_first_raises_the_situation_and_shows_no_pick_until_one_is_earned() {
    let clock = clock();
    let root = people_folder("recommend", clock.now());
    synced_at(&root, clock.now().plus(Span(-10 * 60)));
    let running = serve(&root, &clock);
    let file = running.info().clone();

    let (code, none) = read(&file, "/situations");
    assert_eq!(code, 200, "{none}");
    assert_eq!(none["situations"], json!([]));

    let (code, fresh) = post(&file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{fresh}");
    assert_eq!(
        fresh["synced"],
        Value::Null,
        "a sync 10 minutes old is kept: {fresh}"
    );
    let raised = fresh["raised"].as_array().unwrap();
    assert_eq!(raised.len(), 1, "{fresh}");
    let id = raised[0].as_str().unwrap().to_owned();

    let card = shown(&file, &id);
    assert_eq!(card["situation"]["subject"], "tomas", "{card}");
    assert_eq!(card["situation"]["verdict"]["shown"], "held_back", "{card}");
    assert!(
        card["situation"]["verdict"]["choice"].is_null(),
        "no pick: {card}"
    );
    let choices = card["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 3, "{card}");
    let roles: Vec<&str> = choices.iter().filter_map(|c| c["role"].as_str()).collect();
    assert!(
        roles.contains(&"do_nothing") && roles.contains(&"ask_first"),
        "{roles:?}"
    );
    assert!(card["sensitivity"].is_string(), "{card}");
    assert!(
        card["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["untested"] == true),
        "{card}"
    );

    clock.advance(Span(21 * 60));
    let (code, stale) = post(&file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{stale}");
    assert!(
        stale["synced"].is_object(),
        "a sync 31 minutes old runs again first: {stale}"
    );
    assert_eq!(
        stale["raised"],
        json!([]),
        "one open situation per trigger and subject"
    );
    assert_eq!(stale["situations"].as_array().unwrap().len(), 1, "{stale}");
}

#[test]
fn the_scheduled_pass_and_recommend_at_once_raise_one_situation_and_play_it() {
    let clock = clock();
    let root = people_folder("at-once", clock.now());
    synced_at(&root, clock.now().plus(Span(-10 * 60)));
    let running = serve(&root, &clock);
    let file = running.info().clone();

    // The scheduler's clock and the route's clock read a few seconds apart, as they do
    // when the server starts and `recommend` is called at once.
    let mut calls = Vec::new();
    for i in 1..=3 {
        let root = root.clone();
        let now = clock.now().plus(Span(i));
        calls.push(std::thread::spawn(move || {
            let db = Db::open(&root).unwrap();
            let job = server::situations::jobs().jobs.remove(0);
            (job.run)(&schedule::JobContext::new(&db, now)).unwrap();
        }));
        let file = file.clone();
        calls.push(std::thread::spawn(move || {
            let (code, body) = post(&file, "/recommend", &json!({"wait_ms": 0}));
            assert_eq!(code, 200, "{body}");
        }));
    }
    for call in calls {
        call.join().unwrap();
    }
    let (code, all) = read(&file, "/situations");
    assert_eq!(code, 200, "{all}");
    let all = all["situations"].as_array().unwrap();
    assert_eq!(
        all.len(),
        1,
        "one open situation per trigger and subject: {all:?}"
    );
    let id = all[0]["situation"]["id"].as_str().unwrap().to_owned();
    let (_, card) = read(&file, &format!("/situations/{id}"));
    assert!(
        card["situation"]["note"].is_null() && card["situation"]["job"].is_string(),
        "its choices are played, not refused as a second raise: {card}"
    );
    shown(&file, &id);
}

#[test]
fn take_and_dismiss_answer_a_situation_and_your_words_open_one() {
    let clock = clock();
    let root = people_folder("take-dismiss", clock.now());
    synced_at(&root, clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();

    let (code, reply) = post(
        &file,
        "/recommend",
        &json!({"text": "Maya asked me to move our Thursday call", "wait_ms": 0}),
    );
    assert_eq!(code, 200, "{reply}");
    let described = reply["described"].as_str().unwrap().to_owned();
    let raised = reply["raised"][0].as_str().unwrap().to_owned();
    assert_eq!(reply["situations"].as_array().unwrap().len(), 2, "{reply}");
    let (code, d) = read(&file, &format!("/situations/{described}"));
    assert_eq!(code, 200);
    assert_eq!(d["situation"]["subject"], "maya", "{d}");

    let (code, refused) = post(&file, "/recommend", &json!({"about": "maya"}));
    assert_eq!(code, 400, "{refused}");
    let (code, refused) = post(&file, "/recommend", &json!({"text": "nobody I know"}));
    assert_eq!(code, 400, "{refused}");

    let (code, refused) = post(
        &file,
        &format!("/situations/{raised}/take"),
        &json!({"choice": "people/team_propose"}),
    );
    assert_eq!(code, 400, "{refused}");
    let (code, dismissed) = post(&file, &format!("/situations/{raised}/dismiss"), &json!({}));
    assert_eq!(code, 200, "{dismissed}");
    assert_eq!(dismissed["situation"]["state"], "dismissed");
    let (code, twice) = post(&file, &format!("/situations/{raised}/dismiss"), &json!({}));
    assert_eq!(code, 409, "{twice}");

    let (code, taken) = post(
        &file,
        &format!("/situations/{described}/take"),
        &json!({"choice": "people/person_ask_them"}),
    );
    assert_eq!(code, 200, "{taken}");
    assert_eq!(taken["situation"]["state"], "acted");
    assert_eq!(taken["situation"]["taken"]["by"], "you");
    let (code, again) = post(
        &file,
        &format!("/situations/{described}/take"),
        &json!({"choice": "other"}),
    );
    assert_eq!(code, 409, "{again}");

    let (code, plan) = post(
        &file,
        &format!("/situations/{described}/plan"),
        &json!({"cue": {"after": "1d"}, "ask": "Did Maya answer?", "expires": "2026-12-10T09:00:00Z"}),
    );
    assert_eq!(code, 200, "{plan}");
    assert_eq!(plan["choice"], "people/person_ask_them");

    let (code, missing) = read(&file, "/situations/sit-none");
    assert_eq!(code, 404, "{missing}");
    // Issue 324: what is wrong and why that can be, not a word from a log.
    let why = "No decision sit-none in this data folder. It may belong to another folder";
    assert!(missing.to_string().contains(why), "{missing}");
    let (code, triggers) = read(&file, "/triggers");
    assert_eq!(code, 200, "{triggers}");
    let unanswered = triggers["triggers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["trigger"] == "people/unanswered_ask-v1")
        .cloned()
        .unwrap();
    assert_eq!(unanswered["dismissed"], 1, "{unanswered}");
}

/// Issue #268: after a choice is taken, the compare view carries what the screen confirms
/// (the forecasts recorded and the date the app checks back) and, for ten minutes, the
/// time Undo is offered until. A choice undone leaves no forecast in the Ledger. Undo after
/// the window is refused with the reason.
#[test]
fn a_choice_undone_within_ten_minutes_leaves_no_forecast_in_the_ledger() {
    let clock = clock();
    let root = people_folder("undo", clock.now());
    synced_at(&root, clock.now());
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::situations::routes::<ingest::Unwired>(),
        server::screens::routes::<ingest::Unwired>(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let file = running.info().clone();
    let (code, reply) = post(
        &file,
        "/recommend",
        &json!({"text": "Maya asked me to move our Thursday call", "wait_ms": 0}),
    );
    assert_eq!(code, 200, "{reply}");
    let id = reply["described"].as_str().unwrap().to_owned();
    shown(&file, &id);
    let forecasts = || {
        let (code, view) = read(&file, "/view/ledger");
        assert_eq!(code, 200, "{view}");
        let data = &view["panels"]["forecasts"]["data"];
        let reasons: Vec<&Value> = data["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r.get("reason"))
            .collect();
        assert!(!reasons.contains(&&json!("not taken")), "{reasons:?}");
        data["page"]["total"].as_u64().unwrap()
    };
    let compare = || {
        let (code, view) = read(&file, &format!("/view/compare/{id}"));
        assert_eq!(code, 200, "{view}");
        view
    };
    let before = forecasts();

    let (code, taken) = post(
        &file,
        &format!("/situations/{id}/take"),
        &json!({"choice": "people/person_ask_them"}),
    );
    assert_eq!(code, 200, "{taken}");
    let committed = taken["situation"]["committed"].as_array().unwrap().len() as u64;
    assert!(committed > 0, "{taken}");
    assert_eq!(forecasts(), before + committed);
    let view = compare();
    let shown_taken = &view["taken"];
    assert_eq!(shown_taken["forecasts"], json!(committed), "{view}");
    assert_eq!(
        shown_taken["undoUntil"],
        json!(clock.now().plus(Span(600)).to_string())
    );
    let checks_back = shown_taken["checksBack"].as_str().unwrap();
    assert!(t(checks_back) > clock.now(), "{checks_back}");

    clock.advance(Span(9 * 60));
    let (code, undone) = post(&file, &format!("/situations/{id}/undo"), &json!({}));
    assert_eq!(code, 200, "{undone}");
    assert_eq!(undone["situation"]["state"], "shown");
    assert_eq!(forecasts(), before, "no forecast of the undone choice");
    let view = compare();
    assert_eq!(
        (&view["open"], &view["taken"]),
        (&json!(true), &Value::Null)
    );

    let (code, taken) = post(
        &file,
        &format!("/situations/{id}/take"),
        &json!({"choice": "other"}),
    );
    assert_eq!(code, 200, "{taken}");
    assert_eq!(
        compare()["taken"]["checksBack"],
        Value::Null,
        "nothing forecast"
    );
    clock.advance(Span(601));
    assert_eq!(compare()["taken"]["undoUntil"], Value::Null, "it stands");
    let (code, refused) = post(&file, &format!("/situations/{id}/undo"), &json!({}));
    assert_eq!(code, 409, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("ten minutes"),
        "{refused}"
    );
}

/// Issue #255, sentence 1: either take route keeps one optional stop line and the day to
/// ask it, read in the machine's time zone, with the decision record; Compare reads it
/// back. A day already past is refused, and the choice is not taken.
#[test]
fn a_stop_line_is_taken_with_the_choice_and_shown_with_it() {
    use advisor::delivery::clock;
    use jiff::tz::TimeZone;
    let clock = clock();
    let root = people_folder("stop", clock.now());
    synced_at(&root, clock.now());
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::situations::routes::<ingest::Unwired>(),
        server::screens::routes::<ingest::Unwired>(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let file = running.info().clone();
    let (code, reply) = post(
        &file,
        "/recommend",
        &json!({"text": "Maya asked me to move our Thursday call", "wait_ms": 0}),
    );
    assert_eq!(code, 200, "{reply}");
    let id = reply["described"].as_str().unwrap().to_owned();
    shown(&file, &id);
    let zone = TimeZone::system();
    let today = clock::date(&zone, clock.now());
    let day = today.tomorrow().unwrap().tomorrow().unwrap();
    let line = "Maya has not confirmed the new time by Friday";
    let compare = || {
        let (code, view) = read(&file, &format!("/view/compare/{id}"));
        assert_eq!(code, 200, "{view}");
        view
    };

    let past = today.yesterday().unwrap().to_string();
    let (code, refused) = post(
        &file,
        &format!("/situations/{id}/take"),
        &json!({"choice": "people/person_ask_them", "stop": {"line": line, "on": past}}),
    );
    assert_eq!(code, 400, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("passed"),
        "{refused}"
    );
    assert_eq!(compare()["taken"], Value::Null, "not taken");

    let (code, taken) = post(
        &file,
        &format!("/situations/{id}/take"),
        &json!({"choice": "people/person_ask_them", "stop": {"line": line, "on": day.to_string()}}),
    );
    assert_eq!(code, 200, "{taken}");
    let on = clock::start_of(&zone, day).to_string();
    assert_eq!(
        compare()["taken"]["stop"],
        json!({"line": line, "on": on}),
        "kept with the record"
    );

    let (code, undone) = post(&file, &format!("/situations/{id}/undo"), &json!({}));
    assert_eq!(code, 200, "{undone}");
    let (code, taken) = post(
        &file,
        &format!("/decision/{id}/take"),
        &json!({"choice": "people/person_ask_them", "methods": [], "stop": {"line": line, "on": day.to_string()}}),
    );
    assert_eq!(code, 200, "{taken}");
    assert_eq!(compare()["taken"]["stop"], json!({"line": line, "on": on}));
}

/// Issue #272, sentences 4 and 5: the Ledger's forecast that you will act is marked as
/// about you, apart from forecasts about the world, and it is no longer open once you take
/// or dismiss the decision, with no wait for the scheduled settle.
#[test]
fn the_forecast_that_you_will_act_closes_when_you_take_or_dismiss_the_decision() {
    let clock = clock();
    let root = people_folder("act-closes", clock.now());
    synced_at(&root, clock.now());
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::situations::routes::<ingest::Unwired>(),
        server::screens::routes::<ingest::Unwired>(),
    ]));
    let file = running.info().clone();
    let (code, reply) = post(
        &file,
        "/recommend",
        &json!({"text": "Maya asked me to move our Thursday call", "wait_ms": 0}),
    );
    assert_eq!(code, 200, "{reply}");
    let described = reply["described"].as_str().unwrap().to_owned();
    let raised = reply["raised"][0].as_str().unwrap().to_owned();
    let yours = || {
        let (code, view) = read(&file, "/view/ledger");
        assert_eq!(code, 200, "{view}");
        let rows = view["panels"]["forecasts"]["data"]["rows"]
            .as_array()
            .unwrap();
        let mut results: Vec<String> = rows
            .iter()
            .filter(|r| r["about"] == "you")
            .map(|r| {
                assert_eq!(
                    r["text"],
                    "Will you act on this suggestion by the deadline?"
                );
                r["result"].as_str().unwrap().to_owned()
            })
            .collect();
        results.sort();
        results
    };
    assert_eq!(yours(), ["open", "open"], "one for each decision");
    // Two rows ask the same thing, so each names its decision. Your own words stay on the
    // screen: the agent and the export read the same rows without them.
    let (_, view) = read(&file, "/view/ledger");
    let mut named: Vec<&str> = view["panels"]["forecasts"]["data"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["about"] == "you")
        .map(|r| r["context"].as_str().unwrap())
        .collect();
    named.sort_unstable();
    assert_eq!(
        named,
        [
            "“A request is waiting for your reply.” · Tomas",
            "“Maya asked me to move our Thursday call” · Maya"
        ]
    );
    let (_, export) = read(&file, "/export/ledger.json");
    assert!(
        !export.to_string().contains("Thursday call"),
        "your words stay on the screen: {export}"
    );

    clock.advance(Span(60));
    let (code, dismissed) = post(&file, &format!("/situations/{raised}/dismiss"), &json!({}));
    assert_eq!(code, 200, "{dismissed}");
    assert_eq!(yours(), ["no", "open"]);
    let (code, taken) = post(
        &file,
        &format!("/situations/{described}/take"),
        &json!({"choice": "other"}),
    );
    assert_eq!(code, 200, "{taken}");
    assert_eq!(yours(), ["no", "yes"], "not open after a choice is taken");
}

/// The Ledger names the choice you took in your words. Its export, which the terminal and
/// an agent can read, keeps the pack's.
#[test]
fn the_choice_you_took_is_in_your_words_on_the_ledger_and_not_in_its_export() {
    let clock = clock();
    let root = people_folder("choice-words", clock.now());
    synced_at(&root, clock.now());
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::situations::routes::<ingest::Unwired>(),
        server::screens::routes::<ingest::Unwired>(),
    ]));
    let file = running.info().clone();
    let words = json!({"text": "Should I ask Maya for the notes today or wait?", "wait_ms": 0});
    let (code, reply) = post(&file, "/recommend", &words);
    assert_eq!(code, 200, "{reply}");
    let described = reply["described"].as_str().unwrap();
    clock.advance(Span(60));
    let take = format!("/situations/{described}/take");
    let (code, taken) = post(&file, &take, &json!({"choice": "people/person_send_now"}));
    assert_eq!(code, 200, "{taken}");

    let line = |path| read(&file, path).1["panels"]["detection"]["data"]["text"].to_string();
    let shown = line("/view/ledger");
    assert!(shown.contains("Ask Maya for the notes today"), "{shown}");
    let exported = line("/export/ledger.json");
    assert!(exported.contains("send them the message now"), "{exported}");
}

/// Issue #134: one ask put to candidates, each shown with their share of runs, and
/// taking one commits forecasts about that one only.
#[test]
fn one_ask_put_to_candidates_shows_each_and_taking_one_commits_only_theirs() {
    let clock = clock();
    let root = people_folder("candidates", clock.now());
    synced_at(&root, clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let ask = "Who should review the storage budget draft?";

    for body in [
        json!({"candidates": ["maya", "tomas"]}),
        json!({"text": ask, "about": "maya", "candidates": ["maya", "tomas"]}),
        json!({"text": ask, "candidates": ["maya"]}),
    ] {
        let (code, refused) = post(&file, "/recommend", &body);
        assert_eq!(code, 400, "{body}: {refused}");
    }
    let (code, reply) = post(
        &file,
        "/recommend",
        &json!({"text": ask, "candidates": ["maya", "tomas"], "wait_ms": 0}),
    );
    assert_eq!(code, 200, "{reply}");
    let id = reply["described"].as_str().unwrap().to_owned();
    let card = shown(&file, &id);
    let maya = "people/person_ask_them@maya";
    let tomas = "people/person_ask_them@tomas";
    let names: Vec<&str> = card["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["choice"].as_str().unwrap())
        .collect();
    assert_eq!(names, [maya, tomas], "{card}");
    for c in card["choices"].as_array().unwrap() {
        assert!(c["lead"]["share"].is_number(), "a share for each: {c}");
    }
    let record = &card["situation"]["choices"][1]["candidate"];
    assert_eq!(
        (&record["asks"], &record["replied"]),
        (&json!(1), &json!(0)),
        "{card}"
    );

    let (code, taken) = post(
        &file,
        &format!("/situations/{id}/take"),
        &json!({"choice": tomas}),
    );
    assert_eq!(code, 200, "{taken}");
    let s = &taken["situation"];
    assert_eq!(s["forecasts"][tomas], "committed", "{s}");
    assert_eq!(s["forecasts"][maya], "void", "{s}");
    let committed = s["committed"].as_array().unwrap();
    assert!(!committed.is_empty(), "{s}");
    let ledger =
        scoring::ledger::Ledger::read(&Db::open(&root).unwrap(), Time(i64::MAX / 4)).unwrap();
    for f in ledger.forecasts() {
        if committed.iter().any(|c| c == f.id.as_str()) {
            assert_eq!(f.question.subject.as_str(), "tomas", "{:?}", f.question);
        }
    }
}

#[test]
fn the_scheduled_pass_raises_and_shows_situations_after_the_sync() {
    let root = people_folder("scheduled", clock().now());
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let job = server::situations::jobs().jobs.remove(0);
    assert_eq!(
        job.stage,
        schedule::Stage::Sync,
        "it runs in the sync stage"
    );
    let now = clock().now();
    (job.run)(&schedule::JobContext::new(&db, now)).unwrap();
    let advisor = advisor::situations::Advisor::new(&db, &world, Vec::new()).unwrap();
    let all = advisor.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(
        all[0].state,
        advisor::situations::State::Shown,
        "its choices played and shown in the same pass"
    );
}

#[test]
fn a_stop_ends_the_scheduled_pass_between_two_runs_and_the_next_start_shows_the_situation() {
    let now = clock().now();
    let root = people_folder("stop-between-runs", now);
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let advisor = advisor::situations::Advisor::new(&db, &world, Vec::new()).unwrap();
    let table = JobTable::new(&db);
    let seeds = || {
        let queue = table.queue().unwrap();
        queue
            .first()
            .map(|set| (set.done, set.running, set.queued))
            .unwrap_or_default()
    };
    let scheduler = Scheduler::new(Jobs::new(vec![server::situations::jobs()]).unwrap());
    scheduler.start(&db, now).unwrap();

    // The server is asked to stop while the third run plays.
    scheduler
        .run_due_until(&db, now, &|| seeds().0 >= 3)
        .unwrap();
    let (done, running, queued) = seeds();
    assert_eq!((done, running), (3, 0), "the run in hand is kept");
    assert!(queued > 0, "the rest wait");
    let state = advisor.situations().unwrap()[0].state;
    assert_eq!(state, advisor::situations::State::Raised);

    // The next start plays the rest and shows it: one situation, each run played once.
    let set = table.queue().unwrap()[0].id.clone();
    let restart = now.plus(Span(60));
    table.resume().unwrap();
    scheduler.start(&db, restart).unwrap();
    scheduler.run_due(&db, restart).unwrap();
    let all = advisor.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].state, advisor::situations::State::Shown);
    for seed in table.seeds(&set).unwrap() {
        assert_eq!((seed.state, seed.tries), (SeedState::Done, 1), "{seed:?}");
    }
}

// #192. Drafting is local, installing is explicit, and a choice with no
// effect must not take the place of "do nothing" or suppress the other runs.
#[test]
fn a_reviewed_move_needs_an_installed_pack_and_an_effect_to_earn_credit() {
    #[path = "../../learn/tests/support/mod.rs"]
    mod history;
    use scoring::ledger::PAST_FREQUENCY;

    let clock = clock();
    let root = people_folder("method-choice", clock.now());
    synced_at(&root, clock.now());
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::pack_routes::routes(),
        server::situations::routes::<ingest::Unwired>(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let file = running.info();
    let ok = |path: &str, body: Value| {
        let (status, reply) = post(file, path, &body);
        assert_eq!(status, 200, "{path}: {reply}");
        reply
    };
    let text = "Ask the reviewer what is still unclear before you escalate";
    let id = ok(
        "/methods",
        json!({"name":"Review guide","origin":"given","text":text}),
    )["first"]
        .clone();
    let request = json!({"ids":[id],"kind":"people/person"});
    assert_eq!(post(file, "/methods/pack", &request).0, 400);
    ok(
        &format!("/methods/{}", id.as_str().unwrap()),
        json!({"accept":true}),
    );
    let draft = ok("/methods/pack", request.clone());
    let dir = Path::new(draft["folder"].as_str().unwrap());
    assert!(!dir.starts_with(root.join("packs")));
    let people = load_pack(&pack(), &[]).unwrap();
    let pack = load_pack(dir, &[&people]).unwrap();
    assert_eq!(pack.manifest.uses, ["people"]);
    assert_eq!(pack.manifest.code.as_deref(), Some("none"));
    assert_eq!(pack.schema.choices.len(), 1);
    let choice = pack.schema.choices.values().next().unwrap();
    assert_eq!(choice.about, text);
    assert_eq!(choice.for_kind.as_str(), "people/person");
    assert_eq!(choice.change, kernel::nouns::Change::Nothing);
    assert!(choice.opens.is_empty());
    let key = choice.choice.as_str();
    let point = || read(file, "/methods").1["statements"][0].clone();
    assert_eq!(point()["state"], "note");
    assert_eq!(wire::packs(&root).unwrap().len(), 1);

    let install = || ok("/pack/add", json!({"folder":dir}));
    install();
    assert_eq!(point()["state"], "in_use");
    assert_eq!(post(file, "/methods/pack", &request).0, 400);
    let describe = |words: &str| {
        let reply = ok(
            "/recommend",
            json!({"text":words, "about":"maya", "wait_ms":0}),
        );
        let sid = reply["described"].as_str().unwrap();
        let card = shown(file, sid);
        assert_eq!(card["situation"]["state"], "shown");
        let (status, view) = read(file, &format!("/view/compare/{sid}"));
        assert_eq!(status, 200, "{view}");
        view
    };
    let first = describe("Is the review clear?");
    let choices = first["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 4);
    assert!(
        choices
            .iter()
            .any(|c| c["choice"] == key && c["role"] == "move" && c["opens"] == json!([]))
    );
    assert!(
        choices
            .iter()
            .any(|c| c["choice"] == "people/person_do_nothing" && c["role"] == "do_nothing")
    );
    assert_eq!(first["methods"][0]["choices"], json!([key]));
    let runs = first["shown"]["choices"].as_array().unwrap();
    assert_eq!(runs.len(), 3);
    assert!(runs.iter().all(|c| c["choice"] != key));
    let take = |view: &Value| {
        ok(
            &format!("/decision/{}/take", view["id"].as_str().unwrap()),
            json!({"choice":key,"methods":[id]}),
        );
        read(
            file,
            &format!("/situations/{}", view["id"].as_str().unwrap()),
        )
        .1["situation"]["committed"]
            .clone()
    };
    assert_eq!(take(&first), json!([]));
    // #193. Nothing was forecast, so there is no Ledger row, but the point was used.
    let used = point()["decisions"].clone();
    assert_eq!(used.as_array().unwrap().len(), 1, "{used}");
    assert_eq!(used[0]["id"], first["id"]);
    assert_eq!(used[0]["text"], "Is the review clear?");
    assert_eq!(used[0]["choice"], text);
    assert_eq!(used[0]["results"], json!([]));

    // The author supplies a real event and a shared question, then upgrades
    // the same pack. Only a checked use on a scored forecast counts.
    let path = fs::read_dir(dir.join("choices"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut edited: Value = serde_saphyr::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    edited["opens"] = json!(["people/replies_within-v1"]);
    edited["change"] = json!({"inject":[{"event":"people/question"}]});
    fs::write(&path, serde_saphyr::to_string(&edited).unwrap()).unwrap();
    install();
    let second = describe("What should we clarify?");
    assert_eq!(second["shown"]["choices"].as_array().unwrap().len(), 4);
    let committed = take(&second);
    assert_eq!(committed.as_array().unwrap().len(), 1);
    assert_eq!(point()["helped"], 0);
    let db = Db::open(&root).unwrap();
    let ledger = history::ledger(&db, clock.now());
    let f = ledger
        .forecasts()
        .iter()
        .find(|f| f.id.as_str() == committed[0])
        .unwrap();
    clock.advance(Span(1));
    let r = history::resolution(f, history::yes(), clock.now());
    let score = history::score(f, &r, 0.1, &[(PAST_FREQUENCY, 0.4)]);
    history::append(
        &db,
        clock.now(),
        vec![Row::Resolution(r), Row::Score(score)],
    );
    assert_eq!(point()["helped"], 1);
    assert_eq!(point()["harmed"], 0);
    // A second point manually linked to this choice holds a snapshot. It
    // must not be able to put an archived template back in the advisor.
    let other = ok(
        "/methods",
        json!({"name":"Other guide","origin":"given","text":"Move: Ask before escalating."}),
    );
    ok(
        &format!("/methods/{}", other["first"].as_str().unwrap()),
        json!({"accept":true,"target":key}),
    );
    ok("/pack/remove", json!({"pack":pack.manifest.pack}));
    assert_eq!(point()["state"], "note");
    let after = describe("Review it again?");
    assert!(
        !after["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["choice"] == key)
    );
}

#[test]
fn an_ask_received_a_week_ago_does_not_claim_the_age_of_its_trigger() {
    // people/fixtures/world.yaml ev-06 is Tomas's unanswered ask on March 3 at noon.
    let clock = Arc::new(ManualClock::new(t("2026-03-10T12:00:00Z")));
    let root = people_folder("week-old-ask", clock.now());
    synced_at(&root, clock.now());
    let server = serve(&root, &clock);
    let file = server.info();
    let (code, fresh) = post(file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{fresh}");
    let id = fresh["raised"][0].as_str().unwrap();
    let s = &shown(file, id)["situation"];
    assert_eq!(s["subject"], "tomas");
    assert_eq!(s["text"], "A request is waiting for your reply.");
    server.stop();
}

#[test]
fn bundled_trigger_titles_read_as_sentences_even_later() {
    let mut issues = Vec::new();
    for name in ["people", "work", "money", "delivery"] {
        let dir = pack().parent().unwrap().join(name).join("triggers");
        for file in fs::read_dir(dir).unwrap().flatten() {
            let text = fs::read_to_string(file.path()).unwrap();
            let title = text.lines().find_map(|l| l.strip_prefix("text: ")).unwrap();
            if !title.starts_with(char::is_uppercase)
                || title.contains(" ago")
                || title.contains(" days")
                || !title.ends_with('.')
            {
                issues.push(title.to_owned());
            }
        }
    }
    assert!(issues.is_empty(), "{issues:#?}");
}

// #191. Exercise the real unanswered ask, a separate decision about the same
// kind, and the money pack. A hidden checkbox alone must not authorize a use.
#[test]
fn claims_follow_the_reviewed_tie_on_compare_and_take() {
    use advisor::{situations::Advisor, triggers};
    use intake::methods::{Library, Origin, Source};
    use kernel::nouns::EntityId;

    let clock = clock();
    let now = clock.now();
    let root = people_folder("method-ties", now);
    let money = pack().with_file_name("money");
    copy_dir(&money, &root.join("packs/money"));
    let db = Db::open(&root).unwrap();
    let pack = load_pack(&money, &[]).unwrap();
    for kind in pack.schema.kinds.values() {
        db.put_kind(kind, now).unwrap();
    }
    let account = EntityId::new("everyday");
    db.put_entity(&load_fixtures(&pack).unwrap().world.entities[&account], now)
        .unwrap();

    let world = wire::world(&db).unwrap();
    let advisor =
        Advisor::new(&db, &world, triggers::load(&wire::packs(&root).unwrap()).0).unwrap();
    let ask = advisor.pass(now).unwrap().raised.remove(0);
    let trigger = "people/unanswered_ask-v1";
    assert_eq!(advisor.situation(&ask).unwrap().trigger, trigger);
    let budget = advisor
        .describe("Check the balance?", Some(&account), now)
        .unwrap();
    let maya = advisor
        .describe("Ask Maya?", Some(&EntityId::new("maya")), now)
        .unwrap();
    let server = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let file = server.info();
    let compare = |id: &str| {
        let (code, view) = read(file, &format!("/view/compare/{id}"));
        assert_eq!(code, 200, "{view}");
        view["methods"].as_array().unwrap().clone()
    };
    let lib = Library::new(&db, now);
    let rows = lib
        .draft(Source {
            origin: Origin::Given,
            name: "Review notes".into(),
            text: "Claim: A quick reply helps.\nClaim: Dates help.\nMove: Ask for details.".into(),
        })
        .unwrap();
    let claim = &rows[0].id;
    let note = &rows[1].id;
    let accept = |id: &str, tie: Value| {
        post(
            file,
            &format!("/methods/{id}"),
            &json!({"accept":true,"tie":tie}),
        )
        .0
    };
    let retie =
        |id: &str, tie: Value| post(file, &format!("/methods/{id}/tie"), &json!({"tie":tie})).0;
    let tied = json!({"type":"trigger","id":trigger});
    assert_eq!(accept(claim, tied.clone()), 200);
    assert_eq!(accept(note, Value::Null), 200);
    let guidance = compare(&ask);
    assert_eq!(guidance.len(), 1, "{guidance:?}");
    assert_eq!(guidance[0]["id"], *claim);
    assert_eq!(guidance[0]["choices"].as_array().unwrap().len(), 3);
    assert!(compare(&budget.id).is_empty());
    assert!(compare(&maya.id).is_empty());
    // A point of any kind says where it applies (issue 337), so this move applies too.
    assert_eq!(accept(&rows[2].id, tied), 200);
    assert_eq!(compare(&ask).len(), 2);
    assert_eq!(retie(&rows[2].id, Value::Null), 200);
    assert_eq!(retie(note, json!({"type":"person","id":"everyday"})), 400);
    assert_eq!(retie(note, json!({"type":"trigger","id":"made/up"})), 400);
    assert_eq!(
        post(file, &format!("/methods/{claim}/tie"), &json!({})).0,
        422
    );
    assert_eq!(retie(note, json!({"type":"person","id":"maya"})), 200);
    assert_eq!(compare(&maya.id)[0]["id"], *note);
    assert_eq!(compare(&ask).len(), 1);
    let candidates = advisor
        .describe_candidates(
            "Who should review the draft?",
            &[EntityId::new("tomas"), EntityId::new("maya")],
            now,
        )
        .unwrap();
    let guidance = compare(&candidates.id);
    assert_eq!(guidance.len(), 1);
    assert_eq!(guidance[0]["id"], *note);
    assert_eq!(
        guidance[0]["choices"],
        json!(["people/person_ask_them@maya"])
    );

    assert_eq!(
        retie(claim, json!({"type":"kind","id":"money/account"})),
        200
    );
    assert_eq!(compare(&budget.id)[0]["id"], *claim);
    assert!(compare(&ask).is_empty());
    let (code, error) = post(
        file,
        &format!("/decision/{ask}/take"),
        &json!({
            "choice":"people/person_send_now", "methods":[claim]
        }),
    );
    assert_eq!(code, 400);
    assert_eq!(error["error"], "This guidance no longer applies");
    assert_eq!(
        retie(
            claim,
            json!({"type":"question","id":"people/replies_within-v1"})
        ),
        200
    );
    assert_eq!(compare(&ask)[0]["id"], *claim);
    assert!(compare(&budget.id).is_empty());
    // The timing question is shown as a spread, only on the active choices.
    assert_eq!(
        retie(
            claim,
            json!({"type":"question","id":"people/reply_after-v1"})
        ),
        200
    );
    assert_eq!(
        compare(&ask)[0]["choices"],
        json!(["people/person_send_now", "people/person_ask_them"])
    );
    assert_eq!(retie(claim, Value::Null), 200);
    assert!(compare(&ask).is_empty());
}

#[test]
fn comparison_orders_guidance_by_net_help_including_negative_records() {
    #[path = "../../learn/tests/support/mod.rs"]
    mod history;
    use advisor::{situations::Advisor, triggers};
    use intake::methods::{Library, Origin, Source};
    use scoring::ledger::PAST_FREQUENCY;
    let clock = clock();
    let now = clock.now();
    let root = people_folder("method-order", now);
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let advisor =
        Advisor::new(&db, &world, triggers::load(&wire::packs(&root).unwrap()).0).unwrap();
    let ask = advisor.pass(now).unwrap().raised.remove(0);
    let server = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let file = server.info();
    let lib = Library::new(&db, now);
    let rows = lib
        .draft(Source {
            origin: Origin::Given,
            name: "Trial".into(),
            text: "Claim: More context helps.\nClaim: Dates help.\nClaim: Shorter asks help."
                .into(),
        })
        .unwrap();
    for row in &rows {
        assert_eq!(
            post(
                file,
                &format!("/methods/{}", row.id),
                &json!({"accept":true,"tie":{"type":"kind","id":"people/person"}})
            )
            .0,
            200
        );
    }
    // The first and last each helped once, but the first also harmed twice.
    for i in 1..=3 {
        let f = history::forecast(
            history::REPLY,
            "tomas",
            now.plus(history::days(-i)),
            now,
            history::yes_no(0.5),
            vec![],
        );
        lib.used(&rows[0].id, &f.id).unwrap();
        if i == 1 {
            lib.used(&rows[2].id, &f.id).unwrap();
        }
        history::append(
            &db,
            now,
            history::scored(
                &f,
                history::yes(),
                now,
                if i == 1 { 0.1 } else { 0.6 },
                &[(PAST_FREQUENCY, 0.4)],
            ),
        );
    }
    let (code, view) = read(file, &format!("/view/compare/{ask}"));
    assert_eq!(code, 200, "{view}");
    let ids: Vec<_> = view["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [&rows[2].id, &rows[1].id, &rows[0].id]);
}

// #193. An invented guide with two chapters: three points in use, a note, a draft and a
// rejected point. One is used in a decision, whose Ledger row is on a later page.
#[test]
fn methods_count_a_guide_by_chapter_and_lead_to_the_decisions_that_used_a_point() {
    #[path = "../../learn/tests/support/mod.rs"]
    mod history;
    use advisor::situations::Advisor;
    use intake::methods::{Library, Origin, Source};
    use scoring::ledger::PAST_FREQUENCY;

    let clock = clock();
    let now = clock.now();
    let root = people_folder("method-used", now);
    synced_at(&root, now);
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let advisor = Advisor::new(&db, &world, vec![]).unwrap();
    let server = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::screens::routes::<ingest::Unwired>(),
        server::situations::routes::<ingest::Unwired>(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let file = server.info();
    // Its choices have played, so taking one commits their forecasts.
    let raise = |body: Value, id: fn(&Value) -> &Value| {
        let (code, reply) = post(file, "/recommend", &body);
        assert_eq!(code, 200, "{reply}");
        let id = id(&reply).as_str().unwrap().to_owned();
        shown(file, &id);
        id
    };
    let ask = raise(json!({"wait_ms":0}), |r| &r["raised"][0]);
    let maya = raise(
        json!({"text":"Ask Maya?","about":"maya","wait_ms":0}),
        |r| &r["described"],
    );
    let lib = Library::new(&db, now);
    let rows = lib
        .draft(Source {
            origin: Origin::Given,
            name: "Asking well".into(),
            text: "# Asking\n## Timing\nClaim: A quick reply helps.\nMove: Send it now.\n\
                   ## Wording\nClaim: Dates help.\n\
                   # Closing\n## Thanks\nClaim: Thanks help.\nMove: Ask once more.\nMove: Wait a week."
                .into(),
        })
        .unwrap();
    let review = |n: usize, body: Value| {
        let (code, reply) = post(file, &format!("/methods/{}", rows[n].id), &body);
        assert_eq!(code, 200, "{reply}");
    };
    let trigger = json!({"type":"trigger","id":"people/unanswered_ask-v1"});
    let kind = json!({"type":"kind","id":"people/person"});
    review(0, json!({"accept":true,"tie":trigger}));
    review(1, json!({"accept":true,"target":"people/person_send_now"}));
    review(2, json!({"accept":true}));
    review(3, json!({"accept":true,"tie":kind}));
    review(4, json!({"accept":false}));
    let methods = || {
        let (code, view) = read(file, "/methods");
        assert_eq!(code, 200, "{view}");
        view
    };
    let point = |n: usize| {
        let all = methods()["statements"].take();
        let all = all.as_array().unwrap();
        all.iter().find(|s| s["id"] == *rows[n].id).unwrap().clone()
    };
    let counts = |drafts, accepted, notes, rejected, used| {
        json!({"drafts":drafts,"accepted":accepted,"notes":notes,"rejected":rejected,
               "retired":0,"used":used})
    };
    let guides = methods()["guides"].take();
    assert_eq!(guides.as_array().unwrap().len(), 1);
    let guide = &guides[0];
    assert_eq!(
        (&guide["name"], &guide["origin"]),
        (&json!("Asking well"), &json!("given"))
    );
    assert_eq!(guide["counts"], counts(1, 3, 1, 1, 0));
    let chapters = guide["chapters"].as_array().unwrap();
    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[0]["chapter"], "Asking");
    assert_eq!(chapters[0]["counts"], counts(0, 2, 1, 0, 0));
    assert_eq!(chapters[1]["chapter"], "Closing");
    assert_eq!(chapters[1]["counts"], counts(1, 1, 0, 1, 0));
    // The rejected point counts, and is not listed.
    assert_eq!(
        chapters[1]["points"],
        json!([rows[3].id, rows[5].id]),
        "{guide}"
    );
    assert_eq!(point(0)["target"], trigger);
    assert_eq!(
        point(1)["target"],
        json!({"type":"choice","id":"people/person_send_now"})
    );
    assert_eq!(point(3)["target"], kind);
    for n in [2, 5] {
        assert_eq!(point(n)["target"], Value::Null);
    }

    let (code, reply) = post(
        file,
        &format!("/decision/{ask}/take"),
        &json!({"choice":"people/person_send_now","methods":[rows[0].id]}),
    );
    assert_eq!(code, 200, "{reply}");
    let used = point(0)["decisions"].clone();
    assert_eq!(used.as_array().unwrap().len(), 1, "{used}");
    assert_eq!(used[0]["id"], *ask);
    assert_eq!(used[0]["text"], "A request is waiting for your reply.");
    assert_eq!(used[0]["choice"], "send them the message now");
    let results = used[0]["results"].as_array().unwrap();
    let committed = advisor.situation(&ask).unwrap().committed;
    assert!(!committed.is_empty());
    assert_eq!(results.len(), committed.len());
    assert!(results.iter().all(|r| r["row"]["result"] == "open"));
    // It applied to the choice, and you did not tick it.
    assert_eq!(point(1)["decisions"], json!([]));
    assert_eq!(methods()["guides"][0]["counts"], counts(1, 3, 1, 1, 1));

    // A use recorded before decisions were kept with it still finds its decision.
    let taken = advisor.take(&maya, "people/person_send_now", now).unwrap();
    lib.used(&rows[1].id, &taken.committed[0]).unwrap();
    let earlier = point(1)["decisions"].clone();
    assert_eq!(earlier.as_array().unwrap().len(), 1, "{earlier}");
    assert_eq!(earlier[0]["id"], *maya);
    assert_eq!(earlier[0]["results"].as_array().unwrap().len(), 1);

    // The answer comes, and 70 later forecasts push the row off the first page.
    clock.advance(Span(1));
    let at = clock.now();
    let ledger = history::ledger(&db, at);
    let f = ledger
        .forecasts()
        .iter()
        .find(|f| f.id == committed[0])
        .unwrap();
    let r = history::resolution(f, history::yes(), at);
    let score = history::score(f, &r, 0.1, &[(PAST_FREQUENCY, 0.4)]);
    let later = (1..=70).map(|n| {
        let opened = at.plus(history::days(-n));
        Row::Forecast(history::forecast(
            history::REPLY,
            "tomas",
            opened,
            at,
            history::yes_no(0.5),
            vec![],
        ))
    });
    let answered = [Row::Resolution(r), Row::Score(score)];
    history::append(&db, at, answered.into_iter().chain(later).collect());
    let results = point(0)["decisions"][0]["results"].clone();
    let settled = results
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["row"]["result"] == "yes")
        .unwrap_or_else(|| panic!("{results}"));
    let address = settled["address"].as_str().unwrap();
    let (through, row) = address
        .strip_prefix("/ledger?through=")
        .and_then(|rest| rest.split_once("&row="))
        .unwrap_or_else(|| panic!("{address}"));
    let page = |query: &str| {
        let (code, view) = read(file, &format!("/view/ledger{query}"));
        assert_eq!(code, 200, "{view}");
        view["panels"]["forecasts"]["data"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                r["rowKey"]
                    .as_str()
                    .is_some_and(|k| k.split('.').next() == Some(row))
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    assert!(page("").is_empty(), "the newest page has only later ones");
    let mut at_address = page(&format!("?through={through}"));
    for row in &mut at_address {
        row.as_object_mut().unwrap().remove("context");
    }
    assert_eq!(at_address, [settled["row"].clone()]);
    server.stop();
}
