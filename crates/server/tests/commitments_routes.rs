//! The routes of `rehearsal items` over real HTTP (package 4.4, Builds 3, 8 and 11):
//! `GET /items` lists open items in both directions and the "maybe" list;
//! `POST /items/{id}/confirm`, `/dismiss` and `/correct` answer one. Every name and text
//! here is invented.

mod support;

use std::collections::BTreeMap;
use std::path::Path;

use commitments::extract::{Extraction, FoundKind, NoPeople};
use commitments::records::Record;
use commitments::{Commitments, Found};
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, EventId, EventType, Time, Value};
use serde_json::json;
use store::Db;
use support::*;

const YOU: &str = "me@example.com";
const MAYA: &str = "maya@example.org";

fn message(id: &str, at: Time, from: &str, to: &str, body: &str) -> Event {
    let fields = BTreeMap::from([
        ("is_from_self".to_owned(), Value::Bool(from == YOU)),
        ("sender_id".to_owned(), Value::Text(from.into())),
        (
            "recipients".to_owned(),
            Value::Text(json!({"to": [to], "cc": []}).to_string()),
        ),
        (
            "seen_via".to_owned(),
            Value::Text(
                json!([{"source": "mail", "account_id": "a", "native_id": id}]).to_string(),
            ),
        ),
        ("thread_id".to_owned(), Value::Text(format!("thread-{id}"))),
        ("body_text".to_owned(), Value::Text(body.into())),
    ]);
    Event {
        id: EventId::new(id),
        kind: EventType::new("message"),
        at,
        recorded_at: at,
        entities: Vec::new(),
        fields,
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

fn promise(sentence: &str, what: &str, due: Option<&str>) -> Found {
    Found {
        sentence: sentence.into(),
        what: what.into(),
        owner: "author".into(),
        to: "recipient".into(),
        due: due.map(str::to_owned),
        kind: FoundKind::Other,
        confidence: 0.9,
        same_as: None,
    }
}

/// Three promises found the day before the server's clock: Maya's to you, yours to
/// Maya, and one by a voice a transcript does not name. The source is new, so all three
/// are in "maybe". Returns their ids in that order.
fn promised(root: &Path) -> Vec<String> {
    let db = Db::open(root).unwrap();
    let c = Commitments::open(&db).unwrap();
    let said = [
        (
            "m1",
            MAYA,
            YOU,
            promise(
                "I'll send the floor plan by Friday.",
                "send the floor plan",
                Some("2026-12-04"),
            ),
        ),
        (
            "m2",
            YOU,
            MAYA,
            promise(
                "I'll check the quote by Thursday.",
                "check the quote",
                Some("2026-12-03"),
            ),
        ),
        (
            "m3",
            "Speaker 3",
            YOU,
            promise("I'll draft the agenda.", "draft the agenda", None),
        ),
    ];
    let mut ids = Vec::new();
    for (n, (id, from, to, found)) in said.into_iter().enumerate() {
        let at = t("2026-11-30T09:00:00Z").plus(kernel::nouns::Span(60 * n as i64));
        let e = message(id, at, from, to, &found.sentence);
        db.append(LogId::Observed, at, &[Row::Event(e.clone())], None)
            .unwrap();
        let seq: i64 = db
            .read_sql(|c| c.query_row("SELECT seq FROM observed WHERE id = ?1", [id], |r| r.get(0)))
            .unwrap();
        let extraction = Extraction {
            found: vec![found],
            label: String::new(),
        };
        ids.extend(
            c.apply(&Record::of(seq, e), &extraction, &NoPeople, at)
                .unwrap()
                .items,
        );
    }
    ids
}

fn items(file: &server::ServerFile) -> serde_json::Value {
    let (code, body) = get(file, "/items");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn ids(list: &serde_json::Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect()
}

#[test]
fn items_are_listed_and_answered_through_the_server() {
    let root = folder("commitments-routes");
    let [theirs, yours, unnamed] = <[String; 3]>::try_from(promised(&root)).unwrap();
    // Every source goes to a hosted model, so the terminal shows every item (issue 263).
    std::fs::write(
        root.join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\nwork = \"hosted\"\n",
    )
    .unwrap();
    let running = start_with(&root, vec![server::commitments_routes::routes()], vec![]);
    let file = running.info().clone();

    let listed = items(&file);
    assert_eq!(ids(&listed["maybe"]).len(), 3, "{listed}");
    assert_eq!(listed["you_owe"], json!([]));
    assert_eq!(listed["owed_to_you"], json!([]));
    assert_eq!(listed["sources"][0]["source"], "mail");
    assert_eq!(listed["sources"][0]["shows_open"], false);
    let first = &listed["maybe"][0];
    assert!(first["leaves_at"].is_string(), "{first}");
    assert!(first["sentence"].is_string(), "{first}");

    // Confirmed, Maya's promise is owed to you; yours, once confirmed, is yours.
    let (code, item) = send_json(
        &file,
        "POST",
        &format!("/items/{theirs}/confirm"),
        &json!({}),
    );
    assert_eq!(
        (code, item["state"].as_str()),
        (200, Some("open")),
        "{item}"
    );
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/items/{yours}/confirm"),
        &json!({}),
    );
    assert_eq!(code, 200);

    // An unnamed speaker's promise is confirmed only with its owner named.
    let (code, refused) = send_json(
        &file,
        "POST",
        &format!("/items/{unnamed}/confirm"),
        &json!({}),
    );
    assert_eq!(code, 400, "{refused}");
    let (code, item) = send_json(
        &file,
        "POST",
        &format!("/items/{unnamed}/confirm"),
        &json!({"owner": "dan@example.org"}),
    );
    assert_eq!(code, 200, "{item}");
    assert_eq!(item["owner"]["handle"], "dan@example.org");

    // A corrected date, and a date that is not one.
    let (code, item) = send_json(
        &file,
        "POST",
        &format!("/items/{theirs}/correct"),
        &json!({"due": "2026-12-08"}),
    );
    assert_eq!(code, 200, "{item}");
    assert_eq!(item["due"], "2026-12-08T23:59:59Z");
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/items/{theirs}/correct"),
        &json!({"due": "soon"}),
    );
    assert_eq!(code, 400);
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/items/{theirs}/correct"),
        &json!({"when": "2026-12-08"}),
    );
    assert_eq!(code, 400, "an unknown field");

    let listed = items(&file);
    assert_eq!(ids(&listed["you_owe"]), vec![yours.as_str()]);
    assert_eq!(
        ids(&listed["owed_to_you"]),
        vec![theirs.as_str(), unnamed.as_str()]
    );
    assert_eq!(listed["maybe"], json!([]));
    assert_eq!(listed["owed_to_you"][0]["due"], "2026-12-08T23:59:59Z");

    // Dismissed, it leaves the lists; an item that has ended takes no more answers.
    let (code, item) = send_json(
        &file,
        "POST",
        &format!("/items/{yours}/dismiss"),
        &json!({}),
    );
    assert_eq!((code, item["state"].as_str()), (200, Some("dismissed")));
    assert_eq!(items(&file)["you_owe"], json!([]));
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/items/{yours}/confirm"),
        &json!({}),
    );
    assert_eq!(code, 400);
    let (code, _) = send_json(&file, "POST", "/items/ai-none/dismiss", &json!({}));
    assert_eq!(code, 404);
    let listed = items(&file);
    assert_eq!(
        listed["sources"][0]["confirmed"], 2,
        "the last answer counts"
    );
    assert_eq!(listed["sources"][0]["dismissed"], 1);
}

#[test]
fn a_folder_that_never_held_an_item_lists_none_and_makes_no_tables() {
    let root = folder("commitments-none");
    let running = start_with(&root, vec![server::commitments_routes::routes()], vec![]);
    let file = running.info().clone();
    assert_eq!(
        items(&file),
        json!({"you_owe": [], "waiting_sessions": [], "owed_to_you": [], "maybe": [],
            "sources": [], "unconfirmed_people": 0,
            "withheld": {"you_owe": 0, "owed_to_you": 0, "maybe": 0},
            "address": format!("http://127.0.0.1:{}/today", file.port)})
    );
    let (code, _) = send_json(&file, "POST", "/items/ai-none/confirm", &json!({}));
    assert_eq!(code, 404);
    drop(running);
    let db = Db::open(&root).unwrap();
    assert!(!commitments::present(&db).unwrap());
}
