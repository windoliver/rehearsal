//! What a decision is missing (issue #299), over real HTTP on a server started in this
//! process. The clock moves only when told, so a situation's seed, its runs and its list
//! are the same each time. The worlds are the field example and the people pack, both
//! invented. No run calls a model.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ingest::Unwired;
use kernel::nouns::{SourceId, Span, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, ManualClock};
use serde_json::{Value, json};
use server::context_items::ContextItems;
use server::{ServerFile, wire};
use store::Db;
use support::*;

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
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

/// A new folder that holds one pack, read from `pack`.
fn holding(name: &str, pack: &str) -> PathBuf {
    let root = folder(name);
    let id = Path::new(pack).file_name().unwrap();
    copy_dir(&repo(pack), &root.join("packs").join(id));
    root
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    let db = Db::open(root).unwrap();
    for kind in wire::packs(root).unwrap()[0].schema.kinds.values() {
        db.put_kind(kind, t("2026-03-01T00:00:00Z")).unwrap();
    }
    drop(db);
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::situations::routes::<Unwired>(),
        server::intake_routes::routes(ContextItems::Absent),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]))
}

fn ask(file: &ServerFile, method: &str, path: &str, body: Value) -> Value {
    let (code, reply) = send_json(file, method, path, &body);
    assert_eq!(code, 200, "{method} {path} {body} → {reply}");
    reply
}

/// A new question about `about`. Its comparison is planned at once and runs after.
fn raise(file: &ServerFile, about: &str, text: &str) -> String {
    let body = json!({"text": text, "about": about, "wait_ms": 0});
    let reply = ask(file, "POST", "/recommend", body);
    reply["described"].as_str().unwrap().to_owned()
}

/// Compare's view of situation `id` once `ready` holds. Up to 2,400 runs, on a shared
/// machine: allow ten minutes.
fn compare(file: &ServerFile, id: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let until = Instant::now() + Duration::from_secs(600);
    loop {
        let view = ask(file, "GET", &format!("/view/compare/{id}"), Value::Null);
        if ready(&view) {
            return view;
        }
        assert!(Instant::now() < until, "it was never ready: {view}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The comparison is done and its list is built.
fn listed(view: &Value) -> bool {
    view["progress"]["state"] == "done" && view["missing"]["entries"].is_array()
}

/// The field example's invented world, confirmed as `./start field` does.
fn field(name: &str, clock: &Arc<ManualClock>) -> (server::Running, PathBuf) {
    let root = holding(name, "integrations/examples/fieldsite");
    let running = serve(&root, clock);
    let world = fs::read_to_string(repo("integrations/examples/fieldsite-world.json")).unwrap();
    let world: Value = serde_json::from_str(&world).unwrap();
    ask(
        running.info(),
        "POST",
        "/intake",
        json!({"action": "import", "world": world, "apply": true}),
    );
    (running, root)
}

/// At the low end of the estimate's range another choice leads (issue #202).
const UPLOAD: &str = "When should the survey upload start?";

fn entries(view: &Value) -> &Vec<Value> {
    view["missing"]["entries"].as_array().unwrap()
}

fn mark(file: &ServerFile, id: &str, entry: &str, state: &str) -> (u16, Value) {
    let path = format!("/decision/{id}/missing/{entry}");
    send_json(file, "POST", &path, &json!({ "state": state }))
}

/// A source in scope, read up to `watermark`.
fn read_up_to(root: &Path, source: &str, watermark: Time, now: Time) {
    let db = Db::open(root).unwrap();
    let book = privacy::Book::open(&db).unwrap();
    book.add(&SourceId::new(source), privacy::Marks::default(), now)
        .unwrap();
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO cursors (source, position, watermark, recorded_at) VALUES (?1, ?2, ?3, ?4)",
            store::rusqlite::params![source, watermark.0.to_string(), watermark.0, now.0],
        )
    })
    .unwrap();
}

/// Point 1, 3 and 8: the estimate whose low end flips the lead comes first, with the
/// entity it is about, what would settle it, the dates that count and the choice that
/// would lead. The line above the list keeps only what no evidence settles.
#[test]
fn the_weakest_input_that_flips_the_lead_is_listed_first_with_its_entity() {
    let clock = clock();
    let (running, _root) = field("missing-flip", &clock);
    let file = running.info();
    let asked_at = clock.now();
    let id = raise(file, "cedar-ridge", UPLOAD);
    let view = compare(file, &id, listed);
    let list = entries(&view);
    let first = &list[0];
    assert_eq!(first["kind"], "input", "{first}");
    assert_eq!(first["entity"], "cedar-ridge");
    assert_eq!(first["entityName"], "Cedar Ridge");
    assert_eq!(first["name"], "Hours per upload");
    assert_eq!(first["effect"], "changes");
    assert_eq!(first["settle"], "measurement");
    assert_eq!(first["state"], "open");
    // The window a record counts in: the 90 days up to the comparison (§08 "Window").
    assert_eq!(first["to"], json!(asked_at));
    assert_eq!(first["from"], json!(Time(asked_at.0 - 90 * 86_400)));
    let leader = view["shown"]["leader"].as_str().unwrap();
    let flips: Vec<&Value> = first["ends"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["flips"] == true)
        .collect();
    assert!(!flips.is_empty(), "{first}");
    for end in flips {
        let other = end["leader"].as_str().unwrap();
        assert_ne!(other, leader, "{end}");
        assert!(
            view["choices"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["choice"] == other),
            "{other} is not one of the choices"
        );
    }
    // Nothing that cannot change the lead is ranked above one that can.
    let rank = |e: &Value| {
        ["changes", "untested", "holds"]
            .iter()
            .position(|x| e["effect"] == *x)
    };
    let ranks: Vec<_> = list.iter().map(rank).collect();
    assert!(ranks.iter().all(Option::is_some), "{list:?}");
    assert!(ranks.is_sorted(), "{list:?}");
    // The input lines left the sentence for the list.
    let line = view["missing"]["line"].as_str().unwrap_or("");
    assert!(!line.contains("Hours per upload"), "{line}");
}

/// Point 3 and 8: when no end of the range and no doubled weight changes the lead, the
/// input is listed as one that cannot change it, and nothing is offered to fetch. A
/// source not read up, which nothing tried, is ranked above it.
#[test]
fn a_decision_where_nothing_tried_changes_the_lead_lists_nothing_to_fetch() {
    let clock = clock();
    let root = holding("missing-none", "packs/people");
    let running = serve(&root, &clock);
    let pack = load_pack(&repo("packs/people"), &[]).unwrap();
    let db = Db::open(&root).unwrap();
    for entity in load_fixtures(&pack).unwrap().world.entities.values() {
        db.put_entity(entity, t("2026-03-01T00:00:00Z")).unwrap();
    }
    let file = running.info();
    let id = raise(file, "maya", "Should I ask about the review today?");
    let view = compare(file, &id, listed);
    let tried = &view["shown"]["sensitivity"];
    assert_eq!(tried["low"]["flips"], false, "{tried}");
    assert_eq!(tried["high"]["flips"], false, "{tried}");
    assert_eq!(tried["survives_weights"], true, "{tried}");
    let list = entries(&view);
    let input = list
        .iter()
        .find(|e| e["kind"] == "input")
        .expect("the weakest input");
    assert_eq!(input["entity"], "maya");
    assert_eq!(input["name"], "Time to reply");
    assert_eq!(input["settle"], "conversation");
    for e in list {
        assert_eq!(e["effect"], "holds", "{e}");
    }
    let line = view["missing"]["line"].as_str().unwrap_or("");
    assert!(!line.contains("Time to reply"), "{line}");

    let read = Time(clock.now().0 - 30 * 86_400);
    clock.advance(Span(3_600));
    read_up_to(&root, "team-chat", read, clock.now());
    let job = view["job"].as_str().unwrap().to_owned();
    let goal = &view["goals"][0];
    let weights = json!({"weights": {format!("{}/{}", goal["question"].as_str().unwrap(), goal["outcome"].as_str().unwrap()): 1.0}});
    ask(file, "POST", &format!("/situations/{id}/weights"), weights);
    let again = compare(file, &id, |v| v["job"] != job.as_str() && listed(v));
    let kinds: Vec<(&str, &str)> = entries(&again)
        .iter()
        .map(|e| (e["kind"].as_str().unwrap(), e["effect"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds[..2],
        [("source", "untested"), ("input", "holds")],
        "{kinds:?}"
    );
}

/// Point 4 and 5: a declined entry keeps its id and stays declined when the comparison is
/// run again, until you reopen it. An id the list does not hold is refused.
#[test]
fn a_declined_entry_is_still_declined_after_a_rerun() {
    let clock = clock();
    let (running, _root) = field("missing-declined", &clock);
    let file = running.info();
    let id = raise(file, "cedar-ridge", UPLOAD);
    let view = compare(file, &id, listed);
    let entry = entries(&view)[0]["id"].as_str().unwrap().to_owned();

    let (code, reply) = mark(file, &id, "miss-unknown", "declined");
    assert_eq!(code, 400, "{reply}");
    let (code, reply) = mark(file, &id, &entry, "answered");
    assert_eq!(code, 400, "{reply}");
    let (code, reply) = mark(file, &id, &entry, "declined");
    assert_eq!(code, 200, "{reply}");
    assert_eq!(reply, json!({"id": entry, "state": "declined"}));

    let job = view["job"].as_str().unwrap().to_owned();
    let goal = &view["goals"][0];
    let weights = json!({"weights": {format!("{}/{}", goal["question"].as_str().unwrap(), goal["outcome"].as_str().unwrap()): 1.0}});
    clock.advance(Span(3_600));
    ask(file, "POST", &format!("/situations/{id}/weights"), weights);
    let again = compare(file, &id, |v| v["job"] != job.as_str() && listed(v));
    let same = entries(&again).iter().find(|e| e["id"] == entry.as_str());
    let same = same.unwrap_or_else(|| panic!("{entry} is gone: {}", again["missing"]));
    assert_eq!(same["state"], "declined", "{same}");
    assert_eq!(same["effect"], "changes", "{same}");

    let (code, reply) = mark(file, &id, &entry, "open");
    assert_eq!(code, 200, "{reply}");
    let reopened = compare(file, &id, listed);
    let same = entries(&reopened)
        .iter()
        .find(|e| e["id"] == entry.as_str())
        .unwrap();
    assert_eq!(same["state"], "open", "{same}");
}

/// Point 2, 3 and 4: a source in scope not read up to the comparison is listed after the
/// input that flips the lead, as untested, with the dates still to read. Once it is read
/// up and the comparison runs again, its entry is answered.
#[test]
fn a_source_not_read_up_to_the_comparison_is_listed_and_then_answered() {
    let clock = clock();
    let (running, root) = field("missing-source", &clock);
    let file = running.info();
    let asked_at = clock.now();
    let read = Time(asked_at.0 - 20 * 86_400);
    read_up_to(&root, "field-log", read, asked_at);
    let id = raise(file, "cedar-ridge", UPLOAD);
    let view = compare(file, &id, listed);
    let list = entries(&view);
    assert_eq!(list[0]["effect"], "changes", "{list:?}");
    let source = list
        .iter()
        .position(|e| e["kind"] == "source")
        .expect("the source");
    let entry = &list[source];
    assert_eq!(entry["source"], "field-log");
    assert_eq!(entry["effect"], "untested");
    assert_eq!(entry["settle"], "evidence");
    assert_eq!(entry["from"], json!(read));
    assert_eq!(entry["to"], json!(asked_at));
    assert_eq!(entry["entity"], "cedar-ridge");
    let entry = entry["id"].as_str().unwrap().to_owned();

    clock.advance(Span(3_600));
    read_up_to(&root, "field-log", clock.now(), clock.now());
    let job = view["job"].as_str().unwrap().to_owned();
    let goal = &view["goals"][0];
    let weights = json!({"weights": {format!("{}/{}", goal["question"].as_str().unwrap(), goal["outcome"].as_str().unwrap()): 1.0}});
    ask(file, "POST", &format!("/situations/{id}/weights"), weights);
    let again = compare(file, &id, |v| v["job"] != job.as_str() && listed(v));
    let same = entries(&again).iter().find(|e| e["id"] == entry.as_str());
    let same = same.unwrap_or_else(|| panic!("{entry} is gone: {}", again["missing"]));
    assert_eq!(same["state"], "answered", "{same}");
}
