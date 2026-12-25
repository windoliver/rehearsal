//! First run in one chat (sentences 2 and 4): the person's own yes, asked by the server.
//!
//! A first decision is set up from the agent's chat. Allowing a source and saving a person
//! are the person's to approve, so the server asks the person itself, through MCP
//! elicitation, and changes nothing unless they accept. The agent cannot answer for them:
//! the answer comes back from the client, not as tool arguments. A client that cannot ask
//! gets a refusal and the commands to type. Each test drives `rehearsal mcp` over stdio, as
//! Claude Code and Codex do, and plays the client's side of each question.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn folder(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-first-run")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn rehearsal(root: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// One answer the person gives in the client's own prompt.
#[derive(Clone, Copy)]
enum Answer {
    Yes,
    /// Accepts the form but leaves the box unticked.
    AcceptUnticked,
    Decline,
    Cancel,
}

impl Answer {
    fn result(self) -> Value {
        match self {
            Answer::Yes => json!({"action": "accept", "content": {"yes": true}}),
            Answer::AcceptUnticked => json!({"action": "accept", "content": {"yes": false}}),
            Answer::Decline => json!({"action": "decline"}),
            Answer::Cancel => json!({"action": "cancel"}),
        }
    }
}

/// A client on the stdio transport. `can_ask` is whether it declares elicitation.
struct Client {
    root: PathBuf,
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Client {
    fn open(root: &Path, can_ask: bool) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(root)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut client = Client {
            root: root.into(),
            child,
            input,
            output,
            next: 1,
        };
        let capabilities = if can_ask {
            json!({"elicitation": {"form": {}}})
        } else {
            json!({})
        };
        client.send(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2025-11-25", "capabilities": capabilities,
                       "clientInfo": {"name": "test", "version": "0"}}}));
        let init = client.read();
        assert!(init["result"]["capabilities"]["tools"].is_object(), "{init}");
        client.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    fn send(&mut self, v: Value) {
        writeln!(self.input, "{v}").unwrap();
        self.input.flush().unwrap();
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.output.read_line(&mut line).unwrap() > 0, "the server hung up");
        serde_json::from_str(&line).unwrap()
    }

    /// Call one tool. Each question the server asks on the way is answered with the next
    /// of `answers`. Returns the tool's result and the questions' messages.
    fn call(&mut self, name: &str, args: Value, answers: &[Answer]) -> (Value, Vec<String>) {
        let id = self.next;
        self.next += 1;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": args}}));
        let mut asked = Vec::new();
        loop {
            let v = self.read();
            if v["method"] == "elicitation/create" {
                let message = v["params"]["message"].as_str().unwrap().to_owned();
                let schema = &v["params"]["requestedSchema"];
                assert_eq!(schema["properties"]["yes"]["type"], "boolean", "{v}");
                let answer = answers
                    .get(asked.len())
                    .unwrap_or_else(|| panic!("an unexpected question: {message}"));
                asked.push(message);
                self.send(json!({"jsonrpc": "2.0", "id": v["id"], "result": answer.result()}));
                continue;
            }
            assert_eq!(v["id"], id, "{v}");
            assert_eq!(asked.len(), answers.len(), "questions asked: {asked:?}");
            return (v["result"].clone(), asked);
        }
    }

    /// A tool's structured content, which must not be an error.
    fn ok(&mut self, name: &str, args: Value, answers: &[Answer]) -> (Value, Vec<String>) {
        let (result, asked) = self.call(name, args, answers);
        assert_ne!(result["isError"], true, "{name}: {result}");
        (result["structuredContent"].clone(), asked)
    }

    /// A tool's refusal text.
    fn refused(&mut self, name: &str, args: Value) -> String {
        let (result, asked) = self.call(name, args, &[]);
        assert_eq!(result["isError"], true, "{name}: {result}");
        assert!(asked.is_empty());
        result["content"][0]["text"].as_str().unwrap().to_owned()
    }

    fn source(&mut self, name: &str) -> Option<Value> {
        let rows = rehearsal(&self.root, &["scope", "--json"]);
        let rows: Value = serde_json::from_str(&rows).unwrap();
        rows["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["source"] == name)
            .cloned()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(&self.root)
            .arg("down")
            .output();
    }
}

fn maya_in_mail() -> Value {
    json!({"source": "mail", "account_id": "me@example.com", "person": "Maya@Example.com",
           "since": "2026-12-01", "until": "2026-12-16"})
}

#[test]
fn a_source_is_allowed_only_on_the_persons_own_yes() {
    let root = folder("allow");
    let mut client = Client::open(&root, true);

    // The question names the source, the account, the person and the dates.
    for answer in [Answer::Decline, Answer::Cancel, Answer::AcceptUnticked] {
        let (out, asked) = client.ok("allow_source", maya_in_mail(), &[answer]);
        assert_eq!(out["allowed"], false, "{out}");
        for words in ["mail", "me@example.com", "maya@example.com", "2026-12-01", "2026-12-16"] {
            assert!(asked[0].contains(words), "{words}: {}", asked[0]);
        }
        assert_eq!(client.source("mail"), None, "nothing changes without a yes");
    }
    let (out, _) = client.ok("allow_source", maya_in_mail(), &[Answer::Yes]);
    assert_eq!(out["allowed"], true, "{out}");
    let mail = client.source("mail").expect("the source is added");
    assert_eq!(mail["enabled"], true, "{mail}");
    assert_eq!(mail["allow"], json!(["person maya@example.com"]), "one person only");
    assert_eq!(mail["marks"], json!({"work": false, "sensitive": false}));

    // A block stays the person's to lift: refused before any question.
    rehearsal(&root, &["scope", "block", "mail", "person", "dan@example.com"]);
    let mut dan = maya_in_mail();
    dan["person"] = json!("dan@example.com");
    let why = client.refused("allow_source", dan);
    assert!(why.contains("block"), "{why}");
    assert_eq!(client.source("mail").unwrap()["allow"], json!(["person maya@example.com"]));

    // So does a source turned off, and one marked sensitive.
    rehearsal(&root, &["scope", "disable", "mail"]);
    assert!(client.refused("allow_source", maya_in_mail()).contains("off"));
    assert_eq!(client.source("mail").unwrap()["enabled"], false);
    rehearsal(&root, &["scope", "add", "health", "--sensitive"]);
    let mut health = maya_in_mail();
    health["source"] = json!("health");
    assert!(client.refused("allow_source", health).contains("sensitive"));
    assert_eq!(client.source("health").unwrap()["allow"], json!([]));

    // One person or one channel, never both and never all.
    let mut both = maya_in_mail();
    both["channel"] = json!("general");
    client.refused("allow_source", both);
}

#[test]
fn a_client_that_cannot_ask_gets_the_commands_and_nothing_changes() {
    let root = folder("no-ask");
    let mut client = Client::open(&root, false);
    let why = client.refused("allow_source", maya_in_mail());
    assert!(why.contains("rehearsal scope add mail"), "{why}");
    assert!(why.contains("rehearsal scope allow mail person maya@example.com"), "{why}");
    assert_eq!(client.source("mail"), None);
}

fn maya() -> Value {
    json!({"name": "Maya", "sentence": "Maya reviews my design documents.",
           "exchange": "On Monday I asked Maya to review my design document.",
           "situation": "A design review due before Friday.",
           "response": "No reply yet.",
           "handle": "maya@example.com",
           "evidence": "Mail"})
}

fn drafts(client: &mut Client) -> Vec<Value> {
    let (list, _) = client.ok("list_drafts", json!({}), &[]);
    list["result"].as_array().cloned().unwrap_or_default()
}

#[test]
fn a_person_is_saved_only_on_the_persons_own_yes_and_then_a_decision_compares() {
    let root = folder("person");
    let mut client = Client::open(&root, true);
    let (draft, asked) = client.ok("draft_person", maya(), &[]);
    assert!(asked.is_empty(), "a draft is only a proposal");
    let id = draft["id"].as_str().expect("a draft id").to_owned();
    assert!(drafts(&mut client).iter().any(|d| d["id"] == id.as_str()));

    for answer in [Answer::Decline, Answer::AcceptUnticked] {
        let (out, asked) = client.ok("confirm_draft", json!({"draft": id}), &[answer]);
        assert_eq!(out["confirmed"], false, "{out}");
        // The person sees what would be saved.
        for words in ["Maya", "maya@example.com", "On Monday I asked Maya"] {
            assert!(asked[0].contains(words), "{words}: {}", asked[0]);
        }
        assert!(drafts(&mut client).iter().any(|d| d["id"] == id.as_str()));
    }
    let (out, _) = client.ok("confirm_draft", json!({"draft": id}), &[Answer::Yes]);
    assert_eq!(out["confirmed"], true, "{out}");
    let entity = out["entity"].as_str().expect("the saved entity").to_owned();
    assert!(!drafts(&mut client).iter().any(|d| d["id"] == id.as_str()));

    // Now a decision about her can be described and compared.
    let (listed, _) = client.ok(
        "list_situations",
        json!({"text": "Should I follow up with Maya today or wait until Friday?",
               "about": entity}),
        &[],
    );
    let described = listed["described"].as_str().expect("a framed situation");
    let situation = listed["situations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == described)
        .unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(situation["subject"], entity.as_str());
    let said: Vec<&str> = situation["choices"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["said"].as_str())
        .collect();
    assert_eq!(said, ["Follow up with Maya today", "Wait until Friday"]);
}

/// Small talk shows nothing of how somebody works, so an agent leaves the exchange out, and
/// the person is asked about nothing that is not there.
#[test]
fn a_person_is_saved_without_an_exchange() {
    let root = folder("person-no-exchange");
    let mut client = Client::open(&root, true);
    let mut about = maya();
    for part in ["exchange", "situation", "response"] {
        about.as_object_mut().unwrap().remove(part).expect(part);
    }
    let (draft, _) = client.ok("draft_person", about, &[]);
    let id = draft["id"].as_str().expect("a draft id").to_owned();
    let (out, asked) = client.ok("confirm_draft", json!({"draft": id}), &[Answer::Yes]);
    assert_eq!(out["confirmed"], true, "{out}");
    assert!(asked[0].contains("maya@example.com"), "{}", asked[0]);
    for gone in ["exchange", "situation"] {
        assert!(
            !asked[0].to_lowercase().contains(gone),
            "{gone}: {}",
            asked[0]
        );
    }
}

#[test]
fn a_client_that_cannot_ask_cannot_save_a_person() {
    let root = folder("person-no-ask");
    let mut client = Client::open(&root, false);
    let (draft, _) = client.ok("draft_person", maya(), &[]);
    let id = draft["id"].as_str().unwrap().to_owned();
    let why = client.refused("confirm_draft", json!({"draft": id}));
    assert!(why.contains("rehearsal intake confirm"), "{why}");
    assert!(drafts(&mut client).iter().any(|d| d["id"] == id.as_str()));
}

/// Sentence 1: `rehearsal up --open` starts the server and hands the sign-in link to the
/// browser, without printing it. An agent that runs it never sees the token. A stand-in
/// for `open` (macOS) and `xdg-open` (Linux) records the link it is given.
#[cfg(unix)]
#[test]
fn up_open_gives_the_browser_the_sign_in_link_and_never_prints_it() {
    use std::os::unix::fs::PermissionsExt;
    let root = folder("open");
    let bin = root.with_extension("bin");
    let opened = root.with_extension("opened");
    let _ = std::fs::remove_dir_all(&bin);
    let _ = std::fs::remove_file(&opened);
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["open", "xdg-open"] {
        let script = bin.join(name);
        std::fs::write(&script, "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$OPENED\"\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let up = || {
        let out = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(&root)
            .args(["up", "--open"])
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("OPENED", &opened)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap() + &String::from_utf8(out.stderr).unwrap()
    };
    // Once to start the server, once more while it runs.
    let printed = [up(), up()];
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("server.json")).unwrap()).unwrap();
    let _ = rehearsal(&root, &["down"]);
    let (url, token) = (file["url"].as_str().unwrap(), file["token"].as_str().unwrap());
    let link = format!("{url}?token={token}\n");
    assert_eq!(std::fs::read_to_string(&opened).unwrap(), link.repeat(2));
    for out in printed {
        assert!(!out.contains(token), "the token is printed: {out}");
        assert!(out.contains("Opened the screens in your browser."), "{out}");
    }
}
