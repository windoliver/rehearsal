//! The page's Claude panel, at the agent's door: the session the page runs answers Claude
//! Code's permission prompts with `approve` on `rehearsal mcp`, which waits for the
//! person's answer on the page. Another chat is never offered the tool. The last test runs
//! the whole way: the stand-in for `claude` asks through the real `rehearsal mcp`, with no
//! model call.

use serde_json::{Value, json};
use server::{Bind, Options};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Door {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Door {
    fn open(root: &Path, page: bool) -> Door {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rehearsal"));
        cmd.arg("--data").arg(root).arg("mcp");
        cmd.env_remove("REHEARSAL_AGENT_APPROVALS");
        if page {
            cmd.env("REHEARSAL_AGENT_APPROVALS", "1");
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut door = Door {
            child,
            input,
            output,
        };
        door.rpc(json!({"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"2025-06-18"},"id":1}));
        writeln!(
            door.input,
            r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
        )
        .unwrap();
        door
    }
    fn send(&mut self, request: Value) {
        writeln!(self.input, "{request}").unwrap();
        self.input.flush().unwrap();
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("not JSON: {line:?}"))
    }
    fn rpc(&mut self, request: Value) -> Value {
        self.send(request);
        self.read()
    }
    fn names(&mut self) -> Vec<String> {
        let list = self.rpc(json!({"jsonrpc":"2.0","id":"list","method":"tools/list"}));
        list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Page {
    http: reqwest::blocking::Client,
    base: String,
    token: String,
}

impl Page {
    fn view(&self) -> Value {
        self.http
            .get(format!("{}/view/agent", self.base))
            .bearer_auth(&self.token)
            .send()
            .unwrap()
            .json()
            .unwrap()
    }
    /// The approval card that shows `preview`, once it shows.
    fn card(&self, preview: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let view = self.view();
            if let Some(card) = view["approvals"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["preview"] == preview)
            {
                return card.clone();
            }
            assert!(Instant::now() < until, "no card for {preview:?}: {view}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn answer_with(&self, id: &Value, body: Value) {
        let reply = self
            .http
            .post(format!("{}/agent/approvals/{id}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .unwrap();
        assert!(reply.status().is_success(), "{reply:?}");
    }
    fn answer(&self, id: &Value, allow: bool) {
        let reply = self
            .http
            .post(format!("{}/agent/approvals/{id}", self.base))
            .bearer_auth(&self.token)
            .json(&json!({"allow": allow}))
            .send()
            .unwrap();
        assert!(reply.status().is_success(), "{reply:?}");
    }
}

/// The verdict `approve` gave. Claude Code refuses a permission reply that is anything
/// but one text block ("Permission prompt tool returned an invalid result"), and reads
/// `structuredContent` before the text when there is one, so there must be none.
fn verdict(reply: &Value) -> Value {
    let result = &reply["result"];
    assert_ne!(result["isError"], true, "{reply}");
    assert!(result.get("structuredContent").is_none(), "{reply}");
    let blocks = result["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 1, "{reply}");
    assert_eq!(blocks[0]["type"], "text", "{reply}");
    serde_json::from_str(blocks[0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn the_page_answers_claude_codes_permission_prompt_and_no_other_chat_gets_the_tool() {
    let root = tempfile::tempdir().unwrap();
    drop(store::Db::create(root.path()).unwrap());
    let Bind::Bound(bound) =
        server::bind(Options::new(root.path(), "test").routes(cli::modules::routes())).unwrap()
    else {
        panic!("the folder lock is held")
    };
    let running = bound.publish().unwrap();
    let page = Page {
        http: reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap(),
        base: format!("http://127.0.0.1:{}", running.info().port),
        token: running.info().token.clone(),
    };

    // Another chat with Rehearsal's tools: no approve, and calling it is refused.
    let mut other = Door::open(root.path(), false);
    assert!(!other.names().iter().any(|n| n == "approve"));
    let refused = other.rpc(json!({"jsonrpc":"2.0","id":"x","method":"tools/call",
        "params":{"name":"approve","arguments":{"tool_name":"Bash","input":{"command":"ls"}}}}));
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(page.view()["approvals"].as_array().unwrap().is_empty());

    // The page's own session: the prompt waits for the person, and their yes goes back
    // with the tool's input unchanged.
    let mut door = Door::open(root.path(), true);
    assert!(door.names().iter().any(|n| n == "approve"));
    // It has no plugin, so the scope tells it how to hand in what a connector gives.
    let ask = |door: &mut Door, with: Value| {
        let scope = door.rpc(json!({"jsonrpc":"2.0","id":"scope","method":"tools/call",
            "params":{"name":"get_scope","arguments":with}}));
        scope["result"]["structuredContent"]["how"].clone()
    };
    let how = |door: &mut Door| ask(door, json!({}));
    let steps = how(&mut door);
    let steps = steps.as_str().unwrap();
    assert!(
        steps.trim_start().starts_with("1. Call `get_scope`."),
        "{steps}"
    );
    assert!(
        steps.contains("## An Outlook message as a record"),
        "{steps}"
    );
    assert!(how(&mut other).is_null());
    // Any other agent gets the same steps when it asks, also for a tool they do not name.
    assert_eq!(ask(&mut other, json!({"guide": true})), steps);
    assert!(
        steps.contains("## A tool this guide does not name"),
        "{steps}"
    );
    let input = json!({"command": "ls ~/Documents", "description": "List the folder"});
    door.send(
        json!({"jsonrpc":"2.0","id":"yes","method":"tools/call","params":{"name":"approve",
        "arguments":{"tool_name":"Bash","input":input,"tool_use_id":"toolu_1"}}}),
    );
    let card = page.card("ls ~/Documents");
    assert_eq!(card["tool"], "Bash");
    page.answer(&card["id"], true);
    let yes = door.read();
    assert_eq!(yes["id"], "yes");
    assert_eq!(
        verdict(&yes),
        json!({"behavior": "allow", "updatedInput": input})
    );

    // And their no is a refusal that says where it came from.
    door.send(
        json!({"jsonrpc":"2.0","id":"no","method":"tools/call","params":{"name":"approve",
        "arguments":{"tool_name":"mcp__slack__post_message","input":{"text":"hi"}}}}),
    );
    let card = page.card(r#"{"text":"hi"}"#);
    assert_eq!(card["tool"], "slack · post_message");
    page.answer(&card["id"], false);
    let no = verdict(&door.read());
    assert_eq!(no["behavior"], "deny", "{no}");
    assert!(no["message"].as_str().unwrap().contains("declined"), "{no}");

    // Claude's own questions (AskUserQuestion) come the same way. The choices made on the
    // page go back as the tool's answers, by question, several in one answer joined.
    let questions = json!([
        {"question": "Which sources should I set up?", "header": "Sources", "multiSelect": true,
         "options": [{"label": "Outlook mail", "description": "Threads with people you name"},
                     {"label": "Slack", "description": "Channels you name"}]},
        {"question": "How far back should I read?", "header": "Days", "multiSelect": false,
         "options": [{"label": "7 days", "description": ""}, {"label": "30 days", "description": ""}]},
    ]);
    door.send(
        json!({"jsonrpc":"2.0","id":"ask","method":"tools/call","params":{"name":"approve",
        "arguments":{"tool_name":"AskUserQuestion","input":{"questions":questions}}}}),
    );
    let card = page.card("Which sources should I set up?");
    let answers = json!({"Which sources should I set up?": "Outlook mail, Slack",
        "How far back should I read?": "30 days"});
    page.answer_with(&card["id"], json!({"allow": true, "answers": answers}));
    assert_eq!(
        verdict(&door.read()),
        json!({"behavior": "allow", "updatedInput": {"questions": questions, "answers": answers}})
    );
    drop(running);
}

/// The stand-in's own record of a tool use: its name, and whether it was allowed.
fn verdicts(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(root.join("agent/fake-claude.verdicts"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn an_import_asks_for_the_reads_once_and_not_for_rehearsals_own() {
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures/fake-claude");
    // Only this test starts a session, and it does so after this.
    unsafe {
        std::env::set_var("REHEARSAL_CLAUDE", fake);
        std::env::set_var("REHEARSAL_BIN", env!("CARGO_BIN_EXE_rehearsal"));
    }
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    drop(store::Db::create(root).unwrap());
    let dir = root.join("agent");
    std::fs::create_dir_all(&dir).unwrap();
    let gmail = json!([{"name": "claude.ai Gmail", "status": "connected", "type": "claudeai-proxy",
        "scope": "claudeai", "tools": [{"name": "get_message", "annotations": {"readOnly": true}}]}]);
    std::fs::write(dir.join("fake-claude.sources"), gmail.to_string()).unwrap();
    let start = kernel::nouns::Time::parse("2026-12-21T09:00:00Z").unwrap();
    let clock = Arc::new(schedule::ManualClock::new(start));
    let Bind::Bound(bound) = server::bind(
        Options::new(root, "test")
            .clock(clock.clone())
            .routes(cli::modules::routes()),
    )
    .unwrap() else {
        panic!("the folder lock is held")
    };
    let running = bound.publish().unwrap();
    let page = Page {
        http: reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap(),
        base: format!("http://127.0.0.1:{}", running.info().port),
        token: running.info().token.clone(),
    };
    let say = |tools: Value| {
        let reply = page
            .http
            .post(format!("{}/agent/say", page.base))
            .bearer_auth(&page.token)
            .json(&json!({"text": format!("use these tools: {tools}"), "page": "/today"}))
            .send()
            .unwrap();
        assert!(reply.status().is_success(), "{reply:?}");
    };
    // Every verdict the stand-in got, once its reply is over.
    let over = |count: usize| -> Vec<(String, String)> {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let (view, got) = (page.view(), verdicts(root));
            if view["state"] == "idle" && got.len() == count {
                let text = |v: &Value| v.as_str().unwrap().to_owned();
                let pair = |v: &Value| (text(&v["name"]), text(&v["behavior"]));
                return got.iter().map(pair).collect();
            }
            assert!(Instant::now() < until, "{count} verdicts: {got:?} {view}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    const READ: &str = "mcp__claude_ai_Gmail__get_message";
    const SCOPE: &str = "mcp__rehearsal__get_scope";
    const HAND_IN: &str = "mcp__rehearsal__ingest_records";
    let read = |id: &str| json!({"name": READ, "input": {"messageId": id}});

    // Three messages: Rehearsal's own read asks nothing, one yes covers the reads, and the
    // hand-in asks for itself.
    let hand_in = json!({"source": "claude-ai-gmail", "records": []});
    say(
        json!([{"name": SCOPE, "input": {}}, read("m1"), read("m2"), read("m3"),
        {"name": HAND_IN, "input": hand_in}]),
    );
    let card = page.card(r#"{"messageId":"m1"}"#);
    assert_eq!(verdicts(root).len(), 1, "get_scope asked nothing");
    assert_eq!(card["until_reply_ends"]["source"], "Gmail", "{card}");
    page.answer_with(
        &card["id"],
        json!({"allow": true, "until_reply_ends": true}),
    );
    let card = page.card(&hand_in.to_string());
    assert_eq!(card["tool"], "rehearsal · ingest_records");
    page.answer(&card["id"], false);
    let expected = [SCOPE, READ, READ, READ, HAND_IN].map(|name| {
        let said = if name == HAND_IN { "deny" } else { "allow" };
        (name.to_owned(), said.to_owned())
    });
    assert_eq!(over(5), expected);
    // Rehearsal's own read ran, and shows as any tool use does.
    let view = page.view();
    let scope = &view["items"][1];
    assert_eq!(scope["text"], "rehearsal · get_scope", "{view}");
    assert_eq!(scope["state"], "done", "{view}");

    // The next reply asks again. Left alone for ten minutes, the card is a no, and Claude
    // hears that nobody answered, not that you declined.
    say(json!([read("m4")]));
    page.card(r#"{"messageId":"m4"}"#);
    clock.advance(kernel::nouns::Span(600));
    assert_eq!(over(6)[5], (READ.to_owned(), "deny".to_owned()));
    let why = verdicts(root)[5]["message"].clone();
    assert!(why.as_str().unwrap().contains("ten minutes"), "{why}");
    drop(running);
}
