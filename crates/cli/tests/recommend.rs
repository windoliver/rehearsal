//! Package 4.2 end to end with the real `rehearsal` binary: `recommend` shows the
//! situation Tomas's unanswered ask raised, its choices each with why it is there, and no
//! pick while none is earned; `recommend "<your words>"` opens one from your words; `take`
//! and `dismiss` answer them. Whether `recommend` syncs first is checked on a fixed clock
//! in the server's `tests/situations.rs`: here the binary's own scheduler runs a sync and
//! the triggers at start, so either may come first.
//!
//! The world is the people pack in the data folder's `packs/`, its invented people in
//! the store, its invented fortnight in the observed log and a source read past it. Its
//! reply is assumed, so no run calls a model. The test stops the server it started,
//! through `rehearsal down`, even when it fails.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kernel::api::{Cursor, LogId, Row, Store};
use kernel::nouns::{EntityId, SourceId, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use serde_json::Value;
use store::Db;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-recommend")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn rehearsal(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs")
}

fn both(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", both(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stops the server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"]);
    }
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

/// The people pack, its people and its fortnight, in a new data folder, with the source
/// "mail" read past the fortnight.
fn people_folder(root: &Path) {
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    copy_dir(&pack, &root.join("packs/people"));
    let db = Db::create(root).unwrap();
    let packs = server::wire::packs(root).unwrap();
    let at = Time::parse("2026-03-01T00:00:00Z").unwrap();
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack, &[]).unwrap()).unwrap();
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
    let read = Time::parse("2026-03-20T09:00:00Z").unwrap();
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: "after the fortnight".into(),
        watermark: read,
    };
    db.append(LogId::Observed, read, &[], Some(&cursor))
        .unwrap();
}

/// More invented people of the people pack, with no record of their own.
fn invented_people(root: &Path, names: &[&str]) {
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    let fixtures = load_fixtures(&load_pack(&pack, &[]).unwrap()).unwrap();
    let tomas = &fixtures.world.entities[&EntityId::new("tomas")];
    let db = Db::open(root).unwrap();
    let at = Time::parse("2026-03-01T00:00:00Z").unwrap();
    for name in names {
        let mut person = tomas.clone();
        person.id = EntityId::new(*name);
        person.keys = [("handle".to_owned(), (*name).to_owned())].into();
        db.put_entity(&person, at).unwrap();
    }
}

/// The situation `id`, once its choices have been played and it is shown.
fn shown_by_id(root: &Path, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let reply: Value = serde_json::from_str(&ok(rehearsal(
            root,
            &["recommend", "--wait", "5", "--json"],
        )))
        .unwrap();
        let card = reply["situations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["situation"]["id"] == id)
            .cloned();
        if let Some(card) = card.filter(|c| c["situation"]["state"] == "shown") {
            return card;
        }
        assert!(Instant::now() < deadline, "never shown: {reply}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Tomas's situation, once its choices have been played and it is shown.
fn shown(root: &Path) -> Value {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let reply: Value = serde_json::from_str(&ok(rehearsal(
            root,
            &["recommend", "--wait", "5", "--json"],
        )))
        .unwrap();
        let tomas = reply["situations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["situation"]["subject"] == "tomas")
            .cloned();
        if let Some(card) = tomas.filter(|c| c["situation"]["state"] == "shown") {
            return card;
        }
        assert!(Instant::now() < deadline, "never shown: {reply}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn recommend_shows_the_situation_and_take_and_dismiss_answer_it() {
    let folder = Folder(scratch("recommend"));
    let root = folder.0.clone();
    people_folder(&root);

    let card = shown(&root);
    let id = card["situation"]["id"].as_str().unwrap().to_owned();
    let out = ok(rehearsal(&root, &["recommend", "--wait", "0"]));
    assert!(out.contains(&id), "{out}");
    assert!(
        out.contains("Held back: no scored record"),
        "no pick is shown: {out}"
    );
    assert!(!out.contains("Pick:"), "{out}");
    for choice in [
        "people/person_send_now",
        "people/person_ask_them",
        "people/person_do_nothing",
    ] {
        assert!(out.contains(choice), "{choice}: {out}");
    }
    assert!(out.contains("always listed"), "each choice says why: {out}");
    // #267: Maya's reply is one assumed chance, so each figure is worked out from it.
    assert!(
        out.contains("your starting estimate (80% for a share of runs:"),
        "worked out, not counted: {out}"
    );
    assert!(!out.contains("of runs (80%:"), "{out}");
    let (nothing, _) = choice_lines(&out, "people/person_do_nothing");
    assert!(nothing.contains("0%, as nothing is sent ("), "{nothing}");
    assert!(out.contains("What would flip the lead:"), "{out}");
    assert!(out.contains("untested"), "{out}");

    let out = ok(rehearsal(&root, &["take", &id, "people/person_send_now"]));
    assert!(out.contains("Taken: people/person_send_now"), "{out}");
    let again = rehearsal(&root, &["take", &id, "people/person_ask_them"]);
    assert!(!again.status.success(), "{}", both(&again));
    assert!(both(&again).contains("acted"), "{}", both(&again));

    let reply: Value = serde_json::from_str(&ok(rehearsal(
        &root,
        &[
            "recommend",
            "Maya asked me to move our Thursday call",
            "--wait",
            "0",
            "--json",
        ],
    )))
    .unwrap();
    let described = reply["described"].as_str().expect("opened from your words");
    let out = ok(rehearsal(&root, &["dismiss", described]));
    assert!(out.contains(&format!("Dismissed {described}")), "{out}");

    let usage = rehearsal(&root, &["take", &id]);
    assert_eq!(usage.status.code(), Some(2), "{}", both(&usage));
}

/// The printed line of a choice, and the line under it that says why it is there.
fn choice_lines<'o>(out: &'o str, choice: &str) -> (&'o str, &'o str) {
    let head = format!("  - {choice}: ");
    let mut lines = out.lines();
    let line = lines
        .by_ref()
        .find(|l| l.starts_with(&head))
        .unwrap_or_else(|| panic!("no line for {choice}: {out}"));
    (line, lines.next().unwrap_or_default().trim())
}

/// The share of runs a choice's line shows, in percent.
fn share(line: &str) -> u32 {
    let (before, _) = line
        .split_once("% of runs (80%:")
        .unwrap_or_else(|| panic!("no share of runs: {line}"));
    before.rsplit(' ').next().unwrap().parse().unwrap()
}

/// Issue #134 through the command line: one ask put to candidates. Each candidate's line
/// gives their share of runs and the record it is taken from; one with no record is held
/// back with the reason and no share; with nobody's record, nothing is played.
#[test]
fn recommend_puts_one_ask_to_candidates_each_on_their_own_record() {
    let folder = Folder(scratch("candidates"));
    let root = folder.0.clone();
    people_folder(&root);
    invented_people(&root, &["lena", "omar"]);

    let reply: Value = serde_json::from_str(&ok(rehearsal(
        &root,
        &[
            "recommend",
            "Who should review the storage budget draft?",
            "--candidate",
            "maya",
            "--candidate",
            "tomas",
            "--candidate",
            "lena",
            "--wait",
            "0",
            "--json",
        ],
    )))
    .unwrap();
    let id = reply["described"].as_str().expect("described").to_owned();
    shown_by_id(&root, &id);
    let out = ok(rehearsal(&root, &["recommend", "--wait", "0"]));

    let (maya, why) = choice_lines(&out, "people/person_ask_them@maya");
    assert!(
        why.contains("replied inside the window to 2 of 2 asks you sent them"),
        "{why}"
    );
    let (tomas, why) = choice_lines(&out, "people/person_ask_them@tomas");
    assert!(
        why.contains("replied inside the window to 0 of 1 asks you sent them"),
        "{why}"
    );
    assert!(
        share(maya) > share(tomas),
        "each plays at their own rate:\n{maya}\n{tomas}"
    );
    let (lena, why) = choice_lines(&out, "people/person_ask_them@lena");
    assert!(lena.ends_with("no share shown"), "{lena}");
    assert_eq!(
        why,
        "held back, not ranked: no record of their own: no ask you sent them has a reply \
         window that has passed and been read"
    );

    let out = ok(rehearsal(
        &root,
        &[
            "recommend",
            "Who can cover the on-call week?",
            "--candidate",
            "lena",
            "--candidate",
            "omar",
            "--wait",
            "0",
        ],
    ));
    let status = out
        .lines()
        .skip_while(|l| !l.contains("Who can cover the on-call week?"))
        .nth(1)
        .unwrap_or_else(|| panic!("no situation: {out}"));
    assert_eq!(
        status,
        "  No pick: no candidate has a record of their own, so none is played and nothing is \
         ranked"
    );
}
