//! The page's Claude panel: one Claude Code session on this computer, run headless, whose
//! chat window is the page. These tests run a stand-in for `claude`
//! (`fixtures/fake-claude`) that answers in the CLI's stream-json, with no model call.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Value, json};
use server::ServerFile;
use support::*;

/// Every server in this test binary starts the stand-in, never the real `claude`.
fn stand_in() {
    static SET: OnceLock<()> = OnceLock::new();
    SET.get_or_init(|| {
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-claude");
        // Set once, before any server of this binary starts a session.
        unsafe { std::env::set_var("REHEARSAL_CLAUDE", fake) };
    });
}

fn view(file: &ServerFile) -> Value {
    let (code, body) = get(file, "/view/agent");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn say(file: &ServerFile, text: &str, page: &str) -> (u16, Value) {
    send_json(
        file,
        "POST",
        "/agent/say",
        &json!({"text": text, "page": page}),
    )
}

/// The item Claude wrote whose text is `text`, once the turn is over.
fn answered(file: &ServerFile, text: &str) -> Value {
    let mut seen = Value::Null;
    eventually(&format!("Claude answers {text:?}"), || {
        seen = view(file);
        seen["state"] == "idle"
            && seen["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["who"] == "claude" && i["text"] == text)
    });
    seen
}

fn lines(path: PathBuf) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn after<'a>(args: &'a Value, flag: &str) -> Option<&'a str> {
    let args = args.as_array().unwrap();
    let at = args.iter().position(|a| a == flag)?;
    args[at + 1].as_str()
}

#[test]
fn what_the_page_says_reaches_one_claude_session_and_its_reply_comes_back() {
    stand_in();
    let root = folder("agent-say");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let before = view(&file);
    assert_eq!(before["state"], "off", "{before}");
    assert_eq!(before["items"], json!([]));

    let (code, body) = say(&file, "hello there", "/s/atlas-slip");
    assert_eq!(code, 200, "{body}");
    let first = answered(&file, "You said: hello there");
    let (code, body) = say(&file, "and again", "/today");
    assert_eq!(code, 200, "{body}");
    let after_two = answered(&file, "You said: and again");

    // What you typed and what Claude wrote, each once, in order: the whole message
    // does not repeat the text that came in parts.
    let shown: Vec<(String, String)> = after_two["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["who"].as_str().unwrap().into(),
                i["text"].as_str().unwrap().into(),
            )
        })
        .collect();
    let expected = [
        ("you", "hello there"),
        ("claude", "You said: hello there"),
        ("you", "and again"),
        ("claude", "You said: and again"),
    ];
    assert_eq!(
        shown,
        expected.map(|(w, t)| (w.to_string(), t.to_string())),
        "{after_two}"
    );

    // One process for both messages: the same session, started once, headless.
    let dir = root.join("agent");
    let starts = lines(dir.join("fake-claude.log"));
    assert_eq!(starts.len(), 1, "{starts:?}");
    let args = &starts[0];
    let id = after(args, "--session-id").expect("a new session names its id");
    assert_eq!(first["session"], id);
    assert_eq!(after_two["session"], id);
    for (flag, value) in [
        ("--input-format", "stream-json"),
        ("--output-format", "stream-json"),
        ("--permission-prompt-tool", "mcp__rehearsal__approve"),
    ] {
        assert_eq!(after(args, flag), Some(value), "{args}");
    }
    assert!(args.as_array().unwrap().iter().any(|a| a == "-p"), "{args}");
    let config: Value =
        serde_json::from_str(&fs::read_to_string(after(args, "--mcp-config").unwrap()).unwrap())
            .unwrap();
    let rehearsal = &config["mcpServers"]["rehearsal"];
    assert_eq!(rehearsal["args"].as_array().unwrap().last().unwrap(), "mcp");
    assert_eq!(rehearsal["env"]["REHEARSAL_AGENT_APPROVALS"], "1");

    // Claude is told which screen you had open; you see only your own words.
    let said: Vec<Value> = lines(dir.join("fake-claude.said"));
    assert_eq!(said.len(), 2);
    assert!(
        said[0].as_str().unwrap().contains("/s/atlas-slip")
            && said[0].as_str().unwrap().ends_with("hello there"),
        "{said:?}"
    );
    assert!(
        after_two["resume"]
            .as_str()
            .unwrap()
            .contains(&format!("claude --resume {id}"))
    );
    send_json(&file, "POST", "/agent/new", &Value::Null);
}

#[test]
fn a_tool_call_shows_with_its_name_and_finishes() {
    stand_in();
    let root = folder("agent-tool");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    say(&file, "please use a tool", "/today");
    let seen = answered(&file, "You said: please use a tool");
    let tool = seen["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["who"] == "tool")
        .unwrap_or_else(|| panic!("no tool item in {seen}"));
    assert!(
        tool["text"].as_str().unwrap().contains("get_scope"),
        "{tool}"
    );
    assert_eq!(tool["state"], "done", "{tool}");
    send_json(&file, "POST", "/agent/new", &Value::Null);
}

#[test]
fn stopped_mid_answer_the_next_message_continues_the_same_session() {
    stand_in();
    let root = folder("agent-stop");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    say(&file, "wait for stop", "/today");
    assert_eq!(view(&file)["state"], "working");
    eventually("Claude has the message", || {
        lines(root.join("agent/fake-claude.said")).len() == 1
    });
    let (code, body) = send_json(&file, "POST", "/agent/stop", &Value::Null);
    assert_eq!(code, 200, "{body}");
    let stopped = view(&file);
    assert_eq!(stopped["state"], "stopped", "{stopped}");
    let id = stopped["session"].as_str().unwrap().to_owned();

    say(&file, "back again", "/today");
    let seen = answered(&file, "You said: back again");
    assert_eq!(seen["session"], id.as_str());
    let starts = lines(root.join("agent/fake-claude.log"));
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(after(&starts[0], "--session-id"), Some(id.as_str()));
    assert_eq!(after(&starts[1], "--resume"), Some(id.as_str()));
    assert_eq!(after(&starts[1], "--session-id"), None);
    send_json(&file, "POST", "/agent/new", &Value::Null);
}

#[test]
fn a_new_conversation_starts_a_fresh_session_and_clears_the_page() {
    stand_in();
    let root = folder("agent-new");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    say(&file, "first", "/today");
    let old = answered(&file, "You said: first")["session"]
        .as_str()
        .unwrap()
        .to_owned();
    let (code, _) = send_json(&file, "POST", "/agent/new", &Value::Null);
    assert_eq!(code, 200);
    let cleared = view(&file);
    assert_eq!(cleared["items"], json!([]), "{cleared}");
    say(&file, "second", "/today");
    let seen = answered(&file, "You said: second");
    assert_ne!(seen["session"], old.as_str());
    let starts = lines(root.join("agent/fake-claude.log"));
    assert_eq!(after(&starts[1], "--session-id"), seen["session"].as_str());
    send_json(&file, "POST", "/agent/new", &Value::Null);
}

#[test]
fn a_conversation_claude_cannot_find_gives_way_to_a_new_one() {
    stand_in();
    let root = folder("agent-gone");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    say(&file, "first", "/today");
    let old = answered(&file, "You said: first")["session"]
        .as_str()
        .unwrap()
        .to_owned();
    send_json(&file, "POST", "/agent/stop", &Value::Null);
    fs::write(root.join("agent/fake-claude.gone"), "").unwrap();

    say(&file, "are you there", "/today");
    let mut seen = Value::Null;
    eventually("the page says the conversation was not found", || {
        seen = view(&file);
        seen["state"] == "stopped" && seen["session"].is_null()
    });
    let note = seen["items"].as_array().unwrap().last().unwrap();
    assert!(
        note["text"].as_str().unwrap().contains("could not find"),
        "{seen}"
    );
    say(&file, "again", "/today");
    let fresh = answered(&file, "You said: again");
    assert_ne!(fresh["session"], old.as_str());
    send_json(&file, "POST", "/agent/new", &Value::Null);
}

#[test]
fn a_tool_claude_asks_to_use_waits_for_your_answer_on_the_page() {
    stand_in();
    let root = folder("agent-approve");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let ask = |input: Value| {
        let (code, made) = send_json(
            &file,
            "POST",
            "/agent/approvals",
            &json!({"tool_name": "Bash", "input": input}),
        );
        assert_eq!(code, 200, "{made}");
        made["id"].as_u64().unwrap()
    };
    let id = ask(json!({"command": "ls ~/Documents"}));
    let pending = view(&file);
    let card = &pending["approvals"][0];
    assert_eq!(card["id"], id);
    assert_eq!(card["tool"], "Bash");
    assert_eq!(card["preview"], "ls ~/Documents");
    let (_, undecided) = send_json(
        &file,
        "GET",
        &format!("/agent/approvals/{id}?wait=0"),
        &Value::Null,
    );
    assert_eq!(undecided, json!({"decided": false}));

    let (code, body) = send_json(
        &file,
        "POST",
        &format!("/agent/approvals/{id}"),
        &json!({"allow": true}),
    );
    assert_eq!(code, 200, "{body}");
    let (_, decided) = send_json(
        &file,
        "GET",
        &format!("/agent/approvals/{id}?wait=0"),
        &Value::Null,
    );
    assert_eq!(decided, json!({"decided": true, "allow": true}));
    let (again, _) = send_json(
        &file,
        "POST",
        &format!("/agent/approvals/{id}"),
        &json!({"allow": false}),
    );
    assert_eq!(again, 409, "an answer given stays given");
    let after_yes = view(&file);
    assert_eq!(after_yes["approvals"], json!([]), "{after_yes}");

    let no = ask(json!({"command": "rm -rf build"}));
    send_json(
        &file,
        "POST",
        &format!("/agent/approvals/{no}"),
        &json!({"allow": false}),
    );
    let (_, declined) = send_json(
        &file,
        "GET",
        &format!("/agent/approvals/{no}?wait=0"),
        &Value::Null,
    );
    assert_eq!(declined, json!({"decided": true, "allow": false}));
    let texts: Vec<String> = view(&file)["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["text"].as_str().map(String::from))
        .collect();
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Allowed") && t.contains("ls ~/Documents")),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.starts_with("Declined") && t.contains("rm -rf build")),
        "{texts:?}"
    );
    let (unknown, _) = send_json(
        &file,
        "POST",
        "/agent/approvals/999",
        &json!({"allow": true}),
    );
    assert_eq!(unknown, 404);
}

#[test]
fn an_empty_or_huge_message_is_refused_and_starts_nothing() {
    stand_in();
    let root = folder("agent-refuse");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let (empty, _) = say(&file, "   ", "/today");
    assert_eq!(empty, 400);
    let (huge, _) = say(&file, &"a".repeat(20_001), "/today");
    assert_eq!(huge, 400);
    assert!(!root.join("agent/fake-claude.log").exists());
    assert_eq!(view(&file)["state"], "off");
}

#[test]
fn a_question_a_tool_asks_through_claude_shows_on_the_page_and_your_answer_goes_back() {
    stand_in();
    let root = folder("agent-question");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let asked = |text: &str| {
        say(&file, text, "/sources");
        let mut seen = Value::Null;
        eventually("the question shows on the page", || {
            seen = view(&file);
            seen["questions"].as_array().is_some_and(|q| !q.is_empty())
        });
        assert_eq!(seen["state"], "working", "{seen}");
        seen["questions"][0].clone()
    };
    let notes = |seen: &Value| -> Vec<String> {
        seen["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["who"] == "note")
            .map(|i| i["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let question = "May Rehearsal read your messages with Maya from the last 7 days?";

    // Yes: Claude Code gets the form back accepted, with its one box ticked.
    let card = asked("please ask me");
    assert_eq!(card["from"], "rehearsal");
    assert_eq!(card["text"], question);
    let id = card["id"].as_u64().unwrap();
    let (code, body) = send_json(
        &file,
        "POST",
        &format!("/agent/questions/{id}"),
        &json!({"yes": true}),
    );
    assert_eq!(code, 200, "{body}");
    let seen = answered(
        &file,
        r#"You answered: {"action": "accept", "content": {"yes": true}}"#,
    );
    assert_eq!(seen["questions"], json!([]), "{seen}");
    assert!(
        notes(&seen).contains(&format!("Answered yes: {question}")),
        "{seen}"
    );
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/agent/questions/{id}"),
        &json!({"yes": false}),
    );
    assert_eq!(code, 404, "an answer given cannot be given again");

    // No: declined.
    let card = asked("ask me again");
    let id = card["id"].as_u64().unwrap();
    send_json(
        &file,
        "POST",
        &format!("/agent/questions/{id}"),
        &json!({"yes": false}),
    );
    let seen = answered(&file, r#"You answered: {"action": "decline"}"#);
    assert!(
        notes(&seen).contains(&format!("Answered no: {question}")),
        "{seen}"
    );

    // A form the page cannot show is declined at once, and the page says so.
    say(&file, "ask me a form", "/sources");
    let seen = answered(&file, r#"You answered: {"action": "decline"}"#);
    assert!(
        notes(&seen)
            .iter()
            .any(|n| n.contains("cannot show") && n.contains(question)),
        "{seen}"
    );
    // A request of another kind is refused at once, so Claude does not wait on it.
    say(&file, "ask me another way", "/sources");
    let seen = answered(
        &file,
        "You were refused: Rehearsal's page cannot answer this request.",
    );
    assert_eq!(seen["questions"], json!([]), "{seen}");
    send_json(&file, "POST", "/agent/new", &Value::Null);
}

#[test]
fn a_question_left_unanswered_goes_when_claude_is_stopped() {
    stand_in();
    let root = folder("agent-question-stop");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    say(&file, "ask me", "/sources");
    eventually("the question shows on the page", || {
        view(&file)["questions"]
            .as_array()
            .is_some_and(|q| !q.is_empty())
    });
    let id = view(&file)["questions"][0]["id"].as_u64().unwrap();
    send_json(&file, "POST", "/agent/stop", &Value::Null);
    let seen = view(&file);
    assert_eq!(seen["state"], "stopped", "{seen}");
    assert_eq!(seen["questions"], json!([]), "{seen}");
    let (code, _) = send_json(
        &file,
        "POST",
        &format!("/agent/questions/{id}"),
        &json!({"yes": true}),
    );
    assert_eq!(code, 404);
    send_json(&file, "POST", "/agent/new", &Value::Null);
}

/// The stand-in's connectors, which it reads when it starts, as the CLI reads claude.ai's.
fn connectors(root: &Path, list: Value) {
    let dir = root.join("agent");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("fake-claude.sources"), list.to_string()).unwrap();
}

/// The page's rows, one a service: its name, kind, where its connector is added, status,
/// and the connector it shows.
fn sources(v: &Value) -> Vec<[String; 5]> {
    let text = |x: &Value| x.as_str().unwrap_or_default().to_owned();
    v["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let [name, kind, via, status, connector] =
                ["name", "kind", "via", "status", "connector"].map(|k| text(&s[k]));
            [name, kind, via, status, connector]
        })
        .collect()
}

fn rows(list: &[[&str; 5]]) -> Vec<[String; 5]> {
    list.iter().map(|r| r.map(String::from)).collect()
}

#[test]
fn claude_ai_connectors_are_reconnected_before_the_first_message_and_the_page_lists_what_needs_you()
{
    stand_in();
    let root = folder("agent-sources");
    // In a headless session a claude.ai connector starts as needing a sign-in, even one
    // that is connected: a reconnect connects it. One that is not signed in stays so.
    connectors(
        &root,
        json!([
            {"name": "claude.ai Gmail", "status": "needs-auth", "type": "claudeai-proxy", "scope": "claudeai", "connects": true},
            {"name": "claude.ai Google Calendar", "status": "needs-auth", "type": "claudeai-proxy", "scope": "claudeai"},
            {"name": "Work Outlook", "status": "connected"},
            {"name": "Harbor Teams", "status": "needs-auth"},
            {"name": "Tide tables", "status": "connected"},
            // A second Outlook connector, not signed in: Outlook is read through the first.
            {"name": "claude.ai Office Outlook", "status": "needs-auth", "type": "claudeai-proxy", "scope": "claudeai"},
        ]),
    );
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();

    let (code, body) = say(&file, "which sources can you read?", "/today");
    assert_eq!(code, 200, "{body}");
    // Gmail was connected before the message reached Claude.
    let seen = answered(
        &file,
        "Connected now: claude.ai Gmail, Work Outlook, Tide tables",
    );
    // One row a service, what needs you first: a calendar to sign in to on claude.ai,
    // Slack, which is not added, and Teams, added in Claude Code. Outlook is connected
    // through one of its two. Tide tables is no source of messages.
    assert_eq!(
        sources(&seen),
        rows(&[
            [
                "Google Calendar",
                "calendar",
                "claude.ai",
                "needs-auth",
                "claude.ai Google Calendar"
            ],
            ["Slack", "chat", "claude.ai", "missing", ""],
            ["Teams", "chat", "Claude Code", "needs-auth", "Harbor Teams"],
            ["Gmail", "mail", "claude.ai", "connected", "claude.ai Gmail"],
            [
                "Outlook",
                "mail",
                "Claude Code",
                "connected",
                "Work Outlook"
            ],
        ]),
        "{seen}"
    );
    assert_eq!(seen["connecting"], false, "{seen}");
    // Only claude.ai's are reconnected; Claude Code signs in the others itself.
    let asked = lines(root.join("agent/fake-claude.control"));
    let kinds: Vec<&str> = asked
        .iter()
        .map(|r| r["subtype"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "mcp_status",
            "mcp_reconnect",
            "mcp_reconnect",
            "mcp_reconnect",
            "mcp_status"
        ]
    );
    let reconnected: Vec<&str> = asked[1..4]
        .iter()
        .map(|r| r["serverName"].as_str().unwrap())
        .collect();
    assert_eq!(
        reconnected,
        [
            "claude.ai Gmail",
            "claude.ai Google Calendar",
            "claude.ai Office Outlook"
        ]
    );
}

#[test]
fn check_again_finds_a_connector_added_on_claude_ai_since_the_session_started() {
    stand_in();
    let root = folder("agent-sources-again");
    connectors(
        &root,
        json!([
            {"name": "claude.ai Google Calendar", "status": "connected", "type": "claudeai-proxy", "scope": "claudeai"},
            {"name": "Work Outlook", "status": "connected"},
        ]),
    );
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let (code, body) = say(&file, "hello", "/today");
    assert_eq!(code, 200, "{body}");
    let seen = answered(&file, "You said: hello");
    assert!(
        sources(&seen).contains(&["Gmail", "mail", "claude.ai", "missing", ""].map(String::from)),
        "{seen}"
    );

    // Added on claude.ai: a running Claude Code does not see it until it starts again.
    connectors(
        &root,
        json!([
            {"name": "claude.ai Google Calendar", "status": "connected", "type": "claudeai-proxy", "scope": "claudeai"},
            {"name": "Work Outlook", "status": "connected"},
            {"name": "claude.ai Gmail", "status": "needs-auth", "type": "claudeai-proxy", "scope": "claudeai", "connects": true},
        ]),
    );
    let (code, body) = send_json(&file, "POST", "/agent/sources", &json!({}));
    assert_eq!(code, 200, "{body}");
    let mut now = Value::Null;
    eventually("Gmail is connected", || {
        now = view(&file);
        sources(&now).contains(
            &["Gmail", "mail", "claude.ai", "connected", "claude.ai Gmail"].map(String::from),
        ) && now["connecting"] == false
    });
    assert_eq!(
        sources(&now).iter().filter(|r| r[0] == "Gmail").count(),
        1,
        "{now}"
    );
    // The same conversation goes on, and nothing was said about the restart.
    let starts = lines(root.join("agent/fake-claude.log"));
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(
        after(&starts[1], "--resume"),
        after(&starts[0], "--session-id")
    );
    assert_eq!(now["state"], "idle", "{now}");
    assert_eq!(now["items"].as_array().unwrap().len(), 2, "{now}");
    let (code, body) = say(&file, "which sources now?", "/today");
    assert_eq!(code, 200, "{body}");
    answered(
        &file,
        "Connected now: claude.ai Google Calendar, Work Outlook, claude.ai Gmail",
    );
}

#[test]
fn a_reconnect_that_never_answers_holds_the_message_only_for_a_while() {
    stand_in();
    let root = folder("agent-sources-silent");
    connectors(
        &root,
        json!([
            {"name": "claude.ai Slack", "status": "needs-auth", "type": "claudeai-proxy", "scope": "claudeai", "silent": true},
        ]),
    );
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let (code, body) = say(&file, "which sources?", "/today");
    assert_eq!(code, 200, "{body}");
    assert_eq!(view(&file)["connecting"], true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
    loop {
        let v = view(&file);
        let replied = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["text"] == "Connected now: none");
        if replied && v["state"] == "idle" {
            assert_eq!(v["connecting"], false, "{v}");
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the message was never sent: {v}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn connectors_that_load_late_are_waited_for_and_reconnected_before_the_message() {
    stand_in();
    let root = folder("agent-sources-late");
    // claude.ai's list comes a second after start; a connector you added is still
    // connecting for a moment.
    connectors(
        &root,
        json!([
            {"name": "claude.ai Gmail", "status": "needs-auth", "type": "claudeai-proxy", "scope": "claudeai", "connects": true, "appears": 1.0},
            {"name": "Work Outlook", "status": "connected", "pending_for": 1.5},
        ]),
    );
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let (code, body) = say(&file, "which sources can you read?", "/today");
    assert_eq!(code, 200, "{body}");
    let seen = answered(&file, "Connected now: claude.ai Gmail, Work Outlook");
    let shown: Vec<[String; 5]> = sources(&seen)
        .into_iter()
        .filter(|r| r[3] == "connected")
        .collect();
    assert_eq!(
        shown,
        rows(&[
            ["Gmail", "mail", "claude.ai", "connected", "claude.ai Gmail"],
            [
                "Outlook",
                "mail",
                "Claude Code",
                "connected",
                "Work Outlook"
            ],
        ]),
        "{seen}"
    );
}

#[test]
fn a_question_claude_asks_shows_its_choices_and_takes_an_answer_for_each() {
    stand_in();
    let root = folder("agent-ask-user");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let questions = json!([
        {"question": "Which sources should I set up?", "header": "Sources", "multiSelect": true,
         "options": [{"label": "Outlook mail", "description": "Threads with people you name"},
                     {"label": "Slack", "description": "Channels you name"}]},
        {"question": "How far back should I read?", "header": "Days", "multiSelect": false,
         "options": [{"label": "7 days"}, {"label": "30 days"}]},
    ]);
    let (code, made) = send_json(
        &file,
        "POST",
        "/agent/approvals",
        &json!({"tool_name": "AskUserQuestion", "input": {"questions": questions}}),
    );
    assert_eq!(code, 200, "{made}");
    let id = made["id"].as_u64().unwrap();
    // The card asks the questions with their choices, not for a permission.
    let card = view(&file)["approvals"][0].clone();
    assert_eq!(card["tool"], "AskUserQuestion");
    assert_eq!(card["preview"], "Which sources should I set up?");
    assert_eq!(
        card["questions"],
        json!([
            {"question": "Which sources should I set up?", "header": "Sources", "multiSelect": true,
             "options": [{"label": "Outlook mail", "description": "Threads with people you name"},
                         {"label": "Slack", "description": "Channels you name"}]},
            {"question": "How far back should I read?", "header": "Days", "multiSelect": false,
             "options": [{"label": "7 days", "description": ""}, {"label": "30 days", "description": ""}]},
        ])
    );
    let decide = |body: Value| send_json(&file, "POST", &format!("/agent/approvals/{id}"), &body);
    // Each question needs an answer, and only those questions.
    let (code, body) =
        decide(json!({"allow": true, "answers": {"Which sources should I set up?": "Slack"}}));
    assert_eq!(code, 400, "{body}");
    let (code, body) = decide(
        json!({"allow": true, "answers": {"Which sources should I set up?": "Slack",
        "How far back should I read?": "30 days", "Send it to Maya?": "yes"}}),
    );
    assert_eq!(code, 400, "{body}");
    let answers = json!({"Which sources should I set up?": "Outlook mail, Slack",
        "How far back should I read?": "Since Monday"});
    let (code, body) = decide(json!({"allow": true, "answers": answers}));
    assert_eq!(code, 200, "{body}");
    let (_, decided) = send_json(
        &file,
        "GET",
        &format!("/agent/approvals/{id}?wait=0"),
        &Value::Null,
    );
    assert_eq!(
        decided,
        json!({"decided": true, "allow": true, "answers": answers})
    );
    let notes: Vec<String> = view(&file)["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["who"] == "note")
        .map(|i| i["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        notes,
        [
            "You answered: Which sources should I set up? Outlook mail, Slack. How far back should I read? Since Monday."
        ]
    );
}

#[test]
fn checking_sources_names_the_claude_ai_account_claude_code_uses() {
    stand_in();
    let root = folder("agent-account");
    connectors(
        &root,
        json!([
            {"name": "claude.ai Google Calendar", "status": "connected", "type": "claudeai-proxy", "scope": "claudeai"},
        ]),
    );
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    // Nothing is asked of Claude Code before a check or a message.
    assert_eq!(view(&file)["account"], Value::Null);
    let (code, body) = send_json(&file, "POST", "/agent/sources", &json!({}));
    assert_eq!(code, 200, "{body}");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while view(&file)["account"].is_null() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        view(&file)["account"],
        json!({"email": "sam@example.com", "organization": "Cedar Ridge", "plan": "enterprise"})
    );
}
