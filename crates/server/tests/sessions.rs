//! Coding-agent sessions as a source (issue 135, sentences 1 and 2), over real HTTP on a
//! server started in this process. You choose the project folder a source reads. It is a
//! work source, so it starts off and stores nothing until you turn it on. A single
//! transcript can also be added as a file. Either way, ingest masks the credentials in
//! what is kept (sentence 5, #129). Every transcript is invented. Issue #236: a question
//! you turn away after it was read is no longer one the session waits on. Issue #274: a
//! session whose last turn is the agent's question is listed under "You owe" until you
//! answer it there, and of the agent's words only that question is kept.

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

    // On: what you typed in the kite sessions, and the one question a session waits on.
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
        report["sources"][0]["counts"]["added"], 6,
        "four from Claude Code, two from Codex: {report}"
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
    assert_eq!(added["counts"]["added"], 2, "what you typed: {added}");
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

/// The sessions `GET /items` lists as waiting for your answer: name, question and when it
/// was asked.
fn waiting(file: &ServerFile) -> Vec<(String, String, String)> {
    let (code, lists) = send(file, "GET", "/items", &Value::Null);
    assert_eq!(code, 200, "{lists}");
    lists["waiting_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            let word = |name: &str| w[name].as_str().unwrap_or_default().to_owned();
            (word("name"), word("question"), word("asked_at"))
        })
        .collect()
}

/// Issue #274, sentences 2 and 4: of two sessions, the one whose last turn is the agent's
/// question is listed, with the session's title, the question and when it asked; the one
/// that ends on your answer is not. A key inside the question is masked. Your answer in the
/// session ends it.
#[test]
fn a_session_ending_on_its_question_is_listed_under_you_owe_until_you_answer() {
    let root = folder("sessions-you-owe");
    // The source goes to your work endpoint, a hosted one, so `/items` lists its sessions,
    // not only a count (issue 263).
    server::settings::set(&root, "endpoints.work", "hosted").unwrap();
    let home = home(&root);
    let log = home.join(".claude/projects/-home-sam-projects-kite/c1a0.jsonl");
    let key = "sk-ant-api03-INVENTEDinventedINVENTED0000000001";
    let asking = fs::read_to_string(&log).unwrap().replace(
        "Should I deploy it to staging now, or wait for Maya's review?",
        &format!("Should I put {key} in the staging config?"),
    );
    fs::write(&log, &asking).unwrap();
    let running = start_with(
        &root,
        vec![
            server::live::routes(),
            server::ingest_routes::routes::<server::live::Live>(),
            server::commitments_routes::routes(),
        ],
        vec![],
    );
    let file = running.info().clone();
    let post = |path: &str, body: Value| {
        let (code, reply) = send(&file, "POST", path, &body);
        assert_eq!(code, 200, "{path}: {reply}");
    };
    post(
        "/live/connect",
        json!({
            "source": "kite-sessions",
            "config": {"kind": "agent_sessions", "account": "sam@example.com",
                       "container": KITE, "address": home.display().to_string()},
            "work": false, "sensitive": false, "on": "all", "value": "", "endpoint": "work",
        }),
    );
    assert!(waiting(&file).is_empty(), "nothing is read while it is off");
    post(
        "/scope",
        json!({"action": "enable", "source": "kite-sessions"}),
    );
    post("/sync", json!({}));

    let listed = waiting(&file);
    assert_eq!(listed.len(), 1, "{listed:?}");
    let (name, question, asked_at) = &listed[0];
    assert_eq!(name, "Claude Code session “Kite launch page” in kite");
    assert_eq!(
        question,
        &format!(
            "Should I put {} in the staging config?",
            ingest::credentials::MARKER
        ),
        "the key in the question is masked"
    );
    assert_eq!(asked_at, "2026-12-08T10:20:00Z");
    let kept = texts(&root);
    assert!(!kept.contains(key), "nowhere is the key kept");
    assert!(
        !kept.contains("Signups now go to the mail list"),
        "nor the rest of the agent's closing message"
    );

    // You answer in the session.
    let answer = json!({
        "type": "user", "uuid": "u11", "timestamp": "2026-12-08T11:00:00.000Z",
        "sessionId": "5f0c1d2e-0000-4000-8000-00000000c1a0", "cwd": KITE,
        "isSidechain": false, "origin": {"kind": "human"},
        "message": {"role": "user", "content": "Leave it out of the config."}
    });
    fs::write(&log, format!("{asking}{answer}\n")).unwrap();
    post("/sync", json!({}));
    assert!(waiting(&file).is_empty(), "{:?}", waiting(&file));
}

/// Issue #236, sentences 1 and 2: the source reads a question while it is pending, and the
/// session is listed as waiting for your answer (#274). Turned away, it is no longer.
#[test]
fn a_question_turned_away_after_it_was_read_is_no_longer_waited_on() {
    let root = folder("sessions-turned-away");
    // The source goes to your work endpoint, a hosted one, so `/items` lists its sessions,
    // not only a count (issue 263).
    server::settings::set(&root, "endpoints.work", "hosted").unwrap();
    let home = root.join("home");
    let kite = home.join(".claude/projects/-home-sam-projects-kite");
    fs::create_dir_all(&kite).unwrap();
    let asking = fs::read_to_string(fixture("claude-code-question.jsonl")).unwrap();
    // Two sessions that end on a question. One asked it the day before, in a folder inside
    // the project, so that the two share no record and no id.
    let write = |session: &str, more: &str| {
        let asking = match session {
            "c1a6" => asking
                .replace("2026-12-10T", "2026-12-09T")
                .replace(KITE, &format!("{KITE}/shop")),
            _ => asking.clone(),
        };
        let log = format!("{asking}{more}").replace("00000000c1a5", &format!("00000000{session}"));
        fs::write(kite.join(format!("{session}.jsonl")), log).unwrap();
    };
    let turned_away = |at: &str| {
        let line = json!({
            "type": "user", "uuid": "u9", "timestamp": at,
            "sessionId": "5f0c1d2e-0000-4000-8000-00000000c1a5",
            "cwd": KITE, "isSidechain": false,
            "message": {"role": "user", "content": [
                {"tool_use_id": "toolu_q2", "type": "tool_result", "is_error": true,
                 "content": "The user doesn't want to proceed with this tool use."}
            ]},
            "toolUseResult": "User rejected tool use"
        });
        format!("{line}\n")
    };
    write("c1a5", "");
    write("c1a6", "");

    let running = start_with(
        &root,
        vec![
            server::live::routes(),
            server::ingest_routes::routes::<server::live::Live>(),
            server::commitments_routes::routes(),
        ],
        vec![],
    );
    let file = running.info().clone();
    let post = |path: &str, body: Value| {
        let (code, reply) = send(&file, "POST", path, &body);
        assert_eq!(code, 200, "{path}: {reply}");
        reply
    };
    post(
        "/live/connect",
        json!({
            "source": "kite-sessions",
            "config": {"kind": "agent_sessions", "account": "sam@example.com",
                       "container": KITE, "address": home.display().to_string()},
            "work": false, "sensitive": false, "on": "all", "value": "", "endpoint": "work",
        }),
    );
    post(
        "/scope",
        json!({"action": "enable", "source": "kite-sessions"}),
    );
    post("/sync", json!({}));
    let asked = "Where should sign-ups go? Pick a colour for the button".to_owned();
    let questions = || -> Vec<String> { waiting(&file).into_iter().map(|(_, q, _)| q).collect() };
    assert_eq!(questions(), vec![asked.clone(), asked.clone()]);

    // One is turned away: only the other waits.
    write("c1a6", &turned_away("2026-12-10T10:10:00.000Z"));
    post("/sync", json!({}));
    let listed = waiting(&file);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(
        listed[0].2, "2026-12-10T10:05:00Z",
        "the one asked on the day"
    );

    // The other is turned away too.
    write("c1a5", &turned_away("2026-12-10T11:20:00.000Z"));
    post("/sync", json!({}));
    assert!(questions().is_empty(), "{:?}", questions());
}
