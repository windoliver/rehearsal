//! The details beside the map (issue #166) over real HTTP, on a server started in this
//! process with a clock that moves only when told: whether an entity is active or quiet,
//! the totals of what is attached to it, the places its records point to, and its records
//! in pages. The world is the people pack and its invented people. No run calls a model.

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
    (job.run)(&JobContext { db: &db, now }).unwrap();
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
                json!({"subject": "Tides"})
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
    let d = &view["overview"]["details"];
    assert_eq!(d["state"], "active", "{d}");
    assert_eq!(d["last"], "2026-11-29T09:00:00Z");
    // Two confirmed links, and Tomas, who is in one record with her.
    assert_eq!(
        d["totals"],
        json!({"records": 5, "statements": d["statements"].as_array().unwrap().len(), "links": 3,
            "questions": 1, "requests": 1, "promises": 1}),
    );
    assert_eq!(
        d["why"],
        "Named in 1 open question, 1 open request and 1 open promise. 1 confirmed link points to it. 5 records in the last 30 days."
    );
    // What you stated comes first, with its grounding and date: no record supports it.
    // How the pack models her follows, and has no date to show.
    let parts = view["modelled"].as_array().unwrap();
    assert_eq!(d["statements"].as_array().unwrap().len(), 1 + parts.len());
    assert!(!parts.is_empty());
    assert_eq!(
        d["statements"][0],
        json!({"when": "a draft is long", "then": "asks for one section at a time",
            "grounding": "assumed", "at": "2026-11-30",
            "basis": "Your statement · Stated · active · 60% confidence"})
    );
    assert_eq!(
        d["statements"][1],
        json!({"then": parts[0]["part"], "grounding": parts[0]["grounding"]})
    );

    let more = &d["more"];
    assert_eq!(
        names(&more["threads"]),
        ["Boat", "Tides", "Trailer", "River survey"]
    );
    assert_eq!(
        more["threads"]["items"][3],
        json!({"name": "River survey", "at": "2026-11-21T09:00:00Z", "source": "mail", "records": 2})
    );
    assert_eq!(names(&more["files"]), ["depths.csv"]);
    // As the records have them: no bracket, label or full stop, and each address once.
    assert_eq!(
        names(&more["links"]),
        [
            "https://docs.example.org/survey/1",
            "https://maps.example.org/cedar?layer=depth"
        ]
    );
    assert_eq!(more["links"]["items"][0]["records"], 2);
    assert_eq!(more["links"]["total"], 2);

    // The count on the panel and the list behind it are one set. Events the app wrote
    // about Maya are not records, and the record that only names her in its text is not hers.
    let list = read(&file, "/view/entity/maya/records");
    assert_eq!(list["total"], 5, "{list}");
    let rows: Vec<_> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["title"].as_str().unwrap(), r["what"].as_str().unwrap()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Boat", "Received message"),
            ("Tides", "Received message"),
            ("Trailer", "Received message"),
            ("Re: River survey", "Received message"),
            ("River survey", "Sent message"),
        ]
    );
    assert_eq!(list["items"][0]["source"], "mail");

    // Nothing attached says so, with no date made up for it.
    let empty = entity(&file, "planning");
    let d = &empty["overview"]["details"];
    assert_eq!((&d["state"], &d["last"]), (&Value::Null, &Value::Null));
    assert_eq!(d["totals"]["records"], 0);
    assert_eq!(
        d["why"],
        "Nothing open names it. No confirmed link points to it. No record in the last 30 days."
    );
    running.stop();
}

#[test]
fn an_entity_goes_quiet_by_the_apps_clock_unless_something_is_open() {
    let root = people("details-quiet");
    let clock = Arc::new(ManualClock::new(t("2026-06-01T12:00:00Z")));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    hand_in(
        &file,
        json!([
            message(
                "a",
                "2026-06-01T09:00:00Z",
                MAYA,
                &[SAM],
                "The oars are dry.",
                json!({})
            ),
            message(
                "b",
                "2026-06-01T09:00:00Z",
                "tomas",
                &[SAM],
                "The rope is coiled.",
                json!({})
            ),
        ]),
    );
    let state = |id: &str| entity(&file, id)["overview"]["details"]["state"].clone();
    clock.set(t("2026-07-31T09:00:00Z"));
    assert_eq!(state("maya"), "active", "60 days to the second");
    clock.set(t("2026-07-31T09:00:01Z"));
    assert_eq!(state("maya"), "quiet");
    ask(
        &file,
        "POST",
        "/recommend",
        json!({"text": "Should I ask Maya about the oars?", "about": "maya", "wait_ms": 0}),
    );
    assert_eq!(state("maya"), "active", "an open question keeps it active");
    assert_eq!(state("tomas"), "quiet");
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
    let more = &entity(&file, "maya")["overview"]["details"]["more"];
    for group in ["threads", "links"] {
        assert_eq!(more[group]["total"], 45, "{group}");
        assert_eq!(more[group]["items"].as_array().unwrap().len(), 5, "{group}");
    }
    running.stop();
}
