//! The page's Claude panel on a computer without Claude Code: it says so, and how to get
//! it, instead of failing on the first message. Its own test binary, because it points
//! `REHEARSAL_CLAUDE` at a program that is not there.

mod support;

use serde_json::{Value, json};
use support::*;

#[test]
fn without_claude_code_the_panel_says_how_to_get_it() {
    // Set before this binary's only server starts.
    unsafe { std::env::set_var("REHEARSAL_CLAUDE", "/nonexistent/claude") };
    let root = folder("agent-missing");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let (_, body) = get(&file, "/view/agent");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["state"], "missing", "{v}");
    assert!(v["reason"].as_str().unwrap().contains("Claude Code"), "{v}");
    let (code, refused) = send_json(&file, "POST", "/agent/say", &json!({"text": "hello"}));
    assert_eq!(code, 503, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("Claude Code"),
        "{refused}"
    );
    assert!(!root.join("agent/fake-claude.log").exists());
}
