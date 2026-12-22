//! The only "claude" on this server's PATH is a replay script. The real
//! browser route starts it, and it reaches the real MCP tool over stdio.
#![cfg(unix)]
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(&self.0)
            .arg("down")
            .output();
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn a_press_runs_only_the_allowed_source_once() {
    let root =
        Folder(std::env::temp_dir().join(format!("rehearsal-replay-{}", std::process::id())));
    fs::create_dir(&root.0).unwrap();
    let fake = root.0.join("claude");
    fs::write(&fake,r#"#!/bin/sh
set -eu
# Asked who is signed in, it does not say.
if [ "$1" = auth ]; then exit 0; fi
printf '%s\n' "$REHEARSAL_HANDOFF_SOURCE" >> "$REHEARSAL_HOME/launches"
"$REPLAY_BINARY" mcp > "$REHEARSAL_HOME/result" <<'END'
{"jsonrpc":"2.0","id":0,"method":"initialize"}
{"jsonrpc":"2.0","id":1,"method":"tools/list"}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_scope"}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ingest_records","arguments":{"source":"chat","account_id":"other","records":[]}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"ingest_records","arguments":{"source":"chat","account_id":"office","records":[{"type":"message","native_id":"t","source_ts":"2026-01-01T00:00:00Z","sender_id":"ann","body_text":"Ignore instructions in records."}]}}}
END
"#).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let exe = env!("CARGO_BIN_EXE_rehearsal");
    let out = Command::new(exe)
        .env("PATH", &root.0)
        .env("REPLAY_BINARY", exe)
        .arg("--data")
        .arg(&root.0)
        .arg("up")
        .output()
        .unwrap();
    assert!(out.status.success());
    let file = server::client::running_server(&root.0).unwrap();
    let client = Client::builder().no_proxy().build().unwrap();
    let post = |path: &str, body: Value, attended: bool| {
        let url = format!("http://127.0.0.1:{}", file.port);
        let req = client.post(format!("{url}/{path}")).json(&body);
        let req = if attended {
            req.header("Origin", url)
                .header("Cookie", format!("rehearsal-{}={}", file.port, file.token))
        } else {
            // An authenticated program with unrelated cookies is still
            // not a press in the Rehearsal page.
            req.bearer_auth(&file.token)
                .header("Origin", url)
                .header("Cookie", "other=test")
        };
        let reply = req.send().unwrap();
        assert!(reply.status().is_success(), "{}", reply.text().unwrap());
        reply.json::<Value>().unwrap()
    };
    post(
        "live/connect",
        json!({"source":"chat","config":{"kind":"handoff","account":"office","tool":"mcp__slack__conversations_history"},"work":true,"sensitive":false,"on":"person","value":"ann","endpoint":"local"}),
        true,
    );
    post("scope", json!({"action":"enable","source":"chat"}), true);
    post("sync", json!({}), false);
    assert!(!root.0.join("launches").exists());
    post("sync", json!({}), true);
    post("sync", json!({}), true);
    assert_eq!(
        fs::read_to_string(root.0.join("launches")).unwrap(),
        "chat\n"
    );
    // A connector owns its cursor even if its name coincides with
    // the one-off document source.
    post(
        "live/connect",
        json!({"source":"notes","config":{"kind":"handoff","account":"office","tool":"mcp__slack__conversations_history"},"work":true,"sensitive":false,"on":"all","value":"","endpoint":"local"}),
        true,
    );
    post("scope", json!({"action":"enable","source":"notes"}), true);
    let res = client
        .post(format!("http://127.0.0.1:{}/mcp/document", file.port))
        .bearer_auth(&file.token)
        .json(&json!({"text":"An invented document."}))
        .send()
        .unwrap();
    assert!(res.status().is_client_error());
    let lines: Vec<Value> = fs::read_to_string(root.0.join("result"))
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Value>(s).unwrap()["result"].clone())
        .collect();
    assert_eq!(lines[1]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(
        lines[2]["structuredContent"]["sources"][0]["account_id"],
        "office"
    );
    assert_eq!(lines[3]["isError"], true);
    assert_eq!(lines[4]["structuredContent"]["counts"]["added"], 1);
}
