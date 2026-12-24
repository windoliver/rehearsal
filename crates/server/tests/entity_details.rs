//! The details beside the map (issue #166) over real HTTP, on a server started in this
//! process with a clock that moves only when told: the statements about an entity with
//! their dates, the places its records point to, and its records in pages. The state and
//! the totals are the map's, and `map.rs` tests them for every kind. The world is the
//! people pack and its invented people. No run calls a model.

mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use commitments::extract::{Extraction, FoundKind, NoPeople};
use commitments::records::Record;
use commitments::{Commitments, Found};
use ingest::Unwired;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::Time;
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{JobContext, ManualClock};
use serde_json::{Value, json};
use server::context_items::ContextItems;
use server::{ServerFile, wire};
use store::Db;
use support::*;

const MAYA: &str = "maya@example.invalid";
const SAM: &str = "sam@example.invalid";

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
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    let root = folder(name);
    copy_dir(&pack, &root.join("packs/people"));
    let db = Db::open(&root).unwrap();
    let at = t("2026-03-01T00:00:00Z");
    for kind in wire::packs(&root).unwrap()[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack, &[]).unwrap()).unwrap();
    for entity in fixtures.world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    root
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Unwired>(),
        server::situations::routes::<Unwired>(),
        server::commitments_routes::routes(),
        server::intake_routes::routes(ContextItems::Absent),
        server::map_routes::routes(),
    ]))
}

fn ask(file: &ServerFile, method: &str, path: &str, body: Value) -> Value {
    let (code, reply) = send_json(file, method, path, &body);
    assert_eq!(code, 200, "{method} {path} {body} → {reply}");
    reply
}

fn read(file: &ServerFile, path: &str) -> Value {
    ask(file, "GET", path, Value::Null)
}

/// One invented message. `more` adds to it or replaces its fields.
fn message(id: &str, at: &str, from: &str, to: &[&str], text: &str, more: Value) -> Value {
    let mut m = json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": id,
        "sender_id": from, "is_from_self": from == SAM,
        "recipients": {"to": to, "cc": []}, "body_text": text});
    for (k, v) in more.as_object().unwrap() {
        m[k] = v.clone();
    }
    m
}

fn hand_in(file: &ServerFile, records: Value) {
    for change in [
        json!({"action": "add", "source": "mail"}),
        json!({"action": "allow", "source": "mail", "on": "all", "value": ""}),
    ] {
        ask(file, "POST", "/scope", change);
    }
    let page = json!({"source": "mail", "account_id": SAM, "records": records});
    let n = page["records"].as_array().unwrap().len();
    let done = ask(file, "POST", "/ingest", page);
    assert_eq!(done["counts"]["added"], n, "{done}");
}

/// The scheduled situations pass, once, as the scheduler runs it.
fn pass(root: &Path, now: Time) {
    let db = Db::open(root).unwrap();
    let job = server::situations::jobs().jobs.remove(0);
    (job.run)(&JobContext::new(&db, now)).unwrap();
}

/// Lists a promise found in the stored record whose text is `sentence`, and confirms it.
fn promise(file: &ServerFile, root: &Path, sentence: &str, at: Time) {
    let db = Db::open(root).unwrap();
    let log = db
        .read(LogId::Observed, &Cut { recorded_at: at })
        .unwrap()
        .rows;
    let event = log
        .iter()
        .find_map(|r| match r {
            Row::Event(e)
                if e.fields.get("body_text").and_then(|v| v.as_text()) == Some(sentence) =>
            {
                Some(e.clone())
            }
            _ => None,
        })
        .expect("the record is stored");
    let seq: i64 = db
        .read_sql(|c| {
            c.query_row(
                "SELECT seq FROM observed WHERE id = ?1",
                [event.id.as_str()],
                |r| r.get(0),
            )
        })
        .unwrap();
    let extraction = Extraction {
        found: vec![Found {
            sentence: sentence.into(),
            what: "send the tide table".into(),
            owner: "author".into(),
            to: "recipient".into(),
            due: None,
            kind: FoundKind::Other,
            confidence: 0.9,
            same_as: None,
        }],
        label: String::new(),
    };
    let items = Commitments::open(&db)
        .unwrap()
        .apply(&Record::of(seq, event), &extraction, &NoPeople, at)
        .unwrap()
        .items;
    ask(
        file,
        "POST",
        &format!("/items/{}/confirm", items[0]),
        json!({}),
    );
}

/// The view of one entity, checked against the screen's schema.
fn entity(file: &ServerFile, id: &str) -> Value {
    let view = read(file, &format!("/view/entity/{id}"));
    let schema: Value =
        serde_json::from_str(&fs::read_to_string("../../web/schema/entity.schema.json").unwrap())
            .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    if let Some(e) = validator.iter_errors(&view).next() {
        panic!("{e} at {} in {view}", e.instance_path())
    }
    view
}

fn names(places: &Value) -> Vec<&str> {
    places["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect()
}

#[test]
fn the_details_count_what_is_attached_and_name_where_to_read_more() {
    let root = people("details-attached");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let csv = "c2l0ZSxkZXB0aApDZWRhciwzCg=="; // "site,depth\nCedar,3\n"
    hand_in(
        &file,
        json!([
            message(
                "survey-1",
                "2026-11-20T09:00:00Z",
                SAM,
                &[MAYA],
                "The first section is at https://docs.example.org/survey/1.",
                json!({"thread_id": "survey", "subject": "River survey"})
            ),
            message(
                "survey-2",
                "2026-11-21T09:00:00Z",
                MAYA,
                &[SAM],
                "Notes are in (https://docs.example.org/survey/1) and <https://maps.example.org/cedar?layer=depth|the map>。",
                json!({"thread_id": "survey", "subject": "Re: River survey",
                    "attachments": [{"name": "depths.csv", "media_type": "text/csv", "data": csv}]})
            ),
            message(
                "boat",
                "2026-11-29T09:00:00Z",
                MAYA,
                &[SAM],
                "Could you send me the boat key?",
                json!({"subject": "Boat"})
            ),
            message(
                "tide",
                "2026-11-28T09:00:00Z",
                MAYA,
                &[SAM],
                "I'll send the tide table.",
                // A thread's id can be an address. Nobody wrote it to be read.
                json!({"subject": "Tides", "thread_id": "https://mail.example.org/t/9"})
            ),
            // Maya is copied in, so it is one of her records, though not an exchange with her.
            message(
                "group",
                "2026-11-27T09:00:00Z",
                "tomas",
                &[SAM, MAYA],
                "The trailer is ready.",
                json!({"subject": "Trailer"})
            ),
            // A name in the text matches nobody.
            message(
                "other",
                "2026-11-30T09:00:00Z",
                "tomas",
                &[SAM],
                "Maya has the plan: https://other.example.org/plan",
                json!({"subject": "Plan"})
            ),
        ]),
    );
    let now = t("2026-11-30T12:00:00Z");
    // Reads the ask as an item, and writes people events that name Maya.
    pass(&root, now);
    promise(&file, &root, "I'll send the tide table.", now);
    ask(
        &file,
        "POST",
        "/recommend",
        json!({"text": "Should I ask Maya for section two?", "about": "maya", "wait_ms": 0}),
    );
    ask(
        &file,
        "POST",
        "/intake",
        json!({"action": "observe", "entity": "maya", "when": "a draft is long",
            "then": "asks for one section at a time"}),
    );
    for (name, from, to) in [
        ("Reviews", "maya", "storage"),
        ("Covers for", "tomas", "maya"),
    ] {
        let draft = ask(
            &file,
            "POST",
            "/intake",
            json!({"action": "draft", "input": {"mode": "link", "name": name, "kind": "",
                "sentence": "Invented link.", "answers": ["up", "medium"], "from": from, "to": to}}),
        );
        ask(
            &file,
            "POST",
            "/intake",
            json!({"action": "confirm", "id": draft["id"]}),
        );
    }

    let view = entity(&file, "maya");
    let o = &view["overview"];
    let total = |name: &str| o["node"]["totals"][name].clone();
    assert_eq!(o["node"]["state"], "active");
    assert_eq!(o["node"]["last"], "2026-11-29T09:00:00Z");
    assert_eq!((total("records"), total("decisions")), (json!(5), json!(1)));
    assert_eq!(total("promises"), 2, "the boat key and the tide table");
    // Two confirmed links. Tomas's also counts the record they are both on.
    assert_eq!(total("links"), 2);
    assert_eq!(o["links"].as_array().unwrap().len(), 2);

    let places = &o["places"];
    assert_eq!(
        names(&places["threads"]),
        ["Boat", "Tides", "Trailer", "River survey"]
    );
    assert_eq!(
        places["threads"]["items"][3],
        json!({"name": "River survey", "at": "2026-11-21T09:00:00Z", "source": "mail", "records": 2})
    );
    assert_eq!(names(&places["files"]), ["depths.csv"]);
    // As the records have them: no bracket, label or full stop, and each address once.
    assert_eq!(
        names(&places["links"]),
        [
            "https://docs.example.org/survey/1",
            "https://maps.example.org/cedar?layer=depth"
        ]
    );
    assert_eq!(places["links"]["items"][0]["records"], 2);
    assert_eq!(places["links"]["total"], 2);

    // The count on the panel and the list behind it are one set. Events the app wrote
    // about Maya are not records, and the record that only names her in its text is not hers.
    let list = read(&file, "/view/entity/maya/records");
    assert_eq!(list["total"], 5, "{list}");
    let rows: Vec<_> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["title"].as_str().unwrap(),
                r["direction"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Boat", "Received"),
            ("Tides", "Received"),
            ("Trailer", "Message"),
            ("River survey", "Received"),
            ("River survey", "Sent"),
        ]
    );
    assert_eq!(list["items"][0]["source"], "mail");

    // With nothing attached there is no date and no place, and none is made up.
    let empty = entity(&file, "planning");
    let o = &empty["overview"];
    assert_eq!(
        (&o["node"]["state"], &o["node"]["last"]),
        (&json!("quiet"), &json!(""))
    );
    for group in ["threads", "files", "links"] {
        assert_eq!(
            o["places"][group],
            json!({"total": 0, "items": []}),
            "{group}"
        );
    }
    assert_eq!(read(&file, "/view/entity/planning/records")["total"], 0);
    running.stop();
}

/// How someone answers you is counted from the messages that went to them alone, each once
/// its two days have been read to the end. A comparison about them starts from that count.
#[test]
fn how_someone_answers_you_is_counted_on_what_went_to_them_alone() {
    let root = people("details-answers");
    let now = t("2026-11-30T12:00:00Z");
    let clock = Arc::new(ManualClock::new(now));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let reply = || {
        let view = entity(&file, "maya");
        let parts = view["modelled"].as_array().unwrap();
        let reply = parts.iter().find(|m| m["part"] == "people/replied");
        reply.unwrap()["method"].clone()
    };
    let pack = reply();
    assert_eq!(
        (&pack["counted"], &pack["chance"]),
        (&Value::Null, &json!(0.5))
    );

    // Answered after 10, 20 and 30 minutes, and never. A note to her and Tomas asks neither
    // of them, and she still has time for what you sent yesterday.
    let sent = |id: &str, at: &str, to: &[&str]| message(id, at, SAM, to, "A note.", json!({}));
    let answer = |thread: &str, at: &str| {
        let id = format!("{thread}-answer");
        message(
            &id,
            at,
            MAYA,
            &[SAM],
            "Thanks.",
            json!({"thread_id": thread}),
        )
    };
    hand_in(
        &file,
        json!([
            sent("a", "2026-11-10T09:00:00Z", &[MAYA]),
            answer("a", "2026-11-10T09:10:00Z"),
            sent("b", "2026-11-11T09:00:00Z", &[MAYA]),
            answer("b", "2026-11-11T09:20:00Z"),
            sent("c", "2026-11-12T09:00:00Z", &[MAYA]),
            answer("c", "2026-11-12T09:30:00Z"),
            sent("d", "2026-11-16T09:00:00Z", &[MAYA]),
            sent(
                "both",
                "2026-11-19T09:00:00Z",
                &[MAYA, "tomas@example.invalid"]
            ),
            sent("late", "2026-11-29T15:00:00Z", &[MAYA]),
        ]),
    );
    pass(&root, now);
    assert_eq!(reply(), pack, "no one knows yet how far the mail was read");
    let mark = "2026-11-30T12:00:00Z";
    let read_on = json!({"source": "mail", "account_id": SAM, "records": [],
        "cursor": {"position": mark, "watermark": mark}});
    ask(&file, "POST", "/ingest", read_on);
    let theirs = reply();
    let counted = &theirs["counted"];
    assert_eq!(
        (&counted["asks"], &counted["replies"], &counted["days"]),
        (&json!(4), &json!(3), &json!(2.0))
    );
    let near = |v: &Value, n: f64| (v.as_f64().unwrap() - n).abs() < 1e-6;
    assert!(near(&counted["median"], 20. / 60.), "{counted}");
    // Three of the pack's even odds stand beside her four.
    assert!(near(&theirs["chance"], (3. + 1.5) / 7.), "{theirs}");
    running.stop();
}

/// The statements about an entity, as `(then, grounding, at, basis)`.
fn statements(view: &Value) -> Vec<[String; 4]> {
    let rows = view["overview"]["statements"].as_array().unwrap();
    rows.iter()
        .map(|r| {
            ["then", "grounding", "at", "basis"].map(|k| match &r[k] {
                Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect(),
                v => v.as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

#[test]
fn each_statement_has_its_grounding_and_the_day_it_was_seen_or_stated() {
    let root = people("details-statements");
    let clock = Arc::new(ManualClock::new(t("2026-11-01T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let intake = |body: Value| ask(&file, "POST", "/intake", body);

    // One a record supports, seen before the one you state about her.
    let db = Db::open(&root).unwrap();
    let memory = memory::Memory::open(&db).unwrap();
    let at = t("2026-10-20T09:00:00Z");
    let line = memory::Line {
        record: "note-1".into(),
        source: "mail".into(),
        at,
        from: MAYA.into(),
        text: "Send me one section at a time.".into(),
    };
    memory
        .store_episode(
            &memory::Episode {
                id: "ep-1".into(),
                thread: "drafts".into(),
                about: vec!["maya".into()],
                lines: vec![line],
                importance: 0.3,
            },
            at,
        )
        .unwrap();
    let claim = memory::Claim {
        about: "maya".into(),
        situation: "a draft is long".into(),
        behaviour: "asks for one section at a time".into(),
    };
    memory.propose(&claim, &["note-1".into()], at).unwrap();
    intake(
        json!({"action": "observe", "entity": "maya", "when": "a date is at risk",
        "then": "asks for the date in writing"}),
    );

    let view = entity(&file, "maya");
    let rows = statements(&view);
    assert_eq!(
        view["overview"]["node"]["totals"]["statements"],
        rows.len(),
        "the total and the list are one count"
    );
    let held: BTreeSet<_> = rows[..2]
        .iter()
        .map(|r| (r[0].as_str(), r[1].as_str(), r[2].as_str()))
        .collect();
    assert_eq!(
        held,
        BTreeSet::from([
            (
                "asks for one section at a time",
                "observed",
                "2026-10-20T09:00:00Z"
            ),
            (
                "asks for the date in writing",
                "assumed",
                "2026-11-01T12:00:00Z"
            ),
        ])
    );
    let confidence = |i: usize| -> u32 {
        let basis = &rows[i][3];
        let (_, n) = basis
            .strip_suffix("% confidence")
            .unwrap()
            .rsplit_once(' ')
            .unwrap();
        n.parse().unwrap()
    };
    assert!(
        confidence(0) > confidence(1),
        "the most confident first: {rows:?}"
    );
    let about = read(&file, "/view/map?ask=about&entity=maya");
    let said = about["data"]["about"]["statements"].as_array().unwrap();
    for (row, said) in rows[..2].iter().zip(said) {
        let text = said["text"].as_str().unwrap();
        assert!(
            text.ends_with(&row[0]),
            "the panel and `map about` differ: {said} {rows:?}"
        );
    }
    // What her entity states follows, from the day she was added. What the pack takes for
    // granted of every person is nothing said of her: only the card has it, with her model.
    let stated = &rows[2..];
    assert!(!stated.is_empty());
    assert!(
        stated
            .iter()
            .all(|r| r[2] == "2026-03-01T00:00:00Z" && r[3] == "Your statement"),
        "{stated:?}"
    );
    let parts = view["modelled"].as_array().unwrap();
    for (row, part) in stated.iter().zip(parts) {
        assert_eq!(
            (&json!(row[0]), &json!(row[1])),
            (&part["part"], &part["grounding"])
        );
    }
    let assumed = &parts[stated.len()..];
    assert!(!assumed.is_empty());
    for part in assumed {
        assert!(part["part"].as_str().unwrap().starts_with("people/"));
    }

    // What you stated about a thing keeps the day you last changed it.
    let draft = intake(
        json!({"action": "draft", "input": {"mode": "number", "name": "Aurora",
        "kind": "vendor", "sentence": "A vendor that quotes a renewal.",
        "answers": ["annual increase", "3", "15", "8", "80"]}}),
    );
    intake(json!({"action": "confirm", "id": draft["id"]}));
    let stated = || {
        let view = entity(&file, "aurora");
        let rows = statements(&view);
        assert_eq!(view["overview"]["node"]["totals"]["statements"], rows.len());
        let row = rows
            .iter()
            .find(|r| r[0].starts_with("annual increase"))
            .unwrap();
        assert_eq!(
            (row[1].as_str(), row[3].as_str()),
            ("assumed", "Your statement")
        );
        row[2].clone()
    };
    assert_eq!(stated(), "2026-11-01T12:00:00Z");
    clock.set(t("2026-11-05T12:00:00Z"));
    intake(
        json!({"action": "observe", "entity": "aurora", "when": "the quote is late",
        "then": "sends it within one week"}),
    );
    assert_eq!(
        stated(),
        "2026-11-01T12:00:00Z",
        "another change to the card is not this one"
    );
    clock.set(t("2026-11-09T12:00:00Z"));
    let was = entity(&file, "aurora")["overview"]["estimate"].clone();
    let mut now = was.clone();
    now["best"] = json!(9);
    intake(json!({"action": "estimate", "entity": "aurora", "previous": was, "range": now}));
    assert_eq!(stated(), "2026-11-09T12:00:00Z");
    running.stop();
}

/// What you state gets old. A second statement about the same situation shows the first
/// before anything is saved, and you replace it or keep both. One that nobody has said for
/// 90 days asks whether it still holds, for you and for an agent, until you say it does.
#[test]
fn what_you_stated_is_replaced_kept_or_confirmed_when_it_gets_old() {
    let root = people("details-again");
    let clock = Arc::new(ManualClock::new(t("2026-03-02T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    server::settings::set(&root, "endpoints.default", "hosted").unwrap();
    let act = |action: &str, more: Value| {
        let mut body = json!({"action": action, "entity": "maya"});
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        ask(&file, "POST", "/intake", body)
    };
    let observe = |when: &str, then: &str| act("observe", json!({"when": when, "then": then}));
    let rows = || {
        entity(&file, "maya")["panels"]["beliefs"]["data"]["rows"]
            .as_array()
            .unwrap()
            .clone()
    };
    let said = || -> BTreeSet<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        let rows = rows();
        rows.iter()
            .map(|r| (text(&r["when"]), text(&r["then"])))
            .collect()
    };
    let of = |rows: &[(&str, &str)]| -> BTreeSet<(String, String)> {
        let own = rows.iter().map(|(a, b)| (a.to_string(), b.to_string()));
        own.collect()
    };
    let risk = ("a date is at risk", "asks for a call the same day");
    let first = ("a draft is long", "asks for one section at a time");
    let second = ("Maya gets a long draft from you", "reads it in one go");

    // Two situations: nothing to ask.
    assert!(observe(risk.0, risk.1).get("held").is_none());
    assert!(observe(first.0, first.1).get("held").is_none());
    assert_eq!(said(), of(&[risk, first]));

    clock.set(t("2026-03-20T12:00:00Z"));
    let asked = observe(second.0, second.1);
    let held = asked["held"].as_array().unwrap();
    assert_eq!(held.len(), 1, "{asked}");
    assert_eq!(
        (&held[0]["then"], &held[0]["at"]),
        (&json!(first.1), &json!("2026-03-02T12:00:00Z"))
    );
    assert_eq!(said(), of(&[risk, first]), "nothing is saved yet");
    act(
        "edit",
        json!({"id": held[0]["id"], "when": second.0, "then": second.1}),
    );
    assert_eq!(said(), of(&[risk, second]));
    act(
        "observe",
        json!({"when": first.0, "then": first.1, "both": true}),
    );
    assert_eq!(said(), of(&[risk, first, second]));

    let state = || {
        let rows = rows();
        let row = rows.iter().find(|r| r["when"] == risk.0).unwrap();
        let state = &row["state"];
        let known = ask(&file, "POST", "/context", json!({"entity": "maya"}));
        let known = known
            .as_str()
            .unwrap()
            .contains("check that it still holds");
        (
            row["old"].clone(),
            state["text"].clone(),
            state["tone"].clone(),
            row["lastSeen"].clone(),
            known,
        )
    };
    let day = json!("2026-03-02T12:00:00Z");
    clock.set(t("2026-05-31T11:59:59Z"));
    let active = |day: &Value| {
        let text = json!("Stated · active");
        (json!(false), text, json!("neutral"), day.clone(), false)
    };
    assert_eq!(state(), active(&day));
    clock.set(t("2026-05-31T12:00:00Z"));
    let check = json!("Stated · check that it still holds");
    assert_eq!(state(), (json!(true), check, json!("warn"), day, true));
    let reply = observe(risk.0, risk.1);
    assert_eq!(
        reply["message"],
        "The card says so already. It is confirmed as of today."
    );
    assert_eq!(state(), active(&json!("2026-05-31T12:00:00Z")));
    assert_eq!(said().len(), 3);
    running.stop();
}

/// What a card says of someone can be a year old.
#[test]
fn a_name_and_a_description_are_corrected_and_the_old_words_stay_in_the_history() {
    let root = people("details-describe");
    let clock = Arc::new(ManualClock::new(t("2026-03-02T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let describe = |name: &str, about: &str| {
        let body = json!({"action": "describe", "entity": "maya", "name": name, "about": about});
        send_json(&file, "POST", "/intake", &body)
    };
    // The words of the card, and what its history says it said before.
    let card = || {
        let card = entity(&file, "maya");
        let log = card["panels"]["changes"]["data"]["items"].to_string();
        let before = log.split("Before: ").skip(1);
        let before = before.map(|s| s.split('"').next().unwrap().to_owned());
        let before: Vec<String> = before.collect();
        let text = |key: &str| card[key].as_str().map(str::to_owned);
        (text("name").unwrap(), text("about"), before)
    };
    let own = |name: &str, about: Option<&str>, before: &[&str]| {
        let before: Vec<String> = before.iter().map(|s| s.to_string()).collect();
        (name.to_owned(), about.map(str::to_owned), before)
    };
    assert_eq!(card(), own("maya", None, &[]));

    clock.set(t("2026-03-20T12:00:00Z"));
    let (code, reply) = describe("Maya Quill", " Runs the lock repairs ");
    assert_eq!(code, 200, "{reply}");
    let now = own("Maya Quill", Some("Runs the lock repairs"), &["maya"]);
    assert_eq!(card(), now);

    for (name, about, why) in [
        (" ", "Runs the ferry", "Give a name"),
        ("Maya Quill", "Runs the ferry\nand the locks", "Give a name"),
        ("Maya Quill", "Runs the lock repairs", "unchanged"),
    ] {
        let (code, reply) = describe(name, about);
        assert_eq!(code, 400);
        assert!(reply.to_string().contains(why), "{reply}");
    }
    assert_eq!(card(), now, "nothing was saved");

    // A line that no longer holds can also go without a new one.
    assert_eq!(describe("Maya Quill", "").0, 200);
    let before = ["Maya Quill · Runs the lock repairs", "maya"];
    assert_eq!(card(), own("Maya Quill", None, &before));
    running.stop();
}

/// A calendar read today dates every meeting by today, those of last week and of next week.
#[test]
fn a_meeting_counts_on_the_day_it_takes_place_and_never_when_it_was_called_off() {
    let root = people("details-meetings");
    let now = "2026-03-20T12:00:00Z";
    let running = serve(&root, &Arc::new(ManualClock::new(t(now))));
    let file = running.info().clone();
    let sitting = |id: &str, start: &str, title: &str, more: Value| {
        let mut m = json!({"type": "event", "native_id": id, "source_ts": now, "title": title,
            "organiser": MAYA, "attendees": [SAM], "start": start});
        for (k, v) in more.as_object().unwrap() {
            m[k] = v.clone();
        }
        m
    };
    let wrote = "2026-03-19T09:00:00Z";
    let held = "2026-03-17T10:00:00Z";
    let ahead = "2026-03-31T10:00:00Z";
    let since = || {
        let card = entity(&file, "maya");
        let links = card["overview"]["links"].as_array().unwrap();
        links.iter().find(|l| l["id"] == "tomas").unwrap()["since"].clone()
    };
    // One still ahead ties the two on it from the day it is known.
    let boat = json!({"attendees": [SAM, "tomas"]});
    hand_in(&file, json!([sitting("ahead", ahead, "Boat day", boat)]));
    assert_eq!(since(), now);
    hand_in(
        &file,
        json!([
            message(
                "tide",
                wrote,
                MAYA,
                &[SAM],
                "The tide table is on the boat.",
                json!({"subject": "Tide"})
            ),
            sitting(
                "held",
                held,
                "Lock repairs",
                json!({"attendees": [SAM, "tomas"]})
            ),
            sitting(
                "off",
                "2026-03-18T10:00:00Z",
                "Canceled: Ferry times",
                json!({})
            ),
            sitting(
                "declined",
                "2026-03-25T10:00:00Z",
                "Rope count",
                json!({"status": "cancelled"})
            ),
        ]),
    );
    let card = entity(&file, "maya");
    let seen: Vec<_> = card["overview"]["recent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["at"].as_str().unwrap(), r["title"].as_str().unwrap()))
        .collect();
    assert_eq!(seen, [(wrote, "Tide"), (held, "Lock repairs")], "{card}");
    let node = &card["overview"]["node"];
    assert_eq!(node["totals"]["meetings"], 2, "{node}");
    assert_eq!(node["last"], wrote, "{node}");
    let why = card["overview"]["why"].as_str().unwrap();
    assert!(why.contains("2 records in 30 days"), "{why}");
    assert_eq!(
        card["overview"]["meets"],
        json!({"title": "Boat day", "at": ahead})
    );
    assert_eq!(since(), held);
    // The page of all records says when each took place, and has the one ahead.
    let all = read(&file, "/view/entity/maya/records?page=1");
    let all = all["items"].as_array().unwrap().iter();
    let all: Vec<_> = all.map(|r| r["at"].as_str().unwrap()).collect();
    assert_eq!(all, [ahead, wrote, held]);
    running.stop();
}

#[test]
fn every_record_is_on_one_page_newest_first() {
    let root = people("details-pages");
    let clock = Arc::new(ManualClock::new(t("2026-06-01T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let records: Vec<Value> = (0..45)
        .map(|n| {
            message(
                &format!("n{n}"),
                &format!("2026-05-{:02}T{:02}:00:00Z", 1 + n % 28, n % 24),
                MAYA,
                &[SAM],
                &format!("Reading {n}: https://example.org/{n}"),
                json!({"subject": format!("Reading {n}")}),
            )
        })
        .collect();
    hand_in(&file, json!(records));
    let mut seen = Vec::new();
    for page in 1..=3 {
        let list = read(&file, &format!("/view/entity/maya/records?page={page}"));
        assert_eq!((&list["total"], &list["pages"]), (&json!(45), &json!(3)));
        for r in list["items"].as_array().unwrap() {
            seen.push((
                r["at"].as_str().unwrap().to_owned(),
                r["title"].as_str().unwrap().to_owned(),
            ));
        }
    }
    assert_eq!(seen.len(), 45);
    assert!(seen.windows(2).all(|w| w[0].0 >= w[1].0), "{seen:?}");
    assert_eq!(seen.iter().map(|r| &r.1).collect::<BTreeSet<_>>().len(), 45);
    // Past the end there is nothing, rather than the last page again.
    let past = read(&file, "/view/entity/maya/records?page=4");
    assert_eq!(past["items"], json!([]));

    // The short lists are cut, and say out of how many.
    let places = &entity(&file, "maya")["overview"]["places"];
    for group in ["threads", "links"] {
        assert_eq!(places[group]["total"], 45, "{group}");
        assert_eq!(
            places[group]["items"].as_array().unwrap().len(),
            5,
            "{group}"
        );
    }
    let (code, why) = send_json(
        &file,
        "GET",
        "/view/entity/maya/records?page=two",
        &Value::Null,
    );
    assert_eq!(code, 400, "{why}");
    running.stop();
}

#[test]
fn project_record_ids_are_explicit_scoped_unique_and_revocable() {
    let root = people("details-project-thread");
    let work = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/work");
    copy_dir(&work, &root.join("packs/work"));
    let clock = Arc::new(ManualClock::new(t("2026-11-30T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    server::settings::set(&root, "endpoints.public", "hosted").unwrap();
    server::settings::set(&root, "endpoints.mail", "local").unwrap();
    let project = |name: &str| {
        json!({"mode":"thing","name":name,"kind":"work/project",
        "sentence":"A river survey.","event":"A milestone slips","dependencies":"Review",
        "prediction":"Will it land?","source":"public"})
    };
    let import = |world: Value, apply| {
        ask(
            &file,
            "POST",
            "/intake",
            json!({"action":"import","world":world,"apply":apply}),
        )
    };
    import(
        json!({"entities":[project("Cedar"),project("Delta")]}),
        true,
    );
    let msg = |id: &str, thread: &str| {
        message(
            id,
            "2026-11-28T12:00:00Z",
            MAYA,
            &[SAM],
            id,
            json!({"subject":"Cedar river survey","thread_id":thread}),
        )
    };
    hand_in(
        &file,
        json!([
            msg("requested", "survey"),
            msg("response", "survey"),
            msg("same subject", "other"),
            msg("different case", "Survey")
        ]),
    );
    ask(
        &file,
        "POST",
        "/ingest",
        json!({"source":"mail","account_id":"another",
        "records":[msg("same thread id in another account","survey")]}),
    );
    for change in [
        json!({"action":"add","source":"second"}),
        json!({"action":"allow","source":"second","on":"all","value":""}),
    ] {
        ask(&file, "POST", "/scope", change);
    }
    ask(
        &file,
        "POST",
        "/ingest",
        json!({"source":"second","account_id":SAM,
        "records":[msg("same thread id at another source","survey")]}),
    );
    let card = || entity(&file, "cedar")["overview"].clone();
    let bind = |id: &str, remove: bool| {
        json!({"identifiers":[{"entity":id,"source":"mail",
        "account_id":SAM,"field":"thread_id","value":"survey","remove":remove}]})
    };
    assert_eq!(card()["node"]["last"], "");
    assert_eq!(card()["node"]["local"], false);
    // #183. Only this account has two messages in the thread.
    let world = read(&file, "/view/world");
    let suggested = world["panels"]["found"]["data"]["identifiers"]
        .as_array()
        .unwrap();
    let survey = suggested.iter().find(|s| s["value"] == "survey").unwrap();
    assert_eq!(survey["count"], 2);
    assert_eq!(survey["source"], "mail");
    assert_eq!(survey["account_id"], SAM);
    // A thread's own value is often a message id. Its subject says which one it is.
    assert_eq!(survey["about"], "Cedar river survey", "{survey}");
    let preview = import(bind("cedar", false), false);
    assert_eq!(preview["identifiers"][0]["value"], "survey");
    assert_eq!(card()["node"]["totals"]["records"], 0);
    ask(
        &file,
        "POST",
        "/intake",
        json!({"action":"tie","entity":"cedar","id":survey["id"]}),
    );
    assert_eq!(card()["node"]["totals"]["records"], 2);
    import(bind("cedar", true), true);
    assert_eq!(card()["node"]["totals"]["records"], 0);
    import(bind("cedar", false), true);
    let attached = card();
    assert_eq!(attached["node"]["local"], true);
    assert!(
        ask(&file, "POST", "/context", json!({"entity":"cedar"}))
            .as_str()
            .unwrap()
            .starts_with("http://127.0.0.1")
    );
    assert_eq!(attached["node"]["totals"]["records"], 2);
    assert_eq!(attached["node"]["last"], "2026-11-28T12:00:00Z");
    assert_eq!(attached["node"]["state"], "active");
    assert_eq!(
        names(&attached["places"]["threads"]),
        ["Cedar river survey"]
    );
    assert_eq!(attached["places"]["threads"]["items"][0]["records"], 2);
    import(bind("delta", false), true);
    assert_eq!(card()["node"]["totals"]["records"], 0);
    assert_eq!(
        entity(&file, "delta")["overview"]["node"]["totals"]["records"],
        0
    );
    import(bind("delta", true), true);
    assert_eq!(card()["node"]["totals"]["records"], 2);
    import(bind("cedar", true), true);
    assert_eq!(card()["node"]["last"], "");
    assert_eq!(card()["node"]["local"], false);

    // Same source and value, different field. Only the channel's own message joins.
    let channel = json!({"identifiers":[{"entity":"cedar","source":"mail",
        "account_id":SAM,"field":"channel_id","value":"survey"}]});
    import(channel, true);
    assert_eq!(card()["node"]["totals"]["records"], 0);
    let mut post = msg("chat thread", "chat-1");
    post["channel_id"] = json!("survey");
    ask(
        &file,
        "POST",
        "/ingest",
        json!({"source":"mail","account_id":SAM,"records":[post]}),
    );
    assert_eq!(card()["node"]["totals"]["records"], 1);

    // A decision you described in this project shows your words, not a bare "Described".
    let words = "Should I ask Maya for the survey?";
    ask(
        &file,
        "POST",
        "/recommend",
        json!({"text": words, "about": "maya", "project": "cedar", "wait_ms": 0}),
    );
    let described = &card()["recent"][0];
    assert_eq!(described["title"], "Described", "{described}");
    assert_eq!(described["body"], words, "{described}");
    running.stop();
}
