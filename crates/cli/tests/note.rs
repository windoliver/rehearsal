//! Issue 137, end to end with the real `rehearsal` binary: `rehearsal note` prints a draft
//! status note of the week, grouped by project, each line citing its record, with the
//! rule that orders its lines beside it; `--lines` sets how many it has, and `--json`
//! gives what a screen reads.
//!
//! The world is the work pack and the people pack it uses, in the data folder's `packs/`,
//! with the work pack's invented projects in the store. The week is the seven days up to
//! the machine's clock: Lumen landed two days ago, Garnet ten days ago, and you took a
//! choice on Atlas yesterday. No run calls a model, and nothing is sent. The test stops
//! the server it started, through `rehearsal down`, even when it fails.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use advisor::situations::Advisor;
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{EntityId, Event, EventId, EventType, Span, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use serde_json::Value;
use store::Db;

const DAY: i64 = 86_400;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-note")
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

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn ok(out: Output) -> (String, String) {
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    (stdout(&out), stderr(&out))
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

fn now() -> Time {
    Time(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
    )
}

fn event(id: &str, kind: &str, at: Time, entity: &str) -> Event {
    Event {
        id: EventId::new(id),
        kind: EventType::new(kind),
        at,
        recorded_at: at,
        entities: vec![EntityId::new(entity)],
        fields: Default::default(),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

/// The work and people packs, the work pack's projects and people, and the week. Returns
/// the situation of the choice you took.
fn work_folder(root: &Path) -> String {
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    copy_dir(&packs.join("people"), &root.join("packs/people"));
    copy_dir(&packs.join("work"), &root.join("packs/work"));
    let db = Db::create(root).unwrap();
    let at = Time::parse("2026-01-01T00:00:00Z").unwrap();
    for pack in server::wire::packs(root).unwrap() {
        for kind in pack.schema.kinds.values() {
            db.put_kind(kind, at).unwrap();
        }
    }
    let people = load_pack(&packs.join("people"), &[]).unwrap();
    let work = load_pack(&packs.join("work"), &[&people]).unwrap();
    for entity in load_fixtures(&work).unwrap().world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    let now = now();
    for e in [
        event(
            "ev-garnet-landed",
            "work/landed",
            now.plus(Span(-10 * DAY)),
            "garnet",
        ),
        event(
            "ev-lumen-landed",
            "work/landed",
            now.plus(Span(-2 * DAY)),
            "lumen",
        ),
    ] {
        db.append(
            LogId::Observed,
            e.recorded_at,
            &[Row::Event(e.clone())],
            None,
        )
        .unwrap();
    }
    let world = server::wire::world(&db).unwrap();
    let a = Advisor::new(&db, &world, Vec::new()).unwrap();
    let s = a
        .describe(
            "Atlas's date moved again",
            Some(&EntityId::new("atlas")),
            now.plus(Span(-DAY - 3_600)),
        )
        .unwrap();
    a.take(&s.id, "other", now.plus(Span(-DAY))).unwrap();
    s.id
}

#[test]
fn note_prints_the_weeks_draft_by_project_with_its_order_and_sends_nothing() {
    let folder = Folder(scratch("note"));
    let root = folder.0.clone();
    let situation = work_folder(&root);
    // Every source goes to a hosted model, so the terminal shows every line (issue 263).
    fs::write(
        root.join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\nwork = \"hosted\"\n",
    )
    .unwrap();

    let (out, err) = ok(rehearsal(&root, &["note"]));
    // Grouped by project, the latest record first: your choice on Atlas yesterday.
    let atlas = out.find("\nAtlas migration\n").expect(&out);
    let lumen = out.find("\nLumen dashboard\n").expect(&out);
    assert!(atlas < lumen, "{out}");
    assert!(out.starts_with("Status, "), "{out}");
    assert!(
        out.contains(
            "- Decided: something not listed, on \u{201c}Atlas's date moved again\u{201d}"
        ),
        "{out}"
    );
    assert!(out.contains("- Landed: Lumen dashboard, "), "{out}");
    // Each line cites its record by number, as the screen does (issue 265). The list beside
    // the note names each source by the day its line gives, and a decision by its words,
    // with no record or situation id.
    let line = |start: &str| out.lines().find(|l| l.starts_with(start)).expect(&out);
    let day = |line: &str, n: usize| {
        line.strip_suffix(&format!(" [Source {n}]"))
            .and_then(|l| l.rsplit_once(", "))
            .map(|(_, day)| day.to_owned())
            .expect(line)
    };
    let decided = day(line("- Decided: "), 1);
    let landed = day(line("- Landed: Lumen dashboard, "), 2);
    assert!(
        err.contains(&format!(
            "Source 1 · You · Decision · \u{201c}Atlas's date moved again\u{201d} · {decided}\n"
        )),
        "{err}"
    );
    assert!(err.contains(&format!("Source 2 · {landed}\n")), "{err}");
    for text in [&out, &err] {
        assert!(!text.contains("ev-lumen-landed"), "{text}");
        assert!(!text.contains(&situation), "{text}");
    }
    assert!(!out.contains("Garnet"), "not this week: {out}");
    // The rule that orders the lines is stated beside the note, not in what you copy.
    assert!(
        err.contains("the project with the latest record first"),
        "{err}"
    );
    assert!(err.contains("Nothing is sent"), "{err}");
    assert!(!out.contains("latest record first"), "{out}");

    let (out, err) = ok(rehearsal(&root, &["note", "--lines", "1"]));
    assert!(out.contains("\nAtlas migration\n"), "{out}");
    assert!(!out.contains("Lumen"), "{out}");
    assert!(err.contains("1 more line is left out"), "{err}");
    assert!(err.contains("At most 1 lines"), "{err}");

    let (json, _) = ok(rehearsal(&root, &["note", "--json"]));
    let note: Value = serde_json::from_str(&json).unwrap();
    let groups = note["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2, "{note:#}");
    assert_eq!(groups[1]["project"], "lumen");
    assert_eq!(groups[1]["lines"][0]["part"], "landed");
    assert_eq!(groups[1]["lines"][0]["cites"][0], "ev-lumen-landed");
    assert_eq!(note["left_out"], 0);
    assert_eq!(note["sources"][0]["words"], "Atlas's date moved again");
    assert_eq!(note["keys"][1], "ev-lumen-landed");

    let bad = rehearsal(&root, &["note", "--lines", "0"]);
    assert!(!bad.status.success());
    assert!(
        stderr(&bad).contains("lines takes a whole number"),
        "{}",
        stderr(&bad)
    );
    let usage = rehearsal(&root, &["note", "--lines"]);
    assert_eq!(usage.status.code(), Some(2), "{}", stderr(&usage));
}
