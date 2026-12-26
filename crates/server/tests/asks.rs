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
use std::time::Duration;

use advisor::delivery::{Note, Notify};
use ingest::Unwired;
use kernel::nouns::{EntityId, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, JobContext, ManualClock};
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
        server::rehearse::routes::<Unwired, advisor::rehearse::Unwired>(),
        server::intake_routes::routes(server::context_items::ContextItems::Absent),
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

/// Issue #330: a shop's offers say how to unsubscribe and a building office writes to all
/// its residents. World offers the office and not the shop, until you say the shop is a
/// person, and Today lists what the office asks of you and not its notice.
#[test]
fn issue_330_an_offer_is_no_persons_mail_and_a_notice_is_nothing_you_owe() {
    let root = people("asks-offers");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Unwired>(),
        server::screens::routes::<Unwired>(),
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
    let mailbox = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mail/offers.mbox");
    let added = post(
        "/add",
        json!({"path": mailbox, "format": "mbox", "source": "mail", "me": [YOU], "account": YOU}),
    );
    assert_eq!(added["counts"]["added"], 6, "{added}");

    // Sources names the header each offer was marked for.
    let shop = "offers@lantern-shop.test";
    let automated = || read(file, "/view/sources")["panels"]["automated"]["data"]["rows"].clone();
    assert_eq!(
        automated(),
        json!([{"sender": shop, "records": "3", "readsAs": "automated", "yours": false,
                "why": "List-Unsubscribe-Post · List-Unsubscribe"}])
    );

    // World offers the office, whose mail carries neither header.
    let offered = || -> Vec<(String, Value)> {
        let drafts = post("/intake", json!({"action":"list"}));
        let drafts = drafts.as_array().unwrap().iter();
        drafts
            .map(|d| {
                (
                    d["input"]["from"].as_str().unwrap().to_owned(),
                    d["id"].clone(),
                )
            })
            .collect()
    };
    let office = offered();
    assert_eq!(office.len(), 1, "{office:?}");
    assert_eq!(office[0].0, "office@maple-court.test");

    // Added as a person, the office asks one thing of you, and its notice nothing.
    post("/intake", json!({"action":"confirm","id":office[0].1}));
    let asks = || -> Vec<String> {
        let today = read(file, "/view/today");
        let items = today["items"]["you_owe"].as_array().unwrap().iter();
        let mut asks: Vec<String> = items
            .map(|i| i["sentence"].as_str().unwrap().to_owned())
            .collect();
        asks.sort();
        asks
    };
    let yours = [
        "Could you bring the yard keys on Friday?",
        "Could you collect it from the office?",
    ];
    tick(&root, t("2026-11-30T12:00:00Z"));
    assert_eq!(asks(), yours);

    // Your word on the shop stands over its headers.
    post("/senders", json!({"sender": shop, "as": "person"}));
    assert_eq!(automated()[0]["readsAs"], "person");
    let people: Vec<String> = offered().into_iter().map(|(from, _)| from).collect();
    assert_eq!(people, [shop]);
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
             "body_text": "Did the new oars arrive?"},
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

/// Outlook quotes the earlier message under a reply with nothing before its lines. Every
/// place that shows or counts what Maya wrote leaves your own words out of it, and the
/// address that Outlook writes behind the words of a link.
#[test]
fn an_outlook_reply_is_shown_and_counted_in_its_authors_own_words() {
    let root = people("asks-outlook-reply");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let maya = "maya@example.invalid";
    for change in [
        json!({"action": "add", "source": "outlook"}),
        json!({"action": "allow", "source": "outlook", "on": "person", "value": maya}),
    ] {
        let (code, body) = send_json(&file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{change} → {body}");
    }
    let yours = "Hi Maya,\n\nCould you tell me whether the survey map is done yet?\n\nSam";
    let hers = "It is done. Can you print the map?\n\nMaya";
    let sent = hers.replace("map", "map<https://maps.example.invalid/7>");
    let reply = format!(
        "{sent}\n\n________________________________\n\nFrom: Sam Lee <{YOU}>\n\
         Sent: Sunday, November 29, 2026 9:00 AM\nTo: Maya Quill <{maya}>\n\
         Subject: Survey map\n\n{yours}"
    );
    let mail = |id: &str, at: &str, from: &str, to: &str, body: &str| {
        json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": "map",
               "sender_id": from, "is_from_self": from == YOU, "subject": "Survey map",
               "recipients": {"to": [to], "cc": []}, "body_text": body})
    };
    let page = |read_to: &str, records: Value| {
        json!({"source": "outlook", "account_id": YOU, "records": records,
               "cursor": {"position": read_to, "watermark": read_to}})
    };
    let mails = json!([
        mail("o1", "2026-11-29T09:00:00Z", YOU, maya, yours),
        mail("o2", "2026-11-30T09:00:00Z", maya, YOU, &reply),
    ]);
    let first = page("2026-11-30T12:00:00Z", mails);
    let (code, done) = send_json(&file, "POST", "/ingest", &first);
    assert_eq!(code, 200, "{done}");
    let record = done["stored"][1]["id"].as_str().unwrap();
    tick(&root, t("2026-11-30T12:00:00Z"));
    let list = read(&file, "/view/today")["items"]["you_owe"].clone();
    let owed: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["what"].as_str().unwrap())
        .collect();
    assert_eq!(owed, ["Can you print the map?"]);

    // The decision, once the ask has waited two days with no answer read.
    let later = t("2026-12-02T12:00:00Z");
    clock.set(later);
    let next = page("2026-12-02T12:00:00Z", json!([]));
    let (code, body) = send_json(&file, "POST", "/ingest", &next);
    assert_eq!(code, 200, "{body}");
    tick(&root, later);
    let today = read(&file, "/view/today");
    assert_eq!(today["cards"].as_array().unwrap().len(), 1, "{today}");
    assert_eq!(today["cards"][0]["quote"], hers);

    // Her card: the newest message, and how long her messages are.
    let card = read(&file, "/view/entity/maya");
    assert_eq!(card["overview"]["recent"][0]["body"], hers);
    let figures = card["panels"]["communicates"]["data"]["figures"].clone();
    let length = figures
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["label"] == "Mean message length")
        .unwrap();
    assert_eq!(length["value"], "9.0 words", "{figures}");
    // With no model connected nothing counts her replies, so no figure says there are none.
    let check = card["panels"]["fidelity"]["data"]["figures"].clone();
    assert_eq!(check, json!([{"label": "Test", "value": "Not tested yet"}]));

    running.stop();

    // What memory holds as hers. The server is stopped, so no job of its own is writing.
    let db = Db::open(&root).unwrap();
    server::remember::remember(&db, None, later).unwrap();
    let memory = memory::Memory::open(&db).unwrap();
    let line = memory.record_text(&record.into()).unwrap().unwrap();
    assert_eq!((line.from.as_str(), line.text.as_str()), ("maya", hers));
}

/// A folder that reads a source called "outlook", and a sender of pages to it.
fn reading<'a>(file: &'a ServerFile) -> impl Fn(&str, Value) -> Value + 'a {
    for change in [
        json!({"action": "add", "source": "outlook"}),
        json!({"action": "allow", "source": "outlook", "on": "all"}),
    ] {
        let (code, body) = send_json(file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{change} → {body}");
    }
    move |read_to, records| {
        let page = json!({"source": "outlook", "account_id": YOU, "records": records,
                          "cursor": {"position": read_to, "watermark": read_to}});
        let (code, done) = send_json(file, "POST", "/ingest", &page);
        assert_eq!(code, 200, "{done}");
        done
    }
}

/// The id of the ask Today lists in these words.
fn ask(file: &ServerFile, what: &str) -> String {
    let list = read(file, "/view/today")["items"]["you_owe"].clone();
    let found = list.as_array().unwrap().iter().find(|i| i["what"] == what);
    let found = found.unwrap_or_else(|| panic!("{what}: {list}"));
    found["id"].as_str().unwrap().to_owned()
}

/// What you see when you open a reply, without asking for it: what was said about the same
/// thing, what else is open between you, and when you meet next. Each is from a record,
/// and a message that only shares a word, quotes one or was written by a program is none.
#[test]
fn a_reply_opens_with_what_your_records_hold_about_it() {
    let root = people("worth-knowing");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let page = reading(&file);
    let maya = "maya@example.invalid";
    let mail = |id: &str, at: &str, from: &str, body: &str| {
        let to = if from == YOU { maya } else { YOU };
        json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": id,
               "sender_id": from, "is_from_self": from == YOU,
               "recipients": {"to": [to], "cc": []}, "body_text": body})
    };
    let meeting = |id: &str, title: &str, start: &str, with: &str| {
        json!({"type": "event", "native_id": id, "source_ts": "2026-11-20T09:00:00Z",
               "organiser": YOU, "title": title, "start": start, "end": start,
               "attendees": [with, YOU]})
    };
    let told = "The boat shed is dry again and the oars are back in their rack. We counted the \
                ropes twice, and both times one was missing. The relay budget went up to 40 \
                crates. Everything else on the autumn list can wait until the days are longer \
                and the quay is free again.";
    let approve = "Can you approve the relay budget today?";
    let keys = "The boat keys hang in the harbour office.";
    let where_are = "Maya, where are the keys to the boat?";
    // Two words that stand far apart in a long message are not about one thing, and an
    // entry of its list says nothing by itself.
    let list = "This is the autumn list for the shed. The relay goes to the hut on the hill, \
                where Kim waits for it. The lamps are cleaned and the blankets are folded. \
                The fence needs paint before the first snow. We have no budget for new ropes \
                this winter, so the old ones stay in use until the spring.\n\
                * Relay budget sheet\n* Shed plan";
    let mut records = vec![
        mail("told", "2026-11-20T09:00:00Z", "tomas", told),
        mail(
            "mine",
            "2026-11-22T09:00:00Z",
            YOU,
            "I sent the relay budget to the harbour.",
        ),
        mail("one", "2026-11-25T09:00:00Z", maya, "The relay is dry."),
        mail(
            "hut",
            "2026-11-25T10:00:00Z",
            "tomas",
            "The map is in the hut.",
        ),
        mail(
            "quotes",
            "2026-11-26T09:00:00Z",
            "tomas",
            "Fine by me.\n\nOn Wed, 25 Nov 2026 at 09:00, Sam wrote:\n> The relay budget is done.",
        ),
        mail("keys", "2026-11-26T10:00:00Z", "tomas", keys),
        mail("list", "2026-11-26T11:00:00Z", "tomas", list),
        mail(
            "blue",
            "2026-11-27T10:00:00Z",
            "tomas",
            "Maya painted her boat blue.",
        ),
        mail("sent", "2026-11-30T11:00:00Z", YOU, where_are),
        mail(
            "map",
            "2026-11-29T09:00:00Z",
            maya,
            "Could you send me the survey map by Friday?",
        ),
        mail("asked", "2026-11-30T09:00:00Z", maya, approve),
        mail("again", "2026-11-30T09:30:00Z", maya, approve),
        meeting("theirs", "Shelf check", "2026-12-01T10:00:00Z", "tomas"),
        meeting("next", "Harbour walk", "2026-12-02T10:00:00Z", maya),
        meeting("late", "Winter plans", "2026-12-20T10:00:00Z", maya),
    ];
    // The same conversation, before it: closer to the question, and out of date.
    let mut was = mail(
        "was",
        "2026-11-19T09:00:00Z",
        "tomas",
        "Please approve the relay budget of 30 crates.",
    );
    was["thread_id"] = json!("told");
    records.push(was);
    let mut report = mail(
        "report",
        "2026-11-27T09:00:00Z",
        "reports@example.invalid",
        "The relay budget report is ready.",
    );
    report["automated"] = json!(true);
    records.push(report);
    // Enough other mail for "relay" and "budget" to be rare words.
    records.extend((0..80).map(|n| {
        let at = format!("2026-11-1{}T0{}:00:00Z", n % 9, n % 7);
        mail(
            &format!("note-{n}"),
            &at,
            "tomas",
            &format!("Shelf {n} is dusted."),
        )
    }));
    page("2026-11-30T12:00:00Z", json!(records));
    tick(&root, clock.now());

    let item = ask(&file, approve);
    let opened = read(&file, &format!("/view/rehearse/maya?ask={item}"));
    let facts = opened["facts"].as_array().unwrap();
    let of = |kind: &str| -> Vec<&Value> { facts.iter().filter(|f| f["fact"] == kind).collect() };
    let said: Vec<(&str, &str)> = of("said")
        .iter()
        .map(|f| {
            let from = f["source"]["from"].as_str().unwrap();
            (from, f["text"].as_str().unwrap())
        })
        .collect();
    assert_eq!(
        said,
        [
            ("You", "I sent the relay budget to the harbour."),
            ("tomas", "The relay budget went up to 40 crates."),
        ]
    );
    let source = &of("said")[1]["source"];
    assert_eq!(source["at"], "2026-11-20T09:00:00Z", "{source}");
    assert!(
        source["record"].is_string() && source["source"] == "outlook",
        "{source}"
    );
    assert_eq!(of("said")[1]["shares"], json!(["relay", "budget"]));
    let open: Vec<&Value> = of("open").iter().map(|f| &f["what"]).collect();
    assert_eq!(open, ["Could you send me the survey map by Friday?"]);
    assert_eq!(of("open")[0]["way"], "you_owe");
    let meets: Vec<&Value> = of("meets").iter().map(|f| &f["title"]).collect();
    assert_eq!(meets, ["Harbour walk"]);

    // It stays beside the conversation once you have practised a line.
    let (code, turn) = send_json(
        &file,
        "POST",
        "/rehearse",
        &json!({"person": "maya", "ask": item, "draft": "I will look today."}),
    );
    assert_eq!(code, 200, "{turn}");
    let id = turn["rehearsal"].as_str().unwrap();
    let saved = read(&file, &format!("/view/rehearse/maya/{id}"));
    assert_eq!(saved["facts"], opened["facts"]);
    // An answer is not told to ask for something.
    assert_eq!(saved["turns"][0]["notes"], json!([]));
    // And it is for your screen: what a rehearsal hands to the terminal and your agent has
    // doors of its own to your records.
    assert!(turn.get("facts").is_none(), "{turn}");

    // What you write is about something too, also when nobody asked you anything. The same
    // words once you have sent them are no news.
    let practised = |body: Value| {
        let (code, turn) = send_json(&file, "POST", "/rehearse", &body);
        assert_eq!(code, 200, "{turn}");
        let id = turn["rehearsal"].as_str().unwrap();
        let saved = read(&file, &format!("/view/rehearse/maya/{id}"));
        let facts = saved["facts"].as_array().unwrap().iter();
        facts
            .filter(|f| f["fact"] == "said")
            .map(|f| f["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let found = practised(json!({"person": "maya", "draft": where_are}));
    assert_eq!(found, [keys]);
    // What was there for the ask stays first.
    let found = practised(json!({"person": "maya", "ask": item, "draft": where_are}));
    assert_eq!(found[2..], [keys], "{found:?}");
    assert_eq!(found[0], "I sent the relay budget to the harbour.");
    // A long message has two words in common with anything.
    let long = "The keys to the winter lamps are with Kim, who counted the crates, the ropes \
                and the blankets, painted the fence, fixed the pump and rowed the small boat.";
    let found = practised(json!({"person": "maya", "draft": long}));
    assert!(found.is_empty(), "{found:?}");
    // The hut and the blankets are in one message, and in no sentence of it together.
    let apart = "Is the hut out of blankets?";
    let found = practised(json!({"person": "maya", "draft": apart}));
    assert!(found.is_empty(), "{found:?}");

    // Tomas's map shares one word with this ask, and that is not the same thing.
    let map = ask(&file, "Could you send me the survey map by Friday?");
    let opened = read(&file, &format!("/view/rehearse/maya?ask={map}"));
    let kinds: Vec<&Value> = opened["facts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["fact"])
        .collect();
    assert_eq!(kinds, ["open", "meets"], "{opened}");

    // A meeting more than a week away is none to bring up.
    clock.set(t("2026-12-03T12:00:00Z"));
    let later = read(&file, "/view/rehearse/maya");
    let facts = later["facts"].as_array().unwrap();
    assert!(facts.iter().all(|f| f["fact"] != "meets"), "{later}");
}

/// What somebody works on is read from their newest report, in their own words and with its
/// message. What you write, and what a report says is in the way, is not it.
#[test]
fn what_somebody_says_they_work_on_is_on_their_card_and_on_today() {
    let root = people("doing");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let page = reading(&file);
    let maya = "maya@example.invalid";
    let mail = |id: &str, at: &str, from: &str, subject: &str, body: &str| {
        json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": id,
               "sender_id": from, "is_from_self": from == YOU, "subject": subject,
               "recipients": {"to": [YOU], "cc": []}, "body_text": body})
    };
    let card = || read(&file, "/view/entity/maya")["overview"]["doing"].clone();
    let what = |items: &Value| -> Vec<String> {
        let items = items.as_array().unwrap().iter();
        items
            .map(|i| i["what"].as_str().unwrap().to_owned())
            .collect()
    };
    page(
        "2026-12-01T12:00:00Z",
        json!([
            mail(
                "hello",
                "2026-11-30T09:00:00Z",
                maya,
                "Lunch",
                "Soup today?"
            ),
            mail(
                "mine",
                "2026-11-30T10:00:00Z",
                YOU,
                "Weekly update",
                "- Boat rota\n- Rope order"
            ),
        ]),
    );
    assert_eq!(card(), Value::Null, "nothing of theirs says it");
    page(
        "2026-12-03T10:00:00Z",
        json!([
            mail(
                "report",
                "2026-12-02T09:00:00Z",
                maya,
                "Weekly update",
                "- Harbor map: two of five sheets drawn\n- Winter pilot rota\n\nBlockers:\n- The crane"
            ),
            mail(
                "chat",
                "2026-12-03T09:00:00Z",
                maya,
                "Re: ropes",
                "I'm working on the rope list. Back soon."
            ),
        ]),
    );
    let found = card();
    assert_eq!(
        what(&found),
        ["Harbor map: two of five sheets drawn", "Winter pilot rota"],
        "a report says more than one later sentence"
    );
    assert_eq!(found[0]["source"]["at"], "2026-12-02T09:00:00Z");
    assert!(found[0]["source"]["record"].is_string(), "{found}");
    let today = read(&file, "/view/today");
    assert_eq!(
        today["doing"],
        json!([{"entity": "maya", "items": found}]),
        "{today}"
    );
    // Your agent does not get it there.
    let agent = read(&file, "/view/today?door=terminal");
    assert_eq!(agent.get("doing"), None, "{agent}");

    // Work told weeks ago may be over.
    clock.set(t("2027-02-03T12:00:00Z"));
    assert_eq!(card(), Value::Null);
}

/// A report on projects of several people says whose each is. Yours is not their work, and
/// a day that has passed since is marked.
#[test]
fn a_report_says_whose_each_project_is_and_which_day_has_passed() {
    let root = people("owners");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let page = reading(&file);
    let body = "Projects\n\n1. Harbor map (PIC: Sam Lee US)\n\n1. Status: Print is on track for 12/10.\n\n1. Pilot rota (PIC: Dan Reyes)\n\n1. Status: Live on 12/20.\n\n1. Rope order (PIC: Maya)\n\n1. Status: Sent.";
    let mail = |id: &str, from: &str, name: &str, subject: &str, body: &str| {
        json!({"type": "message", "native_id": id, "source_ts": "2026-12-02T09:00:00Z",
               "thread_id": id, "sender_id": from, "sender_name": name, "is_from_self": from == YOU,
               "subject": subject, "recipients": {"to": [YOU], "cc": []}, "body_text": body})
    };
    page(
        "2026-12-03T10:00:00Z",
        json!([
            mail("mine", YOU, "Sam Lee", "Lunch", "Soup today."),
            mail(
                "report",
                "maya@example.invalid",
                "Maya",
                "Weekly update",
                body
            ),
        ]),
    );
    let short = |items: &Value| -> Vec<Value> {
        let items = items.as_array().into_iter().flatten();
        items
            .map(|i| json!([i["what"], i["owner"], i["under"]]))
            .collect()
    };
    let read_card = || read(&file, "/view/entity/maya")["overview"].clone();
    let card = read_card();
    let status = |what: &str| json!([{ "what": what }]);
    let theirs = [
        json!(["Pilot rota", "Dan Reyes", status("Status: Live on 12/20.")]),
        json!(["Rope order", null, status("Status: Sent.")]),
    ];
    assert_eq!(short(&card["doing"]), theirs, "{card}");
    let print = "Status: Print is on track for 12/10.";
    assert_eq!(
        short(&card["yours"]),
        [json!(["Harbor map", "Sam Lee US", status(print)])]
    );
    let today = read(&file, "/view/today");
    assert_eq!(short(&today["doing"][0]["items"]), theirs, "{today}");

    clock.set(t("2026-12-12T12:00:00Z"));
    let card = read_card();
    let passed = json!([{"what": print, "passed": "2026-12-10"}]);
    assert_eq!(card["yours"][0]["under"], passed);
    assert_eq!(card["doing"][0]["under"], status("Status: Live on 12/20."));
}

/// Some sources give no name with what you sent. Your address tells which work is yours.
#[test]
fn work_a_report_gives_to_you_is_known_by_your_address() {
    let root = people("owner-address");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let mail = |id: &str, from: &str, own: bool, body: &str| {
        json!({"type": "message", "native_id": id, "source_ts": "2026-12-02T09:00:00Z",
               "thread_id": id, "sender_id": from, "is_from_self": own, "subject": "Weekly update",
               "recipients": {"to": [YOU], "cc": []}, "body_text": body})
    };
    let body = "- Harbor map (owner: Sam Lee)\n- Pilot rota (owner: Dan Reyes)";
    reading(&file)(
        "2026-12-03T10:00:00Z",
        json!([
            mail("mine", "salee@example.invalid", true, "Soup today."),
            mail("report", "maya@example.invalid", false, body),
        ]),
    );
    let card = read(&file, "/view/entity/maya")["overview"].clone();
    assert_eq!(card["yours"][0]["what"], "Harbor map", "{card}");
    assert_eq!(card["doing"].as_array().unwrap().len(), 1, "{card}");
    assert_eq!(card["doing"][0]["what"], "Pilot rota");
}

/// A comparison says who asked it. One ask put to two people says why both are there.
#[test]
fn a_comparison_says_why_it_is_there_and_who_is_in_it() {
    let root = people("why-compared");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let advisor = advisor::situations::Advisor::new(&db, &world, Vec::new()).unwrap();
    let (maya, tomas) = (EntityId::new("maya"), EntityId::new("tomas"));
    let one = advisor
        .describe("Ask Maya for the launch dates?", Some(&maya), clock.now())
        .unwrap();
    let shown = read(&file, &format!("/view/compare/{}", one.id));
    assert_eq!(
        shown["raised"],
        json!({"by": "you", "at": "2026-12-03T12:00:00Z", "quote": null})
    );
    assert_eq!(shown.get("compared"), None, "{shown}");
    let two = advisor
        .describe_candidates("Who can check the map?", &[maya, tomas], clock.now())
        .unwrap();
    let shown = read(&file, &format!("/view/compare/{}", two.id));
    let who: Vec<_> = shown["compared"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["entity"].as_str().unwrap(), &c["doing"]))
        .collect();
    assert_eq!(who, [("maya", &json!([])), ("tomas", &json!([]))]);
}

/// Nobody answers while they are away. What they write of it stands first where you answer
/// them, and on their page and a comparison beside the estimate, which knows nothing of it.
#[test]
fn the_days_they_write_that_they_are_away_come_up_by_themselves() {
    let root = people("days-away");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let page = reading(&file);
    let maya = "maya@example.invalid";
    let mail = |id: &str, at: &str, from: &str, body: &str| {
        json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": id,
               "sender_id": from, "is_from_self": from == YOU,
               "recipients": {"to": [YOU], "cc": []}, "body_text": body})
    };
    let away = || {
        let opened = read(&file, "/view/rehearse/maya");
        let first = opened["facts"][0].clone();
        assert!(first.is_null() || first["fact"] == "away", "{opened}");
        first
    };
    page(
        "2026-12-02T12:00:00Z",
        json!([
            mail(
                "omar",
                "2026-12-01T09:00:00Z",
                "tomas",
                "I am OOO Dec 4 - 5."
            ),
            mail(
                "other",
                "2026-12-01T10:00:00Z",
                maya,
                "Tomas is out of office Dec 4 - 5."
            ),
            mail(
                "far",
                "2026-12-01T11:00:00Z",
                maya,
                "I'm on leave Dec 21 to Dec 31."
            ),
        ]),
    );
    assert_eq!(away(), Value::Null);
    page(
        "2026-12-03T10:00:00Z",
        json!([
            mail("first", "2026-12-02T13:00:00Z", maya, "OOO Dec 7 - 11."),
            mail(
                "report",
                "2026-12-03T09:00:00Z",
                maya,
                "The map is done. OOO Dec 8 - Dec 9, then back in the hut."
            ),
        ]),
    );
    // The newer words of the same days count.
    let found = away();
    assert_eq!(
        (&found["from"], &found["until"]),
        (&json!("2026-12-08"), &json!("2026-12-09"))
    );
    assert_eq!(found["text"], "OOO Dec 8 - Dec 9, then back in the hut.");
    assert_eq!(found["source"]["at"], "2026-12-03T09:00:00Z");
    let card = read(&file, "/view/entity/maya");
    assert_eq!(card["overview"]["away"], found, "{card}");
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let decision = advisor::situations::Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .describe(
            "Ask Maya for the launch dates?",
            Some(&EntityId::new("maya")),
            clock.now(),
        )
        .unwrap();
    let shown = read(&file, &format!("/view/compare/{}", decision.id));
    assert_eq!(shown["away"][0]["text"], found["text"], "{shown}");
    assert!(shown["away"][0]["name"].is_string(), "{shown}");
    // Today says it of whom a decision is about. Your agent does not get it there.
    assert_eq!(read(&file, "/view/today")["away"], json!({"maya": found}));
    assert!(
        read(&file, "/view/today?door=terminal")
            .get("away")
            .is_none()
    );

    // Once it is over it is no news.
    clock.set(t("2026-12-10T12:00:00Z"));
    assert_eq!(away(), Value::Null);
}

/// What comes in the next days stands on Today by itself, soonest first: the meetings of your
/// calendar with whom they are, who is away and the weekly review. A meeting that was called
/// off, has begun or is further ahead is none. The agent's list gets what may leave here.
#[test]
fn today_lists_what_comes_in_the_next_days() {
    let root = people("what-comes");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T20:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let page = reading(&file);
    let maya = "maya@example.invalid";
    let event = |id: &str, title: &str, start: &str, organiser: &str, with: &[&str]| {
        json!({"type": "event", "native_id": id, "source_ts": "2026-11-20T09:00:00Z",
               "organiser": organiser, "title": title, "start": start,
               "all_day": start.len() == 10, "attendees": with})
    };
    let mut trip = event("trip", "Hut trip", "2026-12-05", "tomas", &[]);
    trip["end"] = json!("2026-12-07");
    page(
        "2026-11-30T12:00:00Z",
        json!([
            {"type": "message", "native_id": "m1", "source_ts": "2026-11-30T09:00:00Z",
             "thread_id": "m1", "sender_id": maya, "is_from_self": false,
             "recipients": {"to": [YOU], "cc": []}, "body_text": "OOO Dec 3 - Dec 4."},
            event("late", "Winter plans", "2026-12-20T18:00:00Z", maya, &[YOU]),
            event("walk", "Harbour walk", "2026-12-02T18:00:00Z", YOU, &[maya, "tomas"]),
            event("off", "Canceled: Rope count", "2026-12-02T19:00:00Z", maya, &[YOU]),
            event("shelf", "Shelf check", "2026-12-01T18:00:00Z", "kai@example.invalid", &[YOU]),
            event("begun", "Oar count", "2026-11-30T19:00:00Z", maya, &[YOU]),
            trip,
        ]),
    );
    let today = read(&file, "/view/today");
    let review = today["board"]["review_at"].clone();
    let shelf = json!({"from": "2026-12-01T18:00:00Z", "title": "Shelf check", "with": []});
    let weekly = json!({"from": review, "title": "Weekly review", "with": []});
    assert_eq!(
        today["coming"],
        json!([
            shelf,
            {"from": "2026-12-02T18:00:00Z", "title": "Harbour walk", "with": ["maya", "tomas"]},
            {"from": "2026-12-03", "until": "2026-12-04", "with": ["maya"]},
            {"from": "2026-12-05", "until": "2026-12-06", "title": "Hut trip", "with": ["tomas"]},
            weekly,
        ]),
        "{today}"
    );
    // The card of someone in it says when you meet next. A team is in no meeting.
    let meets =
        |who: &str| read(&file, &format!("/view/entity/{who}"))["overview"]["meets"].clone();
    let walk = json!({"title": "Harbour walk", "at": "2026-12-02T18:00:00Z"});
    assert_eq!(
        [meets("maya"), meets("tomas"), meets("storage")],
        [walk.clone(), walk, Value::Null]
    );

    // This folder keeps every source here, and the setting that says when the review runs
    // is no record.
    let titles = |v: &Value| -> Vec<Value> {
        let coming = v["coming"].as_array().unwrap().iter();
        coming.map(|c| c["title"].clone()).collect()
    };
    let v = listed(&root, json!({}));
    assert_eq!(titles(&v), ["Weekly review"], "{v}");
    assert_eq!(v["withheld"]["coming"], 4, "{v}");
    server::settings::set(&root, "endpoints.default", "hosted").unwrap();
    let v = listed(&root, json!({}));
    assert_eq!(titles(&v), titles(&today), "{v}");

    // What is over is gone from it, and a trip that has begun is not over.
    clock.set(t("2026-12-06T20:00:00Z"));
    let later = read(&file, "/view/today");
    assert_eq!(titles(&later), ["Hut trip", "Weekly review"]);
    clock.set(t("2026-12-07T20:00:00Z"));
    let after = read(&file, "/view/today");
    assert_eq!(titles(&after), ["Weekly review"]);
}

/// Sync now did nothing for what an agent hands in, and said nothing of it. Today gave the
/// app's own round as the last sync.
#[test]
fn sync_now_on_the_page_names_what_only_your_agent_reads() {
    let root = people("handed-in");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    // The cookie and the origin make it yours.
    let press = || {
        let headers = [
            ("Host", format!("127.0.0.1:{}", file.port)),
            ("Origin", format!("http://127.0.0.1:{}", file.port)),
            ("Cookie", format!("rehearsal-{}={}", file.port, file.token)),
            ("Content-Type", "application/json".to_owned()),
        ];
        let (code, _, body) = exchange(file.port, "POST /sync", &headers, b"{}");
        assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice::<Value>(&body).unwrap()["handed"].clone()
    };
    let page = reading(&file);
    assert_eq!(press(), Value::Null, "nothing was read yet");
    assert_eq!(read(&file, "/view/today")["handed"], json!([]));

    let mail = json!({"type": "message", "native_id": "m1", "thread_id": "m1",
        "source_ts": "2026-12-03T09:00:00Z", "sender_id": "maya@example.invalid",
        "is_from_self": false, "recipients": {"to": [YOU], "cc": []},
        "body_text": "The relay is on the boat."});
    page("2026-12-03T12:00:00Z", json!([mail]));
    clock.set(t("2026-12-03T14:00:00Z"));
    assert_eq!(press(), json!(["outlook"]));
    // It read nothing, so the mail is still as old as the hand-in, also when the chat is newer.
    let chat = json!({"type": "message", "native_id": "c1", "thread_id": "c1",
        "source_ts": "2026-12-03T13:00:00Z", "sender_id": "maya@example.invalid",
        "is_from_self": false, "recipients": {"to": [YOU], "cc": []},
        "body_text": "The oars are in the shed."});
    for (path, body) in [
        ("/scope", json!({"action": "add", "source": "slack"})),
        (
            "/scope",
            json!({"action": "allow", "source": "slack", "on": "all"}),
        ),
        (
            "/ingest",
            json!({"source": "slack", "account_id": YOU, "records": [chat]}),
        ),
    ] {
        let (code, done) = send_json(&file, "POST", path, &body);
        assert_eq!(code, 200, "{path}: {done}");
    }
    clock.set(t("2026-12-03T15:00:00Z"));
    let handed =
        json!([{"name": "outlook", "read": "3 h ago"}, {"name": "slack", "read": "1 h ago"}]);
    assert_eq!(read(&file, "/view/today")["handed"], handed);
    // A program's sync has no page to ask your agent on.
    let (_, report) = send_json(&file, "POST", "/sync", &json!({}));
    assert!(report.get("handed").is_none(), "{report}");
}

/// Many points of a guide apply to a person. The reply and the person's card give the few
/// that fit what they ask, each with why, and count the others.
#[test]
fn a_reply_and_a_card_give_the_points_that_fit_the_ask() {
    let root = people("guides-for-an-ask");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let send = |path: &str, body: Value| {
        let (code, reply) = send_json(&file, "POST", path, &body);
        assert_eq!(code, 200, "{path}: {reply}");
        reply
    };
    let guide = include_str!("../../intake/tests/fixtures/reply-guide.html");
    send(
        "/methods",
        json!({"name": "Reply field guide", "origin": "given", "text": guide}),
    );
    let drafts: Vec<Value> = read(&file, "/methods")["statements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].clone())
        .collect();
    let all = drafts.len();
    send(
        "/methods/accept",
        json!({"ids": drafts, "tie": {"type": "kind", "id": "people/person"}}),
    );
    // Before anyone asks anything, no point is for the next step.
    let card = read(&file, "/view/entity/maya");
    assert!(card["overview"].get("guidance").is_none(), "{card}");

    let page = reading(&file);
    let when = "When will the gauges be ready?";
    page(
        "2026-11-30T12:00:00Z",
        json!([{"type": "message", "native_id": "m1", "source_ts": "2026-11-30T09:00:00Z",
                "thread_id": "m1", "sender_id": "maya@example.invalid", "is_from_self": false,
                "recipients": {"to": [YOU], "cc": []}, "body_text": when}]),
    );
    tick(&root, clock.now());
    let item = ask(&file, when);
    let reply = read(&file, &format!("/view/rehearse/maya?ask={item}"));
    let card = read(&file, "/view/entity/maya");
    for found in [&reply["guidance"], &card["overview"]["guidance"]] {
        let points = found["points"].as_array().unwrap();
        assert!((1..=3).contains(&points.len()), "{found}");
        let section = points[0]["section"].as_str().unwrap();
        assert!(
            section.ends_with("The mill asks when its gauges will be ready"),
            "{found}"
        );
        assert_eq!(points[0]["why"], "They ask when it will be done");
        assert_eq!(found["more"], all - points.len());
    }
}

/// What the agent's tool `list_situations` gives, called as an agent calls it.
fn listed(root: &Path, arguments: Value) -> Value {
    let door = server::mcp::Door::new(root, None).unwrap();
    let call = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                      "params":{"name":"list_situations","arguments":arguments}});
    let reply = door
        .request(call.to_string().as_bytes(), &mut |_| {
            Err("no question".into())
        })
        .unwrap();
    assert_ne!(reply["result"]["isError"], true, "{reply}");
    reply["result"]["structuredContent"].clone()
}

/// Issue #263 for the agent's list of decisions: a decision or a check-in about someone
/// kept on this machine is counted, with the page's address, and Today shows it. Maya
/// writes by mail and Tomas by chat. Each asked something you left unanswered, and each
/// left a message of yours without a reply.
#[test]
fn issue_263_the_agents_list_counts_the_decisions_kept_on_this_machine() {
    let root = people("asks-kept-here");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let post = |path: &str, body: Value| {
        let (code, reply) = send_json(&file, "POST", path, &body);
        assert_eq!(code, 200, "{path} {body} → {reply}");
    };
    let mail = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mail");
        json!({"path": path.join(name).display().to_string(), "format": "mbox",
               "source": "mail", "me": [YOU], "account": YOU})
    };
    let chat = |watermark: &str, records: Value| {
        json!({"source": "chat", "account_id": "sam", "records": records,
               "cursor": {"position": watermark, "watermark": watermark}})
    };
    post("/add", mail("asks.mbox"));
    post("/scope", json!({"action": "add", "source": "chat"}));
    post(
        "/scope",
        json!({"action": "allow", "source": "chat", "on": "person", "value": "tomas"}),
    );
    let records = json!([
        {"type": "message", "native_id": "c1", "source_ts": "2026-11-30T09:00:00Z",
         "thread_id": "boats", "sender_id": "tomas", "is_from_self": false,
         "recipients": {"to": ["sam"], "cc": []},
         "body_text": "@sam can you check the trailer lights before Saturday?"},
        {"type": "message", "native_id": "c2", "source_ts": "2026-11-30T10:00:00Z",
         "thread_id": "dm-tomas", "sender_id": "sam", "is_from_self": true,
         "recipients": {"to": ["tomas"], "cc": []}, "body_text": "Did the new oars arrive?"},
    ]);
    post("/ingest", chat("2026-11-30T12:00:00Z", records));
    tick(&root, t("2026-11-30T12:00:00Z"));
    let later = t("2026-12-02T12:00:00Z");
    clock.set(later);
    post("/add", mail("asks-later.mbox"));
    post("/ingest", chat("2026-12-02T12:00:00Z", json!([])));
    tick(&root, later);

    let sorted = |list: &Value| {
        let list = list.as_array().unwrap_or_else(|| panic!("no list: {list}"));
        let mut who: Vec<String> = list
            .iter()
            .map(|c| c["subject"].as_str().unwrap().to_owned())
            .collect();
        who.sort();
        who
    };
    let address = format!("http://127.0.0.1:{}/today", file.port);

    // A new folder keeps every source here. Today shows both, each with its message.
    let today = read(&file, "/view/today");
    assert_eq!(sorted(&today["cards"]), ["maya", "tomas"], "{today}");
    let waiting = today["board"]["check_ins"].as_array().unwrap();
    assert_eq!(sorted(&today["board"]["check_ins"]), ["maya", "tomas"]);
    // Each check-in with your message that waits, as the screen shows it.
    let raised = |who: &str| {
        let c = waiting.iter().find(|c| c["subject"] == who).unwrap();
        let about = &today["raised"][c["id"].as_str().unwrap()];
        let from = about["citation"]["from"].as_str().unwrap().to_owned();
        (about["quote"].as_str().unwrap().to_owned(), from)
    };
    let boat = "Is the boat booked for the twelfth?";
    let oars = "Did the new oars arrive?";
    assert_eq!(raised("maya"), (boat.to_owned(), "You".to_owned()));
    assert_eq!(raised("tomas"), (oars.to_owned(), "You".to_owned()));
    for words in ["cedar survey notes", "trailer lights"] {
        assert!(today["cards"].to_string().contains(words), "{words}");
    }
    let v = listed(&root, json!({}));
    for words in ["cedar", "trailer", "maya", "tomas"] {
        assert!(
            !v.to_string().to_lowercase().contains(words),
            "{words}: {v}"
        );
    }
    assert_eq!(v["situations"], json!([]), "{v}");
    assert_eq!(v["board"]["check_ins"], json!([]), "{v}");
    assert_eq!(
        v["withheld"],
        json!({"situations": 2, "check_ins": 2, "coming": 0}),
        "{v}"
    );
    assert_eq!(v["address"], address.as_str(), "{v}");

    // Words the agent sends about someone kept here frame a decision, and its choices come
    // back in those words. The next list counts it with the others.
    let words = "Should I follow up with Tomas today or wait until Friday?";
    let v = listed(&root, json!({"text": words, "about": "tomas"}));
    let [card] = v["situations"].as_array().unwrap().as_slice() else {
        panic!("the one just described: {v}");
    };
    assert_eq!(card["id"], v["described"], "{v}");
    assert_eq!(card["text"], words, "{v}");
    let choices = card["choices"].as_array().unwrap();
    let mut said: Vec<&str> = choices.iter().filter_map(|c| c["said"].as_str()).collect();
    said.sort_unstable();
    assert_eq!(
        said,
        ["Follow up with Tomas today", "Wait until Friday"],
        "{v}"
    );
    assert!(!v.to_string().contains("trailer"), "{v}");
    assert_eq!(
        v["withheld"],
        json!({"situations": 2, "check_ins": 2, "coming": 0}),
        "{v}"
    );
    let v = listed(&root, json!({}));
    assert_eq!(v["situations"], json!([]), "{v}");
    assert_eq!(
        v["withheld"],
        json!({"situations": 3, "check_ins": 2, "coming": 0}),
        "{v}"
    );

    // Only the chat stays here: Maya's are listed, with her message, and Tomas's counted.
    server::settings::set(&root, "endpoints.default", "hosted").unwrap();
    server::settings::set(&root, "endpoints.chat", "local").unwrap();
    let v = listed(&root, json!({}));
    assert_eq!(sorted(&v["situations"]), ["maya"], "{v}");
    assert_eq!(sorted(&v["board"]["check_ins"]), ["maya"], "{v}");
    assert!(v.to_string().contains("cedar survey notes"), "{v}");
    for words in ["trailer", "tomas"] {
        assert!(
            !v.to_string().to_lowercase().contains(words),
            "{words}: {v}"
        );
    }
    assert_eq!(
        v["withheld"],
        json!({"situations": 2, "check_ins": 1, "coming": 0}),
        "{v}"
    );

    // A weekly review names whom its forecasts are about. One about Tomas is counted too.
    let line = json!({"forecast": "fc-1", "question": "people/replies_within-v1",
                      "subject": "tomas", "said": "yes 60%", "found": null});
    let review = json!({"from": "2026-11-23T12:00:00Z", "to": "2026-11-30T12:00:00Z",
                        "forecast": [line], "happened": [], "changes": null});
    let changed = Db::open(&root).unwrap().write_sql(|c| {
        c.execute(
            "UPDATE delivery_checkins SET body = json_set(body, '$.kind', 'review',
               '$.subject', NULL, '$.raised_by', NULL, '$.review', json(?1))
             WHERE subject = 'tomas'",
            [review.to_string()],
        )
    });
    assert_eq!(changed.unwrap(), 1);
    assert!(
        read(&file, "/view/today")["board"]
            .to_string()
            .contains("yes 60%")
    );
    let v = listed(&root, json!({}));
    assert!(!v.to_string().contains("tomas"), "{v}");
    assert_eq!(v["withheld"]["check_ins"], 1, "{v}");
    running.stop();
}

/// Issue #264, sentence 3: Tomas's chat ask "before Wednesday", sent on a Tuesday, is due
/// the next day, read from its text. A mention reads as "you", or as the name of a person
/// you confirmed, and never as `<@…>`. `items` prints `/items`; Today lists the same.
#[test]
fn issue_264_an_ask_before_wednesday_is_due_the_next_day_and_its_mentions_read_as_names() {
    let root = people("asks-weekday");
    // A hosted endpoint, so `/items` lists the asks, not only a count (issue 263).
    server::settings::set(&root, "endpoints.default", "hosted").unwrap();
    // Tuesday 15 December 2026 at noon UTC: a Tuesday in every zone from UTC-11 to UTC+11.
    let sent = "2026-12-15T12:00:00Z";
    let now = t("2026-12-15T13:00:00Z");
    let running = serve(&root, &Arc::new(ManualClock::new(now)));
    let file = running.info().clone();
    let post = |path: &str, body: Value| {
        let (code, reply) = send_json(&file, "POST", path, &body);
        assert_eq!(code, 200, "{body} → {reply}");
        reply
    };
    post("/scope", json!({"action":"add","source":"chat"}));
    post(
        "/scope",
        json!({"action":"allow","source":"chat","on":"all"}),
    );
    // Ines is a person you confirmed, known in chat by her user ID.
    let draft = post(
        "/intake",
        json!({"action":"draft", "input":{
        "mode":"person", "name":"Ines Vale", "kind":"person", "sentence":"Ines runs the Kestrel exports.",
        "answers":["I asked for an export.", "When a batch was late", "Sent it", "U0INES", "chat"],
        "from":"", "to":""}}),
    );
    post("/intake", json!({"action":"confirm","id":draft["id"]}));
    let said = |id: &str, thread: &str, to: Value, text: &str| {
        json!({"type":"message", "native_id":id, "source_ts":sent, "thread_id":thread,
            "sender_id":"tomas", "recipients":{"to":to, "cc":[]}, "body_text":text})
    };
    post(
        "/ingest",
        json!({"source":"chat", "account_id":"sam", "records":[
            said("k1", "kestrel", json!(["sam", "U0DAN"]),
                "<@sam> schema review for Kestrel, batch 6: can you look before Wednesday?"),
            said("k2", "dm-tomas", json!(["sam"]), "Could you send <@U0INES> the batch 6 export?"),
        ]}),
    );
    tick(&root, now);

    let items = read(&file, "/items");
    let owed = items["you_owe"].as_array().unwrap();
    let shown: Vec<(&str, &str, &Value, &Value)> = owed
        .iter()
        .map(|i| {
            assert_eq!(i["to"]["entity"], "tomas", "{i}");
            (
                i["what"].as_str().unwrap(),
                i["sentence"].as_str().unwrap(),
                &i["due"],
                &i["due_from_text"],
            )
        })
        .collect();
    let wednesday = json!("2026-12-16T23:59:59Z");
    // A message that opens by naming you says nothing by it.
    let schema = "Schema review for Kestrel, batch 6: can you look before Wednesday?";
    let export = "Could you send Ines Vale the batch 6 export?";
    assert_eq!(
        shown,
        [
            (schema, schema, &wednesday, &json!(true)),
            (export, export, &Value::Null, &json!(false)),
        ]
    );
    assert!(!items.to_string().contains("<@"), "{items}");
    assert_eq!(
        read(&file, "/view/today")["items"]["you_owe"],
        items["you_owe"]
    );

    running.stop();
}

/// Issue #197: a hand-off of a channel that a confirmed identifier says is the storage
/// team's. The scheduled situations and delivery jobs both run a pass, and both must know
/// the channel, or one takes back what the other read. Compare then shows a person and the
/// team side by side, each on their own question.
#[test]
fn a_handed_off_team_channel_gives_the_team_its_own_record_beside_a_person() {
    let root = people("team-channel");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let send = |path: &str, body: Value| {
        let (code, reply) = send_json(&file, "POST", path, &body);
        assert_eq!(code, 200, "{path} {body} → {reply}");
        reply
    };
    send("/scope", json!({"action": "add", "source": "chat"}));
    send(
        "/scope",
        json!({"action": "allow", "source": "chat", "on": "all"}),
    );
    send(
        "/intake",
        json!({"action": "import", "apply": true, "world": {"identifiers": [
            {"entity": "storage", "source": "chat", "account_id": "sam",
             "field": "channel_id", "value": "C0STORE"}]}}),
    );
    let said = |id: &str, at: &str, from: &str, to: &str, channel: &str, thread: &str| {
        let mut m = json!({"type": "message", "native_id": id, "source_ts": at,
            "thread_id": thread, "sender_id": from, "is_from_self": from == "sam",
            "body_text": "The shelf plan."});
        if !to.is_empty() {
            m["recipients"] = json!({"to": [to], "cc": []});
        }
        if !channel.is_empty() {
            m["channel_id"] = json!(channel);
        }
        m
    };
    let page = |watermark: &str, records: Value| {
        json!({"source": "chat", "account_id": "sam",
               "cursor": {"position": watermark, "watermark": watermark},
               "records": records})
    };
    let maya_mail = "maya@example.invalid";
    // Two asks in the channel, the first answered by someone the world does not have.
    // One ask to Maya, answered. A message in the channel after it is not her answer.
    send(
        "/ingest",
        page(
            "2026-11-30T12:00:00Z",
            json!([
                said(
                    "a1",
                    "2026-11-30T08:00:00Z",
                    "sam",
                    maya_mail,
                    "C0STORE",
                    "plan"
                ),
                said("a2", "2026-11-30T09:00:00Z", "noor", "", "C0STORE", "plan"),
                said("b1", "2026-11-30T09:30:00Z", "sam", "", "C0STORE", "key"),
                said("m1", "2026-11-30T10:00:00Z", "sam", maya_mail, "", "dm"),
                said("m2", "2026-11-30T11:00:00Z", maya_mail, "sam", "", "dm"),
            ]),
        ),
    );
    tick(&root, clock.now());
    let later = t("2026-12-03T12:00:00Z");
    clock.set(later);
    send("/ingest", page("2026-12-03T12:00:00Z", json!([])));
    tick(&root, later);

    let record = |now: Time| {
        clock.set(now);
        let reply = send(
            "/recommend",
            json!({"text": "Who should check the shelf plan?",
                   "candidates": ["maya", "storage"], "wait_ms": 0}),
        );
        let id = reply["described"].as_str().unwrap().to_owned();
        let card = read(&file, &format!("/situations/{id}"));
        let own: Vec<(u64, u64)> = card["situation"]["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let c = &c["candidate"];
                (c["asks"].as_u64().unwrap(), c["replied"].as_u64().unwrap())
            })
            .collect();
        (id, own)
    };
    let (id, own) = record(later);
    assert_eq!(own, [(1, 1), (2, 1)], "maya, then the storage team");

    let compare = format!("/view/compare/{id}");
    within(Duration::from_secs(60), "the choices are played", || {
        read(&file, &compare)["progress"]["state"] == "done"
    });
    let view = read(&file, &compare);
    let maya = "people/person_ask_them@maya";
    let storage = "people/team_ask_them@storage";
    assert_eq!(view["rehearsable"], json!([maya]), "{view}");
    let team_question = "people/team_replies_within-v1";
    let shown = &view["shown"];
    assert_eq!(shown["lead"]["question"], "people/replies_within-v1");
    assert_eq!(shown["choices"][0]["choice"], maya);
    assert!(shown["choices"][0].get("question").is_none(), "{shown}");
    assert_eq!(shown["choices"][1]["choice"], storage);
    assert_eq!(shown["choices"][1]["question"], team_question);
    assert_eq!(
        view["questionText"][team_question],
        "does anyone on the team reply within two days?"
    );
    // A run of the team's choice is the team's, and no one is there to rehearse with.
    for (row, who, person) in [(0, "maya", true), (1, "storage", false)] {
        let seed = &shown["choices"][row]["seeds_done"][0];
        let run = read(&file, &format!("/view/runs/{id}/{seed}"));
        assert_eq!(run["person"], who, "{run}");
        assert_eq!(run["canRehearse"], person, "{run}");
    }
    // A run number it never played is not one to wait for (issue 324).
    let (code, unplayed) = get(&file, &format!("/view/runs/{id}/9999"));
    assert_eq!(code, 400, "{unplayed}");
    assert!(
        unplayed.contains("Run 9999 was not played in this comparison"),
        "{unplayed}"
    );

    // The source deletes the reply, then the second ask.
    for (n, gone, left) in [(1, "a2", (2, 0)), (2, "b1", (1, 0))] {
        let now = Time(later.0 + n * 3_600);
        let at = if gone == "a2" {
            "2026-11-30T09:00:00Z"
        } else {
            "2026-11-30T09:30:00Z"
        };
        clock.set(now);
        send(
            "/ingest",
            page(
                "2026-12-03T12:00:00Z",
                json!([{"type": "message", "native_id": gone, "source_ts": at, "deleted": true}]),
            ),
        );
        tick(&root, now);
        let (_, own) = record(now);
        assert_eq!(own, [(1, 1), left], "{gone} deleted");
    }
    running.stop();
}

/// A decision in your own words shows the message it answers, the day you next meet and
/// both things you may say, so nobody has to look for what the choice is about.
#[test]
fn a_decision_you_wrote_shows_the_message_it_answers() {
    let root = people("what-it-answers");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let from = |id: &str, at: &str, who: &str, own: bool, body: &str| {
        json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": id,
               "sender_id": who, "is_from_self": own,
               "recipients": {"to": [if own { "maya@example.invalid" } else { YOU }], "cc": []},
               "body_text": body})
    };
    let question = "Should the harbor crew begin in the group chat, or do we meet on 7 December?";
    let maya = "maya@example.invalid";
    reading(&file)(
        "2026-12-03T10:00:00Z",
        json!([
            from(
                "old",
                "2026-12-01T09:00:00Z",
                maya,
                false,
                "The harbor survey is printed."
            ),
            from("ask", "2026-12-02T09:00:00Z", maya, false, question),
            from(
                "mine",
                "2026-12-02T10:00:00Z",
                YOU,
                true,
                "The harbor crew begin when they like."
            ),
            from(
                "late",
                "2026-12-03T09:00:00Z",
                maya,
                false,
                "Just arrived at the hut."
            ),
            {"type": "event", "native_id": "walk", "source_ts": "2026-11-20T09:00:00Z",
             "organiser": maya, "title": "Harbour walk", "start": "2026-12-05T18:00:00Z",
             "attendees": [YOU]},
        ]),
    );
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let advisor = advisor::situations::Advisor::new(&db, &world, Vec::new()).unwrap();
    let shown = |text: &str| {
        let made = advisor.describe(text, Some(&EntityId::new("maya")), clock.now());
        read(&file, &format!("/view/compare/{}", made.unwrap().id))
    };
    let view = shown(
        "Should I tell Maya to let the harbor crew begin in the group chat, or ask to meet on 7 December?",
    );
    assert_eq!(view["person"], "maya", "{view}");
    assert_eq!(view["answers"]["text"], question, "{view}");
    assert_eq!(view["answers"]["source"]["at"], "2026-12-02T09:00:00Z");
    let walk = json!({"title": "Harbour walk", "at": "2026-12-05T18:00:00Z"});
    assert_eq!(view["meets"], walk, "{view}");
    // Nothing they wrote is about this, and the page says so instead of guessing.
    let view = shown("Should I ask Maya for the lantern budget?");
    assert_eq!(view["answers"], Value::Null, "{view}");
}

/// What you plan for days on which they are away is said beside those days: the options
/// that name them, a day in the decision itself, and your next meeting. An option for
/// another day, or for the time before, is left alone.
#[test]
fn what_you_plan_while_they_are_away_is_said_with_the_days() {
    let root = people("away-clash");
    let clock = Arc::new(ManualClock::new(t("2026-12-03T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let maya = "maya@example.invalid";
    let mail = |id: &str, body: &str| {
        json!({"type": "message", "native_id": id, "source_ts": "2026-12-02T09:00:00Z",
               "thread_id": id, "sender_id": maya, "is_from_self": false,
               "recipients": {"to": [YOU], "cc": []}, "body_text": body})
    };
    reading(&file)(
        "2026-12-03T10:00:00Z",
        json!([
            mail("ooo", "I am out of office 7-10 December and on 21 December."),
            {"type": "event", "native_id": "walk", "source_ts": "2026-11-20T09:00:00Z",
             "organiser": maya, "title": "Harbour walk", "start": "2026-12-08T18:00:00Z",
             "attendees": [YOU]},
        ]),
    );
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let advisor = advisor::situations::Advisor::new(&db, &world, Vec::new()).unwrap();
    let shown = |text: &str| {
        let made = advisor.describe(text, Some(&EntityId::new("maya")), clock.now());
        read(&file, &format!("/view/compare/{}", made.unwrap().id))
    };
    // Each stretch of days away on the page, with what falls in it.
    let clashes = |view: &Value| -> Value {
        let away = view["away"].as_array().unwrap().iter();
        away.map(|a| json!([a["from"], a["until"], a["clashes"]]))
            .collect()
    };
    let near = |clashes: Value| json!([["2026-12-07", "2026-12-10", clashes]]);

    let view = shown("Should I email Maya the ferry plan, or call Maya on 8-9 December?");
    let call = json!({"said": "Call Maya on 8-9 December", "from": "2026-12-08",
                      "until": "2026-12-09", "whole": true});
    assert_eq!(clashes(&view), near(json!([call])), "{view}");
    assert_eq!(view["away"][0]["name"], "maya", "{view}");
    let walk = json!({"title": "Harbour walk", "at": "2026-12-08T18:00:00Z",
                      "away": {"from": "2026-12-07", "until": "2026-12-10"}});
    assert_eq!(view["meets"], walk, "{view}");
    // Some of its days are free.
    let view = shown("Should I wait or meet Maya on 10-14 December?");
    assert_eq!(view["away"][0]["clashes"][0]["whole"], false, "{view}");
    // A day further ahead than the page looks by itself.
    let view = shown("Should I wait or meet Maya on 21 December?");
    let day = json!({"said": "Meet Maya on 21 December", "from": "2026-12-21",
                     "until": "2026-12-21", "whole": true});
    let both = json!([
        ["2026-12-07", "2026-12-10", null],
        ["2026-12-21", "2026-12-21", [day]]
    ]);
    assert_eq!(clashes(&view), both, "{view}");
    // With no options in it, the decision's own words.
    let view = shown("Should I ask Maya to come on 9 December?");
    let own = json!({"from": "2026-12-09", "until": "2026-12-09", "whole": true});
    assert_eq!(clashes(&view), near(json!([own])), "{view}");
    for words in [
        "Should I ask Maya today or meet on 14 December?",
        "Should I ask Maya before 8 December or wait until 9 December?",
        "Should I ask Maya for the lantern budget?",
    ] {
        assert_eq!(clashes(&shown(words)), near(Value::Null), "{words}");
    }

    // The card and a reply say the same of the meeting. One she can come to has no days.
    assert_eq!(read(&file, "/view/entity/maya")["overview"]["meets"], walk);
    let facts = read(&file, "/view/rehearse/maya")["facts"].clone();
    let meets = facts
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["fact"] == "meets");
    assert_eq!(meets.unwrap()["away"], walk["away"], "{facts}");
}
