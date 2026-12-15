//! Driven by web/e2e/replies.live.spec.ts (#218). A data folder with the people pack and
//! its invented people. Sam's message to Maya at 10:00 opens "how many hours until they
//! reply?". The harness prints `ready <url> <token> <data folder>`; the line `reply` hands
//! in Maya's reply of 11:05, 65 minutes on, and it prints `ready` again.
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::ManualClock;
use serde_json::{Value, json};
use server::ServerFile;
use server::context_items::ContextItems;
use store::Db;
use support::{folder, options, send_json, start, t};

const YOU: &str = "sam@example.invalid";
const MAYA: &str = "maya@example.invalid";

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

/// One invented message in the conversation "boats".
fn message(id: &str, at: &str, from: &str, to: &str) -> Value {
    json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": "boats",
           "sender_id": from, "is_from_self": from == YOU, "subject": "Boat store keys",
           "recipients": {"to": [to], "cc": []}, "body_text": format!("an invented note, {id}")})
}

/// Hand in one page of mail, read to `mark`.
fn hand_in(file: &ServerFile, mark: &str, record: Value) {
    let page = json!({"source": "mail", "account_id": YOU, "records": [record],
                      "cursor": {"position": mark, "watermark": mark}});
    let (code, done) = send_json(file, "POST", "/ingest", &page);
    assert_eq!(code, 200, "{done}");
}

#[test]
#[ignore = "started and stopped by Playwright"]
fn reply_server() {
    let root = folder("reply-browser");
    copy_dir(&pack(), &root.join("packs/people"));
    {
        let db = Db::open(&root).unwrap();
        let packs = server::wire::packs(&root).expect("the people pack loads");
        let at = t("2026-03-01T00:00:00Z");
        for kind in packs[0].schema.kinds.values() {
            db.put_kind(kind, at).unwrap();
        }
        let fixtures = load_fixtures(&load_pack(&pack(), &[]).unwrap()).unwrap();
        for entity in fixtures.world.entities.values() {
            db.put_entity(entity, at).unwrap();
        }
    }
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<server::wire::Scored>(),
        server::pack_routes::routes(),
        server::screens::routes::<server::wire::Scored>(),
        server::intake_routes::routes(ContextItems::Absent),
        server::map_routes::routes(),
    ]));
    let file = running.info().clone();
    for change in [
        json!({"action": "add", "source": "mail"}),
        json!({"action": "allow", "source": "mail", "on": "all", "value": ""}),
    ] {
        let (code, body) = send_json(&file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{change} → {body}");
    }
    hand_in(
        &file,
        "2026-11-30T10:05:00Z",
        message("request", "2026-11-30T10:00:00Z", YOU, MAYA),
    );
    loop {
        println!("ready {} {} {}", file.url, file.token, root.display());
        let mut command = String::new();
        if std::io::stdin().read_line(&mut command).unwrap() == 0 {
            break;
        }
        if command.trim() == "reply" {
            clock.set(t("2026-11-30T11:10:00Z"));
            hand_in(
                &file,
                "2026-11-30T11:10:00Z",
                message("reply", "2026-11-30T11:05:00Z", MAYA, YOU),
            );
        }
    }
    running.stop();
}
