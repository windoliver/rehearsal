//! Coding-agent session logs (issue 135). The importer keeps what you typed and each
//! turn's closing message, never a tool call or its output (1). The sessions source reads
//! only the project folders you chose (2). A closing message that asks you to decide or
//! approve carries the question (3), and your answer to it is marked as a decision (4).
//! Ingest masks credentials (5): the server's session tests check it. Every transcript
//! here is invented (6). Issue #236: a question the agent asks through its question tool
//! is kept, with your answer, and nothing else of the call.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use kernel::api::{Cursor, Source};
use kernel::nouns::{Event, SourceId, Time, Value};
use sources::files::{FileSource, Format, Options};
use sources::live::{Config, Http, Kind, Reader};
use support::*;

const KITE: &str = "/home/sam/projects/kite";

fn sam_only() -> Options {
    Options {
        me: vec!["sam@example.com".into()],
        ..Options::default()
    }
}

fn import(path: &Path) -> Vec<Event> {
    FileSource::new(
        SourceId::new("sessions"),
        path,
        Format::AgentSession,
        fetched(),
    )
    .with_options(sam_only())
    .import()
    .unwrap_or_else(|r| panic!("{r}"))
    .events
}

fn read(name: &str) -> Vec<Event> {
    import(&fixture(&format!("sessions/{name}.jsonl")))
}

fn text<'e>(e: &'e Event, field: &str) -> Option<&'e str> {
    e.fields.get(field).and_then(Value::as_text)
}

fn said(es: &[Event]) -> Vec<(bool, String)> {
    es.iter()
        .map(|e| {
            (
                e.fields.get("is_from_self") == Some(&Value::Bool(true)),
                text(e, "body_text").unwrap().to_owned(),
            )
        })
        .collect()
}

fn decision(e: &Event) -> bool {
    e.fields.get("decision") == Some(&Value::Bool(true))
}

fn all_text(es: &[Event]) -> String {
    es.iter()
        .flat_map(|e| e.fields.values())
        .filter_map(Value::as_text)
        .collect::<Vec<_>>()
        .join("\n")
}

const FORM: &str = "The form is in place. Two ways to store signups:\n\n1. A sheet\n2. The mail list\n\n```sh\necho \"is this a question?\"\n```\nWhich one should I use?";
const DEPLOY: &str = "Signups now go to the mail list. Should I deploy it to staging now, or wait for Maya's review?";

// ---------------------------------------------------------------------------
// 1. What you typed and each turn's closing message

#[test]
fn a_claude_code_transcript_gives_what_you_typed_and_each_turns_closing_message() {
    let es = read("claude-code");
    assert_eq!(
        said(&es),
        vec![
            (
                true,
                "Draft the launch page for the kite shop. Use the palette in brand.md.".into()
            ),
            (
                false,
                "The page is drafted in launch.html with the teal and sand palette.".into()
            ),
            (
                true,
                "Add a signup form. The test key is sk-ant-api03-INVENTEDinventedINVENTED0000000000 if you need it.".into()
            ),
            (false, FORM.into()),
            (true, "Use the mail list.".into()),
            (false, DEPLOY.into()),
        ]
    );
    let all = all_text(&es);
    for never in [
        "never imported",
        "read brand.md first",
        "teal and sand. Never",
        "hunter-invented",
        "cat .env",
        "toolu_",
        "/model",
        "Request interrupted",
        "background task",
        "another session",
        "injected reminder",
    ] {
        assert!(!all.contains(never), "{never:?} was imported");
    }
    for e in &es {
        assert_eq!(e.kind.as_str(), "message");
        assert_eq!(
            text(e, "thread_id"),
            Some("claude-code:5f0c1d2e-0000-4000-8000-00000000c1a0")
        );
        assert_eq!(text(e, "agent"), Some("claude-code"));
        assert_eq!(text(e, "project"), Some(KITE));
        assert_eq!(
            text(e, "subject"),
            Some("Kite launch page"),
            "the session's title"
        );
        assert_eq!(e.fields["untrusted_content"], Value::Bool(true));
    }
    assert_eq!(text(&es[0], "sender_id"), Some("sam@example.com"));
    assert!(text(&es[0], "recipients").unwrap().contains("claude-code"));
    assert_eq!(text(&es[1], "sender_id"), Some("claude-code"));
    assert!(
        text(&es[1], "recipients")
            .unwrap()
            .contains("sam@example.com")
    );
    assert_eq!(
        es[1].at,
        t("2026-12-08T09:03:00Z"),
        "the closing message's own time"
    );
}

#[test]
fn a_codex_rollout_gives_what_you_typed_and_each_turns_closing_message() {
    let es = read("codex");
    assert_eq!(
        said(&es),
        vec![
            (true, "Check why the checkout test fails.".into()),
            (
                false,
                "The test fails because the price is rounded twice. I can fix the rounding in \
                 cart.rs or change the test. Do you approve changing cart.rs?"
                    .into()
            ),
            (
                true,
                "Yes, change cart.rs. The staging header is Authorization: Bearer eyJinvented.payload.signature0000".into()
            ),
            (
                false,
                "Fixed the double rounding in cart.rs; the checkout test passes.".into()
            ),
        ]
    );
    let all = all_text(&es);
    for never in [
        "never imported",
        "Running the checkout test",
        "environment_context",
        "cargo test",
        "FAILED",
    ] {
        assert!(!all.contains(never), "{never:?} was imported");
    }
    for e in &es {
        assert_eq!(
            text(e, "thread_id"),
            Some("codex:0199ab12-0000-7000-8000-00000000c0de")
        );
        assert_eq!(text(e, "agent"), Some("codex"));
        assert_eq!(text(e, "project"), Some("/home/sam/projects/kite/shop"));
    }
}

#[test]
fn a_turn_still_working_has_no_closing_message_yet() {
    let dir = scratch("working");
    let whole = fs::read_to_string(fixture("sessions/claude-code.jsonl")).unwrap();
    // The transcript up to and including the line with this uuid.
    let up_to = |uuid: &str| {
        let mut cut = Vec::new();
        for l in whole.lines() {
            cut.push(l);
            if l.contains(&format!("\"uuid\": \"{uuid}\"")) {
                break;
            }
        }
        let path = dir.join(format!("working-{uuid}.jsonl"));
        fs::write(&path, cut.join("\n") + "\n").unwrap();
        import(&path)
    };
    // The agent wrote a line, then called a tool that is still running: what it wrote is
    // not the turn's closing message.
    let es = up_to("a3");
    assert_eq!(
        said(&es),
        vec![(
            true,
            "Draft the launch page for the kite shop. Use the palette in brand.md.".into()
        )]
    );
    // The last turn has only a tool call, its result and an API error so far.
    let es = up_to("a7");
    assert_eq!(es.len(), 5, "{:?}", said(&es));
    assert_eq!(said(&es)[4], (true, "Use the mail list.".into()));
}

#[test]
fn a_line_still_being_written_is_left_for_the_next_read() {
    let dir = scratch("partial");
    let whole = fs::read_to_string(fixture("sessions/codex.jsonl")).unwrap();
    let path = dir.join("partial.jsonl");
    fs::write(&path, format!("{whole}{{\"timestamp\": \"2026-12-09T16:40")).unwrap();
    let import = FileSource::new(
        SourceId::new("sessions"),
        &path,
        Format::AgentSession,
        fetched(),
    )
    .with_options(sam_only())
    .import()
    .expect("a half-written last line does not stop the file");
    assert_eq!(import.events.len(), 4);
    assert_eq!(import.receipt.skipped.len(), 1, "{}", import.receipt);
}

#[test]
fn a_malformed_line_inside_the_file_stores_nothing_and_says_where() {
    let dir = scratch("malformed");
    let whole = fs::read_to_string(fixture("sessions/codex.jsonl")).unwrap();
    let mut lines: Vec<&str> = whole.lines().collect();
    lines.insert(5, "{not json");
    let path = dir.join("bad.jsonl");
    fs::write(&path, lines.join("\n") + "\n").unwrap();
    let receipt = FileSource::new(
        SourceId::new("sessions"),
        &path,
        Format::AgentSession,
        fetched(),
    )
    .import()
    .expect_err("a broken line in the middle is not skipped");
    assert_eq!(receipt.not_read[0].at, "line 6");
}

#[test]
fn the_same_transcript_read_twice_gives_the_same_records() {
    for name in ["claude-code", "codex"] {
        assert_eq!(read(name), read(name), "{name}");
    }
}

// ---------------------------------------------------------------------------
// 3 and 4. A closing message that asks, and the decision you gave

#[test]
fn a_closing_message_that_asks_you_to_decide_or_approve_carries_the_question() {
    let es = read("claude-code");
    let asks: Vec<Option<&str>> = es.iter().map(|e| text(e, "asks")).collect();
    assert_eq!(
        asks,
        vec![
            None,
            None,
            None,
            Some("Which one should I use?"),
            None,
            Some("Should I deploy it to staging now, or wait for Maya's review?"),
        ],
        "a question inside a code block is not the one asked"
    );
    let codex = read("codex");
    assert_eq!(
        text(&codex[1], "asks"),
        Some("Do you approve changing cart.rs?")
    );
    assert_eq!(text(&codex[3], "asks"), None);
}

#[test]
fn what_you_typed_after_a_question_is_marked_as_your_decision() {
    let es = read("claude-code");
    let decided: Vec<bool> = es.iter().map(decision).collect();
    assert_eq!(decided, vec![false, false, false, false, true, false]);
    let codex = read("codex");
    let decided: Vec<bool> = codex.iter().map(decision).collect();
    assert_eq!(decided, vec![false, false, true, false]);
}

// ---------------------------------------------------------------------------
// Issue #236. A question the agent asks through its question tool, and your answer

/// Who said it, what, the question it asks, and whether it is marked your decision.
fn turns(es: &[Event]) -> Vec<(bool, &str, Option<&str>, bool)> {
    es.iter()
        .map(|e| {
            (
                e.fields.get("is_from_self") == Some(&Value::Bool(true)),
                text(e, "body_text").unwrap(),
                text(e, "asks"),
                decision(e),
            )
        })
        .collect()
}

/// A fixture with `more` lines after it.
fn followed_by(name: &str, more: &[serde_json::Value]) -> Vec<Event> {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let dir = scratch(&format!("followed-{name}-{call}"));
    let mut whole = fs::read_to_string(fixture(&format!("sessions/{name}.jsonl"))).unwrap();
    for line in more {
        whole.push_str(&line.to_string());
        whole.push('\n');
    }
    let path = dir.join("more.jsonl");
    fs::write(&path, whole).unwrap();
    import(&path)
}

const PHOTO: &str = "Which photo goes at the top?";
const SIGN_UPS: &str = "Where should sign-ups go?\nPick a colour for the button";

/// Sentences 1 and 2: the question is the agent's message, its words are what it asks,
/// and your answer is yours, marked as a decision. Nothing else of the call is imported.
#[test]
fn a_question_asked_through_claude_codes_tool_is_kept_with_your_answer() {
    let es = read("claude-code-question");
    assert_eq!(
        turns(&es),
        vec![
            (true, "Plan the picnic page for the kite shop.", None, false),
            (false, PHOTO, Some(PHOTO), false),
            (true, "The red kite", None, true),
            (false, "The page now opens with the red kite.", None, false),
            (true, "Now the sign-up page.", None, false),
            // The last turn waits on this: the text before it is no closing message.
            (
                false,
                SIGN_UPS,
                Some("Where should sign-ups go? Pick a colour for the button"),
                false
            ),
        ]
    );
    let all = all_text(&es);
    for never in ["never imported", "The beach", "Teal", "Two photos"] {
        assert!(!all.contains(never), "{never:?} was imported");
    }
}

/// One line of a Claude Code log that answers the call the fixture ends on.
fn claude_result(result: serde_json::Value, content: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "user", "uuid": "u9", "timestamp": "2026-12-10T12:00:00.000Z",
        "sessionId": "5f0c1d2e-0000-4000-8000-00000000c1a5",
        "cwd": "/home/sam/projects/kite", "isSidechain": false,
        "message": {"role": "user", "content": [
            {"tool_use_id": "toolu_q2", "type": "tool_result", "content": content}
        ]},
        "toolUseResult": result
    })
}

/// Sentence 2: two questions answered at once keep both, each beside its question; a log
/// that names the answers only in the result's text is read too.
#[test]
fn your_answers_to_several_questions_are_one_decision() {
    let text = "Your questions have been answered: \"Where should sign-ups go?\"=\"The mail \
                list\", \"Pick a colour for the button\"=\"Teal\". You can now continue.";
    let answers = serde_json::json!({"answers": {
        "Pick a colour for the button": "Teal",
        "Where should sign-ups go?": "The mail list"
    }});
    for result in [answers, serde_json::Value::Null] {
        let es = followed_by("claude-code-question", &[claude_result(result, text)]);
        assert_eq!(es.len(), 7, "{:?}", said(&es));
        assert_eq!(
            turns(&es)[6],
            (
                true,
                "Where should sign-ups go? The mail list\nPick a colour for the button Teal",
                None,
                true
            )
        );
        assert_eq!(es[6].at, t("2026-12-10T12:00:00Z"));
    }
}

/// A question you turned away without an answer is not one it still asks. An earlier read
/// may have stored it, so it is handed over as deleted, with no words.
#[test]
fn a_question_turned_away_is_no_longer_asked() {
    let away = "The user doesn't want to proceed with this tool use.";
    let es = followed_by(
        "claude-code-question",
        &[claude_result(serde_json::json!(away), away)],
    );
    let (withdrawn, kept) = es.split_last().unwrap();
    assert_eq!(kept.len(), 5, "{:?}", said(&es));
    assert!(kept.iter().all(|e| !e.deleted));
    assert_eq!(text(&kept[4], "body_text"), Some("Now the sign-up page."));
    assert!(withdrawn.deleted);
    assert_eq!(text(withdrawn, "body_text"), Some(""));
    assert_eq!(text(withdrawn, "asks"), None);
}

/// Sentence 4: Codex's two question tools. One goes on working: your answer comes as a
/// message in the same turn, and a question left open when the turn ends is what the
/// session still waits on. The other waits for its answer. One marked secret is not read.
#[test]
fn a_question_asked_through_codexs_tools_is_kept_with_your_answer() {
    let es = read("codex-question");
    assert_eq!(
        turns(&es),
        vec![
            (true, "Set up the shop's delivery page.", None, false),
            (
                false,
                "Do we deliver on Sundays?",
                Some("Do we deliver on Sundays?"),
                false
            ),
            (true, "Only in December", None, true),
            (
                false,
                "The delivery page offers Sundays in December.",
                None,
                false
            ),
            (true, "Now the returns page.", None, false),
            (
                false,
                "How many days do people have to return a kite?",
                Some("How many days do people have to return a kite?"),
                false
            ),
            (true, "30 days", None, true),
            (
                false,
                "Who pays the return postage?",
                Some("Who pays the return postage?"),
                false
            ),
            (
                false,
                "The returns page is ready but for the postage line.",
                Some("Who pays the return postage?"),
                false
            ),
        ]
    );
    let all = all_text(&es);
    for never in [
        "never imported",
        "Never imported",
        "invented-secret-answer",
        "test shop",
        "send_user_message_question_reply",
        "accepted",
    ] {
        assert!(!all.contains(never), "{never:?} was imported");
    }
}

// ---------------------------------------------------------------------------
// 2. The sessions source reads only the project folders you chose

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sessions")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Write `text` to `path`, last changed at `at` seconds after the epoch.
fn put(path: &Path, text: &str, at: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
        .unwrap();
}

/// A home folder with the two fixture sessions in project `kite`, and the same two
/// moved to project `lantern`.
fn home(name: &str) -> PathBuf {
    let home = scratch(name);
    let claude = fs::read_to_string(fixture("sessions/claude-code.jsonl")).unwrap();
    let codex = fs::read_to_string(fixture("sessions/codex.jsonl")).unwrap();
    let lantern = |t: &str| {
        t.replace(KITE, "/home/sam/projects/lantern")
            .replace("00000000c1a0", "00000000c1a1")
            .replace("00000000c0de", "00000000c0df")
    };
    let projects = home.join(".claude/projects");
    put(
        &projects.join("-home-sam-projects-kite/5f0c1d2e-0000-4000-8000-00000000c1a0.jsonl"),
        &claude,
        1_000,
    );
    put(
        &projects.join("-home-sam-projects-lantern/5f0c1d2e-0000-4000-8000-00000000c1a1.jsonl"),
        &lantern(&claude),
        1_000,
    );
    // Its folder name starts with the chosen project's: only the path inside tells.
    put(
        &projects.join("-home-sam-projects-kite-old/5f0c1d2e-0000-4000-8000-00000000c1a2.jsonl"),
        &claude
            .replace(KITE, "/home/sam/projects/kite-old")
            .replace("00000000c1a0", "00000000c1a2"),
        1_000,
    );
    let days = home.join(".codex/sessions/2026/12/09");
    put(
        &days.join("rollout-2026-12-09T14-00-00-0199ab12-0000-7000-8000-00000000c0de.jsonl"),
        &codex,
        1_000,
    );
    put(
        &days.join("rollout-2026-12-09T15-00-00-0199ab12-0000-7000-8000-00000000c0df.jsonl"),
        &lantern(&codex),
        1_000,
    );
    home
}

fn sessions(home: &Path, project: &str) -> Config {
    Config {
        kind: Kind::AgentSessions,
        account: "sam@example.com".into(),
        container: project.into(),
        address: home.display().to_string(),
        ..Config::default()
    }
}

fn begin() -> Cursor {
    Cursor {
        source: SourceId::new("kite-sessions"),
        position: String::new(),
        watermark: Time::EARLIEST,
    }
}

#[test]
fn the_sessions_source_reads_only_the_project_folders_you_chose() {
    let home = home("chosen");
    let now = t("2026-12-10T12:00:00Z");
    let page = Reader::new(sessions(&home, KITE), &Http, now)
        .read(&begin())
        .unwrap();
    assert_eq!(
        page.events.len(),
        10,
        "six from Claude Code, four from Codex"
    );
    for e in &page.events {
        let project = text(e, "project").unwrap();
        assert!(
            project == KITE || project.starts_with(&format!("{KITE}/")),
            "{project}"
        );
        assert_eq!(text(e, "method"), Some("session_log"));
        assert!(
            !e.fields.contains_key("raw_ref"),
            "a transcript is never kept whole: it holds tool output"
        );
    }
    assert!(!all_text(&page.events).contains("lantern"));
    assert!(!all_text(&page.events).contains("never imported"));

    // Nothing changed: the next read finds nothing.
    let again = Reader::new(sessions(&home, KITE), &Http, now)
        .read(&page.next)
        .unwrap();
    assert!(again.events.is_empty(), "{:?}", said(&again.events));

    // A session goes on: only that transcript is read again.
    let path = home.join(
        ".claude/projects/-home-sam-projects-kite/5f0c1d2e-0000-4000-8000-00000000c1a0.jsonl",
    );
    let mut more = fs::read_to_string(&path).unwrap();
    more.push_str(
        &serde_json::json!({
            "type": "user", "uuid": "u11", "timestamp": "2026-12-08T11:00:00.000Z",
            "sessionId": "5f0c1d2e-0000-4000-8000-00000000c1a0", "cwd": KITE,
            "isSidechain": false, "origin": {"kind": "human"},
            "message": {"role": "user", "content": "Wait for Maya's review."}
        })
        .to_string(),
    );
    more.push('\n');
    put(&path, &more, 2_000);
    let after = Reader::new(sessions(&home, KITE), &Http, now)
        .read(&again.next)
        .unwrap();
    assert_eq!(after.events.len(), 7, "{:?}", said(&after.events));
    let last = after.events.last().unwrap();
    assert_eq!(text(last, "body_text"), Some("Wait for Maya's review."));
    assert!(decision(last), "it answers the question asked before it");
}

#[test]
fn a_project_folder_must_be_a_full_path() {
    let home = home("relative");
    let mut config = sessions(&home, "projects/kite");
    assert!(config.validate().is_err());
    config.container = String::new();
    assert!(config.validate().is_err());
    config.container = KITE.into();
    assert!(config.validate().is_ok());
}
