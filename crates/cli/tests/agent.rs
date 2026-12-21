//! The page's Claude panel, at the agent's door: the session the page runs answers Claude
//! Code's permission prompts with `approve` on `rehearsal mcp`, which waits for the
//! person's answer on the page. Another chat is never offered the tool.

use serde_json::{Value, json};
use server::{Bind, Options};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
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
