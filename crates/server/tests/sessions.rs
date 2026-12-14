//! Coding-agent sessions as a source (issue 135, sentences 1 and 2), over real HTTP on a
//! server started in this process. You choose the project folder a source reads. It is a
//! work source, so it starts off and stores nothing until you turn it on. A single
//! transcript can also be added as a file. Either way, ingest masks the credentials in
//! what is kept (sentence 5, #129). Every transcript is invented.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use server::ServerFile;
use support::*;

const KITE: &str = "/home/sam/projects/kite";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures/sessions")
        .join(name)
}

fn send(file: &ServerFile, method: &str, path: &str, body: &Value) -> (u16, Value) {
    send_json(file, method, path, body)
}

/// A home folder holding the two invented sessions in project `kite`, and a copy of the
/// Claude Code one in project `lantern`.
fn home(root: &Path) -> PathBuf {
    let home = root.join("home");
    let claude = fs::read_to_string(fixture("claude-code.jsonl")).unwrap();
    let kite = home.join(".claude/projects/-home-sam-projects-kite");
    let lantern = home.join(".claude/projects/-home-sam-projects-lantern");
    let days = home.join(".codex/sessions/2026/12/09");
    for dir in [&kite, &lantern, &days] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(kite.join("c1a0.jsonl"), &claude).unwrap();
    fs::write(
        lantern.join("c1a1.jsonl"),
        claude
            .replace(KITE, "/home/sam/projects/lantern")
            .replace("00000000c1a0", "00000000c1a1"),
    )
    .unwrap();
    fs::copy(
        fixture("codex.jsonl"),
        days.join("rollout-2026-12-09T14-00-00-c0de.jsonl"),
    )
    .unwrap();
    home
}

#[test]
fn a_sessions_source_starts_off_and_then_reads_only_the_project_folder_you_chose() {
    let root = folder("sessions-source");
    let home = home(&root);
    let running = start_with(
        &root,
        vec![
            server::live::routes(),
            server::ingest_routes::routes::<server::live::Live>(),
        ],
        vec![],
    );
    let file = running.info().clone();

    let (code, saved) = send(
        &file,
        "POST",
        "/live/connect",
        &json!({
            "source": "kite-sessions",
            "config": {"kind": "agent_sessions", "account": "sam@example.com",
                       "container": KITE, "address": home.display().to_string()},
            "work": false, "sensitive": false, "on": "all", "value": "", "endpoint": "local",
        }),
    );
    assert_eq!(code, 200, "{saved}");
    assert_eq!(
        saved["enabled"], false,
        "it starts off, like any work source"
    );
    let (_, scope) = get(&file, "/scope");
    let scope: Value = serde_json::from_str(&scope).unwrap();
    let source = &scope["sources"][0];
    assert_eq!(source["source"], "kite-sessions");
    assert_eq!(source["marks"]["work"], true, "{source}");
    assert_eq!(source["enabled"], false);

    // Off: a sync reads nothing from it.
    let (code, report) = send(&file, "POST", "/sync", &json!({}));
    assert_eq!(code, 200, "{report}");
    assert_eq!(report["off"], json!(["kite-sessions"]), "{report}");
    assert_eq!(report["sources"], json!([]));

    // On: what you typed and each closing message of the kite sessions, nothing else.
    let (code, _) = send(
        &file,
        "POST",
        "/scope",
        &json!({"action": "enable", "source": "kite-sessions"}),
    );
    assert_eq!(code, 200);
    let (code, report) = send(&file, "POST", "/sync", &json!({}));
    assert_eq!(code, 200, "{report}");
    assert_eq!(
        report["sources"][0]["counts"]["added"], 10,
        "six from Claude Code, four from Codex: {report}"
    );
    let (code, report) = send(&file, "POST", "/sync", &json!({}));
    assert_eq!(code, 200, "{report}");
    let added = report["sources"]
        .as_array()
        .and_then(|s| s.first())
        .map_or(0, |s| s["counts"]["added"].as_u64().unwrap());
    assert_eq!(added, 0, "nothing new: {report}");

    let db = store::Db::open(&root).unwrap();
    let projects: Vec<String> = db
        .read_sql(|c| {
            let mut q = c.prepare(
                "SELECT DISTINCT json_extract(fields, '$.project') FROM observed ORDER BY 1",
            )?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect()
        })
        .unwrap();
    assert_eq!(projects, vec![KITE.to_owned(), format!("{KITE}/shop")]);
    let kept = texts(&root);
    assert!(
        !kept.contains("sk-ant-api03"),
        "the key you typed is masked"
    );
    assert!(kept.contains(ingest::credentials::MARKER));
}

/// Every text field of every stored record, one line each.
fn texts(root: &Path) -> String {
    let db = store::Db::open(root).unwrap();
    let rows: Vec<String> = db
        .read_sql(|c| {
            let mut q = c.prepare(
                "SELECT j.value FROM observed o, json_each(o.fields) j WHERE j.type = 'text'",
            )?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect()
        })
        .unwrap();
    rows.join("\n")
}

#[test]
fn a_connected_sessions_source_names_a_full_project_path() {
    let root = folder("sessions-path");
    let running = start_with(&root, vec![server::live::routes()], vec![]);
    let file = running.info().clone();
    let (code, why) = send(
        &file,
        "POST",
        "/live/connect",
        &json!({
            "source": "kite-sessions",
            "config": {"kind": "agent_sessions", "account": "sam@example.com",
                       "container": "kite"},
            "work": false, "sensitive": false, "on": "all", "value": "", "endpoint": "local",
        }),
    );
    assert_eq!(code, 400, "{why}");
}

#[test]
fn one_transcript_can_be_added_as_a_file() {
    let root = folder("sessions-add");
    let running = start_with(
        &root,
        vec![server::ingest_routes::routes::<ingest::Unwired>()],
        vec![],
    );
    let file = running.info().clone();
    let (code, added) = send(
        &file,
        "POST",
        "/add",
        &json!({"path": fixture("codex.jsonl"), "format": "agent-session",
                "source": "sessions", "me": ["sam@example.com"]}),
    );
    assert_eq!(code, 200, "{added}");
    assert_eq!(added["counts"]["added"], 4, "{added}");
    assert!(
        !holds(&root.join("blobs"), "never imported"),
        "the transcript is not kept whole: it holds tool calls and their output"
    );
    let kept = texts(&root);
    assert!(
        !kept.contains("eyJinvented"),
        "the token you typed is masked"
    );
    assert!(kept.contains(ingest::credentials::MARKER));
}

/// Whether any file under `dir` contains `text`.
fn holds(dir: &Path, text: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            holds(&path, text)
        } else {
            fs::read(&path).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(text))
        }
    })
}
