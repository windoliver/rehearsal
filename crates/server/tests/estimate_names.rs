//! One estimate has one name (issue #202), over real HTTP on a server started in this
//! process. The clock moves only when told, so a situation's seed, its runs and its
//! ranking note are the same each time. The worlds are the field example and the people
//! pack, both invented. No run calls a model.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ingest::Unwired;
use intake::Intake;
use kernel::nouns::Span;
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

/// Compare's view of a new question about `about`, once its runs are done.
fn compared(file: &ServerFile, about: &str, text: &str) -> Value {
    compare(file, &raise(file, about, text), |view| {
        view["progress"]["state"] == "done" && view["sensitivity"].is_string()
    })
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

/// The row of `behaviour` on an entity's card.
fn modelled(file: &ServerFile, entity: &str, behaviour: &str) -> Value {
    let card = ask(file, "GET", &format!("/view/entity/{entity}"), Value::Null);
    let rows = card["modelled"].as_array().unwrap();
    let row = rows.iter().find(|m| m["method"]["id"] == behaviour);
    row.unwrap()["method"].clone()
}

/// The runs of this question are fixed by its seed. At the low end of the estimate's range
/// another choice leads, so the ranking note names the estimate. A tie that no end of the
/// range changes names none.
const UPLOAD: &str = "When should the survey upload start?";

#[test]
fn the_field_card_compare_and_the_ranking_note_use_the_name_given_at_intake() {
    let clock = clock();
    let (running, root) = field("field-names", &clock);
    let file = running.info();
    let view = compared(file, "cedar-ridge", UPLOAD);
    let card = ask(file, "GET", "/view/entity/cedar-ridge", Value::Null);
    let transfer = modelled(file, "cedar-ridge", "fieldsite/transfer-v1");
    for (place, text) in [
        ("the card", card["overview"]["estimate"].to_string()),
        ("the card's model", transfer["measure"].to_string()),
        ("the Compare basis", view["basis"].to_string()),
        ("the ranking note", view["sensitivity"].to_string()),
    ] {
        assert!(text.contains("Hours per upload"), "{place}: {text}");
        for other in ["Starting delay", "delay of", "transfer", "Upload time"] {
            assert!(!text.contains(other), "{place} says {other}: {text}");
        }
    }

    // You describe the estimate again. A saved comparison keeps the name it was run
    // under; the card and the next comparison use the new one.
    clock.advance(Span(3_600));
    let db = Db::open(&root).unwrap();
    let schema = wire::world(&db).unwrap().schema;
    let mut intake = Intake::open(&db, schema, clock.now()).unwrap();
    let mut profile = intake.profiles["cedar-ridge"].clone();
    profile.range.as_mut().unwrap().param = "Hours per batch".into();
    intake.save_profile(profile).unwrap();

    let saved = compare(file, view["id"].as_str().unwrap(), |_| true);
    assert_eq!(saved["basis"]["measure"], "Hours per upload");
    assert_eq!(saved["sensitivity"], view["sensitivity"]);
    let next = raise(file, "cedar-ridge", "Can the next survey upload in time?");
    let next = compare(file, &next, |view| view["basis"].is_object());
    assert_eq!(next["basis"]["measure"], "Hours per batch");
    let transfer = modelled(file, "cedar-ridge", "fieldsite/transfer-v1");
    assert_eq!(transfer["measure"], "Hours per batch");
}

/// Maya's comparison and the reply row of her card, with `edit` made to the pack's reply
/// behaviour.
fn maya(name: &str, edit: impl Fn(&str) -> String) -> (server::Running, Value, Value) {
    let root = holding(name, "packs/people");
    let reply = root.join("packs/people/behaviours/reply_assumed.yaml");
    let text = fs::read_to_string(&reply).unwrap();
    fs::write(&reply, edit(&text)).unwrap();
    let running = serve(&root, &clock());
    let pack = load_pack(&repo("packs/people"), &[]).unwrap();
    let db = Db::open(&root).unwrap();
    for entity in load_fixtures(&pack).unwrap().world.entities.values() {
        db.put_entity(entity, t("2026-03-01T00:00:00Z")).unwrap();
    }
    let view = compared(
        running.info(),
        "maya",
        "Should I ask about the review today?",
    );
    assert_eq!(view["basis"]["timing"]["delay"], 1.0, "{view}");
    let reply = modelled(running.info(), "maya", "people/reply_assumed-v1");
    (running, view, reply)
}

/// No one described how long Maya takes, so the people pack names the estimate.
#[test]
fn a_reply_estimate_is_named_for_what_it_measures() {
    let (_running, view, reply) = maya("reply-names", str::to_owned);
    assert_eq!(reply["measure"], "Time to reply");
    assert_eq!(view["basis"]["measure"], "Time to reply");
    // The note names the estimate only when one end of its range changes the lead.
    let note = view["sensitivity"].as_str().unwrap();
    for id in ["delay", "reply_assumed"] {
        assert!(!note.contains(id), "{note}");
    }
}

/// A folder keeps the pack it was set up with, which may be older than `measure`.
#[test]
fn a_reply_estimate_is_named_in_a_folder_with_an_older_pack() {
    let (_running, view, reply) = maya("older-pack", |text| {
        let older = text.replace(", measure: Time to reply", "");
        assert_ne!(older, text);
        older
    });
    assert_eq!(reply["measure"], "Time to reply");
    assert_eq!(view["basis"]["measure"], "Time to reply");
    let note = view["sensitivity"].as_str().unwrap();
    for id in ["delay", "reply_assumed"] {
        assert!(!note.contains(id), "{note}");
    }
}
