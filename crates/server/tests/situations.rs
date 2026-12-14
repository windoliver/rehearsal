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
    for e in &fixtures.events {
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
            (job.run)(&schedule::JobContext { db: &db, now }).unwrap();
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
    (job.run)(&schedule::JobContext { db: &db, now }).unwrap();
    let advisor = advisor::situations::Advisor::new(&db, &world, Vec::new()).unwrap();
    let all = advisor.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(
        all[0].state,
        advisor::situations::State::Shown,
        "its choices played and shown in the same pass"
    );
}

#[path = "../../learn/tests/support/mod.rs"]
mod history;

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
    assert_eq!(accept(&rows[2].id, tied), 400);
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
