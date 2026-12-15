//! Issue #127 over real HTTP, on a server started in this process with a clock that moves
//! only when told: an invented mailbox replayed through `POST /add`, and an invented
//! hand-off through `POST /ingest`. The scheduled situations and delivery jobs run as the
//! scheduler runs them. Today lists an ask as something you owe on arrival
//! (`GET /view/today`); when its two days pass unanswered it raises a situation
//! (`GET /situations`); a message you sent that got no reply raises a check-in
//! (`GET /checkins`).
//!
//! The world is the people pack and its invented people, with no records of its own. No
//! run calls a model.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use advisor::delivery::{Note, Notify};
use ingest::Unwired;
use kernel::nouns::Time;
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{JobContext, ManualClock};
use serde_json::{Value, json};
use server::{ServerFile, wire};
use store::Db;
use support::*;

const YOU: &str = "sam@example.invalid";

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

/// A data folder with the people pack and its invented people, and no records.
fn people(name: &str) -> PathBuf {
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
    root
}

/// Shows nothing.
#[derive(Default)]
struct Quiet;

impl Notify for Quiet {
    fn send(&self, _: &Note) -> Result<(), String> {
        Ok(())
    }
}

/// The scheduled situations pass, then delivery, once each, as the scheduler runs them.
fn tick(root: &Path, now: Time) {
    let db = Db::open(root).unwrap();
    let pass = server::situations::jobs().jobs.remove(0);
    (pass.run)(&JobContext::new(&db, now)).unwrap();
    let deliver = server::delivery::jobs::<Quiet>().jobs.remove(0);
    (deliver.run)(&JobContext::new(&db, now)).unwrap();
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Unwired>(),
        server::situations::routes::<Unwired>(),
        server::commitments_routes::routes(),
        server::delivery::routes(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]))
}

fn read(file: &ServerFile, path: &str) -> Value {
    let (code, body) = get(file, path);
    assert_eq!(code, 200, "{path}: {body}");
    serde_json::from_str(&body).unwrap()
}

/// Whom each item Today lists as yours to do is owed to.
fn owed(file: &ServerFile) -> Vec<String> {
    read(file, "/view/today")["items"]["you_owe"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            assert_eq!(i["owner"]["kind"], "you", "{i}");
            i["to"]["entity"].as_str().unwrap_or("?").to_owned()
        })
        .collect()
}

/// Each open situation's trigger and subject.
fn situations(file: &ServerFile) -> Vec<(String, String)> {
    read(file, "/situations")["situations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["situation"]["trigger"].as_str().unwrap().to_owned(),
                c["situation"]["subject"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// Each check-in a trigger raised: its trigger and subject.
fn check_ins(file: &ServerFile) -> Vec<(String, String)> {
    read(file, "/checkins")["check_ins"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "trigger")
        .map(|c| {
            (
                c["trigger"].as_str().unwrap().to_owned(),
                c["subject"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_owned(), b.to_owned())
}

#[test]
fn a_hand_off_leaves_rule_misses_for_the_next_budgeted_model_read() {
    use advisor::situations::Advisor;
    use advisor::situations::asks::{Ask, MODEL_READS, Recognise, You};
    use commitments::extract::Failed;
    use commitments::records::Record;

    // Replay an exhausted daily budget, then a model returning no asks.
    struct Replay {
        spent: bool,
    }
    impl Recognise for Replay {
        fn recognise(&self, _: &Record, _: &You) -> Result<Vec<Ask>, Failed> {
            if self.spent {
                Err(Failed::Stop("daily budget".into()))
            } else {
                Ok(vec![])
            }
        }
    }

    let root = people("hand-off-budget");
    let now = t("2026-11-30T12:00:00Z");
    let running = serve(&root, &Arc::new(ManualClock::new(now)));
    let file = running.info();
    for change in [
        json!({"action":"add","source":"chat"}),
        json!({"action":"allow","source":"chat","on":"all"}),
    ] {
        let (code, body) = send_json(file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{body}");
    }
    let count = MODEL_READS + 1;
    let mut records = (0..count)
        .map(|n| {
            json!({
                "type":"message", "native_id":n.to_string(), "source_ts":"2026-11-30T11:00:00Z",
                "sender_id":"tomas", "body_text":format!("Survey note {n}.")
            })
        })
        .collect::<Vec<_>>();
    records.push(
        json!({"type":"message", "native_id":"auto", "source_ts":"2026-11-30T11:01:00Z",
        "sender_id":"tomas", "automated":true, "body_text":"Can you confirm receipt?"}),
    );
    let page = json!({"source":"chat", "account_id":"sam", "records":records});
    let (code, receipt) = send_json(file, "POST", "/ingest", &page);
    assert_eq!(code, 200, "{receipt}");
    assert_eq!(
        receipt["pass"],
        json!({"records":count, "model_reads":"next_scheduled_run"})
    );
    assert_eq!(read(file, "/view/today")["pendingRecords"], count);
    eventually("the rule reads the hand-off", || {
        read(file, "/view/today")["pendingRecords"] == 0
    });
    assert!(owed(file).is_empty());
    let (_, replay) = send_json(file, "POST", "/ingest", &page);
    assert_eq!(replay["counts"]["unchanged"], count + 1);
    assert!(replay.get("pass").is_none());
    assert_eq!(read(file, "/view/today")["pendingRecords"], 0);

    let db = running.shared().db();
    let world = wire::world(db).unwrap();
    let a = Advisor::new(db, &world, vec![]).unwrap();
    let stopped = a.read_asks(Some(&Replay { spent: true }), now).unwrap();
    assert!(stopped.stopped);
    assert_eq!((stopped.by_rule, stopped.by_model), (0, 0));
    let later = || {
        a.read_asks(Some(&Replay { spent: false }), now)
            .unwrap()
            .by_model
    };
    assert_eq!([later(), later(), later()], [MODEL_READS, 1, 0]);
}

/// #188, point 1, in the order World asks for: the records come first, and the person is
/// added from them.
#[test]
fn adding_a_person_reads_the_asks_already_stored_from_them() {
    let root = people("asks-before-person");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Unwired>(),
        server::situations::routes::<Unwired>(),
        server::commitments_routes::routes(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
        server::intake_routes::routes(server::context_items::ContextItems::Absent),
    ]));
    let file = running.info();
    let post = |path: &str, body: Value| {
        let (code, reply) = send_json(file, "POST", path, &body);
        assert_eq!(code, 200, "{body} → {reply}");
        reply
    };
    post("/scope", json!({"action":"add","source":"chat"}));
    post(
        "/scope",
        json!({"action":"allow","source":"chat","on":"all"}),
    );
    let said = |id: &str, from: &str, machine: bool, text: &str| {
        json!({"type":"message", "native_id":id, "source_ts":"2026-11-30T09:00:00Z",
            "thread_id":format!("dm-{from}"), "sender_id":from, "is_from_self":from == YOU,
            "automated":machine, "recipients":{"to":[if from == YOU { "wren" } else { YOU }], "cc":[]},
            "body_text":text})
    };
    let ask = "Can you check the trailer lights before Saturday?";
    let mut old = said("7", "wren", false, ask);
    old["source_ts"] = json!("2026-11-01T09:00:00Z");
    let receipt = post(
        "/ingest",
        json!({"source":"chat", "account_id":YOU, "records":[
            said("1", "wren", false, "The trailer is back in the yard."),
            said("2", "wren", false, ask),
            said("3", "wren", true, ask),
            said("4", "ode", false, "The oars arrived."),
            said("5", "ode", false, ask),
            said("6", YOU, false, "Thanks, I saw it."),
            old,
        ]}),
    );
    // Neither sender is in World, so no pass was due, and none is now.
    assert!(receipt.get("pass").is_none(), "{receipt}");
    let pending = || read(file, "/view/today")["pendingRecords"].clone();
    assert_eq!(pending(), 0);
    assert!(owed(file).is_empty());

    let drafts = post("/intake", json!({"action":"list"}));
    let draft = |name: &str| {
        let rows = drafts.as_array().unwrap();
        let row = rows.iter().find(|d| d["input"]["name"] == name);
        row.unwrap_or_else(|| panic!("{drafts}"))["id"].clone()
    };
    post("/intake", json!({"action":"confirm","id":draft("wren")}));
    // Today counts the two messages Wren wrote: not the machine's, not yours, not Ode's,
    // and not one too old to be read for an ask.
    assert_eq!(pending(), 2);
    eventually("Today lists the ask Wren sent earlier", || {
        owed(file) == ["wren"] && pending() == 0
    });

    // With nothing stored from someone, adding them leaves nothing to read.
    let draft = post(
        "/intake",
        json!({"action":"draft", "input":{
        "mode":"person", "name":"Ines Vale", "kind":"person", "sentence":"Ines keeps the yard keys.",
        "answers":["I asked for the keys.", "When the yard was shut", "Opened it", "ines-vale", "chat"],
        "from":"", "to":""}}),
    );
    post("/intake", json!({"action":"confirm","id":draft["id"]}));
    assert_eq!(pending(), 0);
    running.stop();
}

#[test]
fn sentences_2_and_5_a_replayed_mailbox_owes_the_ask_at_once_and_raises_both_triggers() {
    let root = people("asks-mailbox");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let add = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/mail")
            .join(name);
        json!({"path": path.display().to_string(), "format": "mbox", "source": "mail",
               "me": [YOU], "account": YOU})
    };

    // The mailbox replayed as it arrived: the first day's mail.
    let (code, added) = send_json(&file, "POST", "/add", &add("asks.mbox"));
    assert_eq!(code, 200, "{added}");
    assert_eq!(added["counts"]["added"], 3, "{added}");

    // On arrival: Maya's ask is owed at once; the thank-you is not. Nothing is raised yet.
    let arrival = t("2026-11-30T12:00:00Z");
    tick(&root, arrival);
    assert_eq!(owed(&file), vec!["maya"]);
    assert_eq!(situations(&file), Vec::<(String, String)>::new());
    assert_eq!(check_ins(&file), Vec::<(String, String)>::new());

    // Two days on, the mail since: a notice, so the ask went unanswered and the boat
    // message got no reply.
    let later = t("2026-12-02T12:00:00Z");
    clock.set(later);
    let (code, again) = send_json(&file, "POST", "/add", &add("asks-later.mbox"));
    assert_eq!(code, 200, "{again}");
    assert_eq!(again["counts"]["added"], 1, "{again}");
    tick(&root, later);
    assert_eq!(
        situations(&file),
        vec![pair("people/unanswered_ask-v1", "maya")]
    );
    assert_eq!(check_ins(&file), vec![pair("people/no_reply-v1", "maya")]);
    assert_eq!(owed(&file), vec!["maya"]);

    running.stop();
}

#[test]
fn sentence_2_a_hand_off_raises_both_triggers_end_to_end() {
    let root = people("asks-hand-off");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();

    for change in [
        json!({"action": "add", "source": "chat"}),
        json!({"action": "allow", "source": "chat", "on": "person", "value": "tomas"}),
    ] {
        let (code, body) = send_json(&file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{change} → {body}");
    }
    let page = |watermark: &str, records: Value| {
        json!({"source": "chat", "account_id": "sam",
               "cursor": {"position": watermark, "watermark": watermark},
               "records": records})
    };
    let first = page(
        "2026-11-30T12:00:00Z",
        json!([
            {"type": "message", "native_id": "c1", "source_ts": "2026-11-30T09:00:00Z",
             "thread_id": "boats", "sender_id": "tomas", "is_from_self": false,
             "recipients": {"to": ["sam", "ines"], "cc": []},
             "body_text": "@sam can you check the trailer lights before Saturday?"},
            {"type": "message", "native_id": "c2", "source_ts": "2026-11-30T09:05:00Z",
             "thread_id": "boats", "sender_id": "tomas", "is_from_self": false,
             "recipients": {"to": ["sam", "ines"], "cc": []},
             "body_text": "Can someone bring rope?"},
            {"type": "message", "native_id": "c3", "source_ts": "2026-11-30T10:00:00Z",
             "thread_id": "dm-tomas", "sender_id": "sam", "is_from_self": true,
             "recipients": {"to": ["tomas"], "cc": []},
             "body_text": "The new oars arrived."},
        ]),
    );
    let (code, done) = send_json(&file, "POST", "/ingest", &first);
    assert_eq!(code, 200, "{done}");
    let outcomes: Vec<&Value> = done["stored"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["outcome"])
        .collect();
    assert_eq!(outcomes, vec!["added", "added", "added"], "{done}");
    tick(&root, t("2026-11-30T12:00:00Z"));
    assert_eq!(owed(&file), vec!["tomas"]);
    assert_eq!(situations(&file), Vec::<(String, String)>::new());

    // The agent hands off again two days on, with nothing new.
    let later = t("2026-12-02T12:00:00Z");
    clock.set(later);
    let (code, done) = send_json(
        &file,
        "POST",
        "/ingest",
        &page("2026-12-02T12:00:00Z", json!([])),
    );
    assert_eq!(code, 200, "{done}");
    tick(&root, later);
    assert_eq!(
        situations(&file),
        vec![pair("people/unanswered_ask-v1", "tomas")]
    );
    assert_eq!(check_ins(&file), vec![pair("people/no_reply-v1", "tomas")]);

    running.stop();
}
