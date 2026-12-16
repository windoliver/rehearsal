//! End to end, with the real `rehearsal` binary: `items` lists what you owe, what is owed
//! to you and the "maybe" list, and `items confirm`, `correct` and `dismiss` answer them,
//! through the server it starts (package 4.4, Builds 3, 8 and 11); and the items section
//! of `context`, read through the slot 3.4 renders (Build 12). A coding-agent session
//! waiting for your answer is listed under "You owe" too (#274).
//!
//! The test runs on its own data folder and stops its server through `rehearsal down`,
//! even when it fails. Every name and text here is invented.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use commitments::extract::{Extraction, FoundKind, NoPeople};
use commitments::records::Record;
use commitments::{Commitments, Found};
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{EntityId, Event, EventId, EventType, Span, Time, Value};
use serde_json::json;
use store::Db;

const YOU: &str = "me@example.com";
const MAYA: &str = "maya@example.org";

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-items")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn rehearsal(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("the binary runs")
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", text(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stops the server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"]);
    }
}

fn now() -> Time {
    Time(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
    )
}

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

/// Maya's promise to you and yours to her, found an hour ago in a new source: both in
/// "maybe". Returns their ids.
fn promised(root: &Path) -> (String, String) {
    promised_by(root, Some("2099-01-09"))
}

/// The same promises, both with this date, or with none.
fn promised_by(root: &Path, due: Option<&str>) -> (String, String) {
    let db = Db::create(root).unwrap();
    let c = Commitments::open(&db).unwrap();
    let mut ids = Vec::new();
    let said = [
        (
            "m1",
            MAYA,
            YOU,
            "I'll send the seating plan by Friday.",
            "send the seating plan",
        ),
        (
            "m2",
            YOU,
            MAYA,
            "I'll confirm the caterer.",
            "confirm the caterer",
        ),
    ];
    for (n, (id, from, to, sentence, what)) in said.into_iter().enumerate() {
        let at = now().plus(Span(-3_600 + 60 * n as i64));
        let e = message(id, at, from, to, sentence);
        db.append(LogId::Observed, at, &[Row::Event(e.clone())], None)
            .unwrap();
        let seq: i64 = db
            .read_sql(|c| c.query_row("SELECT seq FROM observed WHERE id = ?1", [id], |r| r.get(0)))
            .unwrap();
        let found = Found {
            sentence: sentence.into(),
            what: what.into(),
            owner: "author".into(),
            to: "recipient".into(),
            due: due.map(str::to_owned),
            kind: FoundKind::Other,
            confidence: 0.9,
            same_as: None,
        };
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
    (ids[0].clone(), ids[1].clone())
}

/// Issue #274, sentence 2: a folder that holds no item, and a Claude Code session whose last
/// turn is its question to you. `items` lists the session under "You owe": its name, how
/// long it has waited, and the question.
#[test]
fn a_session_waiting_for_your_answer_is_listed_under_you_owe() {
    let folder = Folder(scratch("items-session"));
    let root = folder.0.clone();
    let db = Db::create(&root).unwrap();
    let log = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures/sessions/claude-code.jsonl");
    let events = sources::files::FileSource::new(
        kernel::nouns::SourceId::new("sessions"),
        log,
        sources::files::Format::AgentSession,
        now(),
    )
    .with_options(sources::files::Options {
        me: vec![YOU.into()],
        ..sources::files::Options::default()
    })
    .import()
    .unwrap_or_else(|r| panic!("{r}"))
    .events;
    let at = now();
    let rows: Vec<Row> = events
        .into_iter()
        .map(|e| {
            Row::Event(Event {
                recorded_at: at,
                ..e
            })
        })
        .collect();
    db.append(LogId::Observed, at, &rows, None).unwrap();
    drop(db);

    // Issue 263: while the session's source is kept on this machine, the terminal counts
    // the session and gives the screen's address, without its question.
    let out = ok(rehearsal(&root, &["items"]));
    assert!(
        out.contains("You owe (0)\n  1 more kept on this machine, not shown here.\n"),
        "{out}"
    );
    assert!(
        out.contains("Open them on this machine: http://127.0.0.1:"),
        "{out}"
    );
    assert!(!out.contains("staging"), "{out}");
    // Every source goes to a hosted model, so the terminal shows the session.
    fs::write(
        root.join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\nwork = \"hosted\"\n",
    )
    .unwrap();

    let out = ok(rehearsal(&root, &["items"]));
    assert!(out.contains("You owe (1)"), "{out}");
    assert!(
        out.contains("  Claude Code session “Kite launch page” in kite, asked "),
        "{out}"
    );
    assert!(out.contains(" days ago\n"), "{out}");
    assert!(
        out.contains("      \"Should I deploy it to staging now, or wait for Maya's review?\""),
        "{out}"
    );
    let json: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["items", "--json"]))).unwrap();
    assert_eq!(json["you_owe"], json!([]), "no item is stored for it");
    assert_eq!(
        json["waiting_sessions"][0]["asked_at"],
        "2026-12-08T10:20:00Z"
    );
}

/// Issue #264: a date read from an ask's text says so where `items` prints it.
#[test]
fn an_asks_date_read_from_its_text_says_so() {
    let folder = Folder(scratch("ask-date"));
    let root = folder.0.clone();
    let asks = "Can you send the floor plan by Friday?";
    let id = {
        let db = Db::create(&root).unwrap();
        let at = now().plus(Span(-3_600));
        let e = message("q1", at, MAYA, YOU, asks);
        db.append(LogId::Observed, at, &[Row::Event(e.clone())], None)
            .unwrap();
        let seq: i64 = db
            .read_sql(|c| c.query_row("SELECT seq FROM observed WHERE id = 'q1'", [], |r| r.get(0)))
            .unwrap();
        Commitments::open(&db)
            .unwrap()
            .asked(
                &Record::of(seq, e),
                asks,
                asks,
                Some(Time::parse("2099-01-09T23:59:59Z").unwrap()),
                0.9,
                "people/asked_you by rule",
                &NoPeople,
                at,
            )
            .unwrap()
    };
    // Every source goes to a hosted model, so the terminal shows every item (issue 263).
    fs::write(
        root.join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\nwork = \"hosted\"\n",
    )
    .unwrap();
    let out = ok(rehearsal(&root, &["items"]));
    assert!(
        out.contains(&format!(
            "{id}  {asks} to {MAYA}, due 2099-01-09 (read from the message)"
        )),
        "{out}"
    );
    // Issue 275: one item is "1 item", not "1 items".
    assert!(out.contains("mail: 1 item, 0 confirmed"), "{out}");
}

#[test]
fn items_in_both_directions_and_the_maybe_list_from_the_command_line() {
    let folder = Folder(scratch("items"));
    let root = folder.0.clone();
    let (theirs, yours) = promised(&root);
    // Every source goes to a hosted model, so the terminal shows every item (issue 263).
    fs::write(
        root.join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\nwork = \"hosted\"\n",
    )
    .unwrap();

    let out = ok(rehearsal(&root, &["items"]));
    assert!(out.contains("You owe (0)"), "{out}");
    assert!(out.contains("Owed to you (0)"), "{out}");
    assert!(out.contains("Maybe: confirm or dismiss (2)"), "{out}");
    assert!(
        out.contains("\"I'll send the seating plan by Friday.\""),
        "{out}"
    );
    assert!(
        out.contains("mail: 2 items, 0 confirmed, 0 dismissed, no answers yet, all to maybe"),
        "{out}"
    );

    let out = ok(rehearsal(&root, &["items", "confirm", &theirs]));
    assert!(out.contains(&format!("{theirs} is open.")), "{out}");
    let out = ok(rehearsal(
        &root,
        &["items", "correct", &theirs, "--due", "2099-01-16"],
    ));
    assert!(out.contains("due 2099-01-16"), "{out}");
    let out = ok(rehearsal(&root, &["items", "confirm", &yours]));
    assert!(out.contains(&format!("{yours} is open.")), "{out}");

    let out = ok(rehearsal(&root, &["items"]));
    assert!(out.contains("You owe (1)"), "{out}");
    assert!(
        out.contains(&format!(
            "{yours}  confirm the caterer to {MAYA}, due 2099-01-09"
        )),
        "{out}"
    );
    assert!(out.contains("Owed to you (1)"), "{out}");
    assert!(
        out.contains(&format!(
            "{theirs}  send the seating plan from {MAYA}, due 2099-01-16"
        )),
        "{out}"
    );
    assert!(out.contains("Maybe: confirm or dismiss (0)"), "{out}");

    let out = ok(rehearsal(&root, &["items", "dismiss", &yours]));
    assert!(out.contains(&format!("{yours} is dismissed.")), "{out}");
    let json: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["items", "--json"]))).unwrap();
    assert_eq!(json["you_owe"], json!([]));
    assert_eq!(json["owed_to_you"][0]["id"], theirs.as_str());
    assert_eq!(json["sources"][0]["dismissed"], 1);

    // Refused by the server, and a command it cannot read.
    let refused = rehearsal(&root, &["items", "confirm", &yours]);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused));
    assert!(text(&refused).contains("has ended"), "{}", text(&refused));
    let bad = rehearsal(&root, &["items", "correct", &theirs]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad));
    let bad = rehearsal(&root, &["items", "dismiss", &theirs, "--due", "2099-01-01"]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad));
}

/// `rehearsal` with `input` on standard input.
fn fed(root: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    child.wait_with_output().unwrap()
}

/// Issue #261: asks are read only from people you confirmed, so while people your
/// records name wait for review, `items` says how many and that their asks are not
/// listed. Neither a person you confirmed or ignored nor a list you only write to counts.
#[test]
fn items_says_how_many_people_in_your_records_are_not_confirmed() {
    let folder = Folder(scratch("unconfirmed"));
    let root = folder.0.clone();
    ok(rehearsal(&root, &["scope", "add", "chat"]));
    ok(rehearsal(&root, &["scope", "allow", "chat", "all"]));
    let at = |n: i64| now().plus(Span(-3_600 + 60 * n)).to_string();
    let message = |n: i64, from: &str, to: &str, body: &str| {
        json!({"type": "message", "native_id": n.to_string(), "thread_id": format!("t{n}"),
               "source_ts": at(n), "sender_id": from, "is_from_self": from == YOU,
               "recipients": {"to": [to]}, "body_text": body})
    };
    let (tomas, ann, rae, list) = (
        "tomas@example.org",
        "ann@example.org",
        "rae@example.org",
        "team@example.org",
    );
    let records = [
        message(
            1,
            tomas,
            YOU,
            "Can you check the Harbor rollback plan before Thursday?",
        ),
        message(2, tomas, YOU, "Thanks for the notes."),
        message(3, ann, YOU, "The survey is out."),
        message(4, ann, YOU, "Results next week."),
        message(5, rae, YOU, "Lunch moved to noon."),
        message(6, rae, YOU, "See you there."),
        message(7, YOU, list, "Agenda for Monday."),
        message(8, YOU, list, "Minutes from Monday."),
    ];
    let page = json!({"source": "chat", "account_id": YOU, "records": records}).to_string();
    ok(fed(&root, &["ingest", "--stdin"], &page));

    let three = "3 people in your records are not confirmed. Asks from them are not listed yet.";
    let out = ok(rehearsal(&root, &["items"]));
    assert!(out.contains(three), "{out}");
    assert!(out.contains("rehearsal intake list"), "{out}");
    assert!(out.contains("You owe (0)"), "{out}");
    let listed: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["items", "--json"]))).unwrap();
    assert_eq!(listed["unconfirmed_people"], 3, "{listed}");

    let drafts: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["intake", "list", "--json"]))).unwrap();
    let draft = |name: &str| {
        let found = drafts
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name);
        found.unwrap_or_else(|| panic!("no draft of {name}: {drafts}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let list_draft = draft(list);
    ok(rehearsal(&root, &["intake", "confirm", &draft(tomas)]));
    ok(rehearsal(&root, &["intake", "ignore", &draft(ann)]));
    let out = ok(rehearsal(&root, &["items"]));
    assert!(
        out.contains(
            "1 person in your records is not confirmed. Asks from them are not listed yet."
        ),
        "{out}"
    );

    ok(rehearsal(&root, &["intake", "confirm", &draft(rae)]));
    let out = ok(rehearsal(&root, &["items"]));
    assert!(!out.contains("not confirmed"), "{out}");
    let listed: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["items", "--json"]))).unwrap();
    assert_eq!(listed["unconfirmed_people"], 0, "{listed}");
    // The list still waits as a team, and is not a person.
    let drafts = ok(rehearsal(&root, &["intake", "list", "--json"]));
    assert!(drafts.contains(&list_draft), "{drafts}");
}

#[test]
fn a_promise_with_no_date_says_when_it_is_up_for_review() {
    let folder = Folder(scratch("items-undated"));
    let root = folder.0.clone();
    let (theirs, _) = promised_by(&root, None);
    // Every source goes to a hosted model, so the terminal shows every item (issue 263).
    fs::write(
        root.join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\nwork = \"hosted\"\n",
    )
    .unwrap();

    let json: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["items", "--json"]))).unwrap();
    let item = json["maybe"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == theirs.as_str())
        .expect("the promise is in maybe");
    assert_eq!(item["due"], serde_json::Value::Null);
    // Two weeks ahead: not a review that already happened.
    let review = item["review_at"].as_str().expect("a review date")[..10].to_owned();
    let today = jiff::Timestamp::now().to_string();
    assert!(review.as_str() > &today[..10], "{review}");

    let out = ok(rehearsal(&root, &["items"]));
    assert!(
        out.contains(&format!(
            "{theirs}  send the seating plan from {MAYA}, no date (review on {review})"
        )),
        "{out}"
    );
    assert!(!out.contains("reviewed"), "{out}");
}

#[test]
fn the_items_section_of_context_is_what_you_owe_them_and_what_they_owe_you() {
    let root = scratch("context");
    let (theirs, yours) = promised(&root);
    let db = Db::open(&root).unwrap();
    let c = Commitments::open(&db).unwrap();
    let maya = EntityId::new(MAYA);
    let slot = cli::modules::CONTEXT_ITEMS;

    // Both in "maybe": listed by the reader, but not on the card.
    let read = cli::items::context_items(&db, &maya).unwrap();
    assert_eq!(read.len(), 2);
    assert!(
        read.iter()
            .all(|i| i.state == server::context_items::State::Maybe)
    );
    assert!(slot.between(&db, &maya).unwrap().is_empty());

    let at = now();
    c.confirm(&theirs, None, &NoPeople, at).unwrap();
    c.confirm(&yours, None, &NoPeople, at).unwrap();
    assert_eq!(
        json!(slot.between(&db, &maya).unwrap()),
        json!([
            {"label": "You owe", "value": "I'll confirm the caterer."},
            {"label": "Owed to you", "value": "I'll send the seating plan by Friday."},
        ])
    );
    let text = slot
        .context(&db, &maya, server::context_items::Access::Text, || {
            Ok("Maya".into())
        })
        .unwrap();
    assert_eq!(
        text,
        "Maya\nYou owe  I'll confirm the caterer.\nOwed to you  I'll send the seating plan by Friday."
    );

    // Someone else's context has none of them, and an ended item leaves.
    assert!(
        cli::items::context_items(&db, &EntityId::new("dan@example.org"))
            .unwrap()
            .is_empty()
    );
    c.dismiss(&yours, &NoPeople, at).unwrap();
    assert_eq!(slot.between(&db, &maya).unwrap().len(), 1);
    drop(db);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_folder_that_never_held_an_item_has_no_items_section_and_gets_no_tables() {
    let root = scratch("context-none");
    let db = Db::create(&root).unwrap();
    assert!(
        cli::items::context_items(&db, &EntityId::new(MAYA))
            .unwrap()
            .is_empty()
    );
    assert!(!commitments::present(&db).unwrap());
    drop(db);
    let _ = fs::remove_dir_all(&root);
}
