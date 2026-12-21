//! Another Claude account for the page's Claude panel, beside the one Claude Code uses in
//! your terminal. It signs in to a settings folder of its own, so yours stays signed in.
//! Its own test binary, because it points `REHEARSAL_CLAUDE_OTHER` at that folder. The
//! stand-in for `claude` (`fixtures/fake-claude`) signs in when the test writes the account
//! chosen in the browser.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use serde_json::{Value, json};
use server::ServerFile;
use support::*;

/// The other account's folder. The tests share it, so they run one at a time, each from an
/// empty folder.
fn other() -> (PathBuf, MutexGuard<'static, ()>) {
    static ONE: Mutex<()> = Mutex::new(());
    static SET: OnceLock<PathBuf> = OnceLock::new();
    let held = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = SET.get_or_init(|| {
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-claude");
        let dir = scratch("agent-other-claude").join("settings");
        // Set once, before any server of this binary starts a session.
        unsafe {
            std::env::set_var("REHEARSAL_CLAUDE", fake);
            std::env::set_var("REHEARSAL_CLAUDE_OTHER", &dir);
            // As when a company sets Claude Code up, or a Claude app starts Rehearsal.
            std::env::set_var("ANTHROPIC_BASE_URL", "https://gateway.cedar.example");
            std::env::set_var("CLAUDE_CODE_OAUTH_TOKEN", "invented");
            std::env::set_var("CLAUDE_CODE_USE_BEDROCK", "0");
        }
        dir
    });
    let _ = fs::remove_dir_all(dir);
    (dir.clone(), held)
}

fn sam() -> Value {
    json!({"email": "sam@example.com", "organization": "Cedar Ridge", "plan": "enterprise"})
}

fn kim() -> Value {
    // claude.ai's own name for one person's organization, which says the email again.
    json!({"email": "kim@example.com", "organization": "kim@example.com's Organization", "plan": "max"})
}

/// What `claude auth status` prints for an account.
fn status_of(a: &Value) -> Value {
    let org = if a["organization"] == "Cedar Ridge" {
        json!("org-cedar")
    } else {
        json!(format!("org of {}", a["email"]))
    };
    json!({"loggedIn": true, "authMethod": "claude.ai", "email": a["email"],
        "orgName": a["organization"], "subscriptionType": a["plan"],
        "orgId": org, "storedLoginOrganizationUuid": org})
}

fn view(file: &ServerFile) -> Value {
    let (code, body) = get(file, "/view/agent");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn choose(file: &ServerFile, body: Value) -> (u16, Value) {
    send_json(file, "POST", "/agent/account", &body)
}

fn until(file: &ServerFile, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    let mut seen = Value::Null;
    eventually(what, || {
        seen = view(file);
        ok(&seen)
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

/// One claude.ai connector, so a check of the sources is quick.
fn calendar(dir: &Path) {
    let one = json!([{"name": "claude.ai Google Calendar", "status": "connected", "type": "claudeai-proxy", "scope": "claudeai"}]);
    fs::write(dir.join("fake-claude.sources"), one.to_string()).unwrap();
}

fn data(name: &str) -> PathBuf {
    let root = folder(name);
    fs::create_dir_all(root.join("agent")).unwrap();
    calendar(&root.join("agent"));
    root
}

/// You finish the sign-in in the browser, as `account`.
fn browser(root: &Path, account: &Value) {
    if let Some(other) = std::env::var_os("REHEARSAL_CLAUDE_OTHER")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
    {
        calendar(&other);
    }
    let chosen = if account.is_null() {
        Value::Null
    } else {
        status_of(account)
    };
    let dir = root.join("agent");
    fs::write(dir.join("chosen"), chosen.to_string()).unwrap();
    fs::rename(dir.join("chosen"), dir.join("fake-claude.browser")).unwrap();
}

fn alive(pid: &Value) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// The process id of the last sign-in that started, once it has.
fn sign_in(root: &Path, nth: usize) -> Value {
    let log = root.join("agent/fake-claude.login");
    eventually("the sign-in starts", || lines(log.clone()).len() == nth);
    lines(log).pop().unwrap()
}

fn notes(v: &Value) -> Vec<&str> {
    let all = v["items"].as_array().unwrap().iter();
    all.filter(|i| i["who"] == "note")
        .map(|i| i["text"].as_str().unwrap())
        .collect()
}

#[test]
fn another_account_signs_in_beside_yours_and_the_panel_moves_to_it_and_back() {
    let (dir, _held) = other();
    let root = data("account-other");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    let (code, body) = send_json(&file, "POST", "/agent/say", &json!({"text": "hello"}));
    assert_eq!(code, 200, "{body}");
    let first = until(&file, "Claude answers on your account", |v| {
        v["state"] == "idle" && v["account"] == sam()
    });
    assert_eq!(first["using_other"], false, "{first}");
    assert_eq!(first["other_account"], Value::Null);
    assert_eq!(first["signing_in"], Value::Null);

    // The first time, it signs in: to its own folder, with a line for a terminal.
    let (code, body) = choose(&file, json!({"use": "other"}));
    assert_eq!(code, 200, "{body}");
    let login = sign_in(&root, 1);
    assert_eq!(login["config"], dir.to_str().unwrap());
    let waiting = view(&file);
    let line = waiting["signing_in"]["command"].as_str().unwrap();
    assert!(
        line.contains("CLAUDE_CONFIG_DIR=") && line.contains(dir.to_str().unwrap()),
        "{line}"
    );
    assert!(line.ends_with("auth login"), "{line}");
    assert_eq!(
        waiting["account"],
        sam(),
        "nothing changes until you have signed in"
    );

    browser(&root, &kim());
    let moved = until(&file, "the panel moves to the other account", |v| {
        v["using_other"] == true && v["other_account"] == sam() && v["connecting"] == false
    });
    assert_eq!(moved["account"], kim());
    assert_eq!(moved["signing_in"], Value::Null);
    // A conversation stays with its account, and the page says so.
    assert_ne!(moved["session"], first["session"]);
    assert_eq!(
        notes(&moved),
        ["Now using kim@example.com. A new conversation starts here."]
    );
    let (code, body) = send_json(&file, "POST", "/agent/say", &json!({"text": "hello again"}));
    assert_eq!(code, 200, "{body}");
    let said = until(&file, "Claude answers on the other account", |v| {
        v["state"] == "idle"
            && v["items"].as_array().unwrap().last().unwrap()["text"] == "You said: hello again"
    });
    let resume = said["resume"].as_str().unwrap();
    assert!(
        resume.contains(&format!(
            "CLAUDE_CONFIG_DIR='{}' claude --resume",
            dir.display()
        )),
        "{resume}"
    );
    // It uses the sign-in in its folder, not one the environment brings, and does not go
    // through a gateway set for yours.
    let env = lines(root.join("agent/fake-claude.env"));
    assert_eq!(env.last().unwrap(), &json!({"config": dir, "brought": []}));
    assert_eq!(
        env[0],
        json!({"config": null, "brought": ["ANTHROPIC_BASE_URL", "CLAUDE_CODE_OAUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK"]})
    );

    // Back and forth, both stay signed in.
    for (which, account) in [("usual", sam()), ("other", kim())] {
        let (code, body) = choose(&file, json!({"use": which}));
        assert_eq!(code, 200, "{body}");
        let v = until(&file, "the panel changes account", |v| {
            v["account"] == account && v["connecting"] == false
        });
        assert_eq!(v["signing_in"], Value::Null, "{v}");
        assert_eq!(v["using_other"], which == "other");
    }
    assert_eq!(lines(root.join("agent/fake-claude.login")).len(), 1);
    // The data folder travels; a sign-in does not go with it.
    assert!(!dir.starts_with(&root));
}

#[test]
fn signing_in_to_the_account_you_already_use_changes_nothing_and_says_so() {
    let (_, _held) = other();
    let root = data("account-same");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    choose(&file, json!({"use": "other"}));
    sign_in(&root, 1);
    browser(&root, &sam());
    let v = until(&file, "the sign-in ends", |v| v["signing_in"].is_null());
    assert_eq!(v["using_other"], false);
    assert_eq!(
        v["sign_in_note"],
        "That signed in to sam@example.com, Cedar Ridge, the account you already use. Switch accounts on claude.ai, then try again."
    );
    // Trying again signs in again instead of moving to the same account.
    let (code, body) = choose(&file, json!({"use": "other"}));
    assert_eq!(code, 200, "{body}");
    assert_eq!(view(&file)["sign_in_note"], Value::Null);
    sign_in(&root, 2);
    browser(&root, &Value::Null);
    let v = until(&file, "the second sign-in ends", |v| {
        v["signing_in"].is_null()
    });
    assert_eq!(v["sign_in_note"], "The sign-in did not finish. Try again.");
    assert_eq!(v["using_other"], false);
}

#[test]
fn a_signed_out_claude_code_says_so_and_signs_in_to_the_same_conversation() {
    let (_, _held) = other();
    let root = data("account-out");
    let dir = root.join("agent");
    fs::write(
        dir.join("fake-claude.account"),
        json!({"loggedIn": false, "authMethod": "none"}).to_string(),
    )
    .unwrap();
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    assert_eq!(view(&file)["signed_out"], false, "not known before it asks");
    send_json(&file, "POST", "/agent/sources", &json!({}));
    let out = until(&file, "it is signed out", |v| v["signed_out"] == true);
    assert_eq!(out["account"], Value::Null);
    let (code, body) = choose(&file, json!({"use": "usual"}));
    assert_eq!(code, 200, "{body}");
    assert_eq!(sign_in(&root, 1)["config"], Value::Null);
    assert_eq!(view(&file)["signing_in"]["command"], "claude auth login");
    browser(&root, &sam());
    let v = until(&file, "it is signed in", |v| {
        v["account"] == sam() && v["signing_in"].is_null()
    });
    assert_eq!(v["signed_out"], false);
    assert_eq!(v["session"], out["session"]);
    assert_eq!(notes(&v), Vec::<&str>::new());
}

#[test]
fn a_sign_in_ends_when_you_cancel_it_finish_it_in_a_terminal_or_stop_rehearsal() {
    let (dir, _held) = other();
    let root = data("account-cancel");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    choose(&file, json!({"use": "other"}));
    let cancelled = sign_in(&root, 1);
    assert!(alive(&cancelled["pid"]));
    let (code, body) = choose(&file, json!({"cancel": true}));
    assert_eq!(code, 200, "{body}");
    assert_eq!(view(&file)["signing_in"], Value::Null);
    assert!(!alive(&cancelled["pid"]));

    // You signed in from a terminal instead: coming back to the page finds it.
    choose(&file, json!({"use": "other"}));
    let left = sign_in(&root, 2);
    calendar(&dir);
    fs::write(dir.join("account.json"), status_of(&kim()).to_string()).unwrap();
    send_json(&file, "POST", "/agent/sources", &json!({}));
    until(&file, "the terminal's sign-in is found", |v| {
        v["account"] == kim() && v["using_other"] == true
    });
    assert!(!alive(&left["pid"]));

    // A different one again: signing in anew replaces the other account, and only that.
    let (code, body) = choose(&file, json!({"use": "other", "sign_in": true}));
    assert_eq!(code, 200, "{body}");
    sign_in(&root, 3);
    // Coming back before you are done ends nothing.
    send_json(&file, "POST", "/agent/sources", &json!({}));
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert!(view(&file)["signing_in"].is_object());
    let maya = json!({"email": "maya@example.com", "organization": "Maya's own", "plan": "pro"});
    browser(&root, &maya);
    until(&file, "the other account is replaced", |v| {
        v["account"] == maya && v["other_account"] == sam()
    });

    // Rehearsal stops, and no sign-in is left waiting.
    choose(&file, json!({"use": "other", "sign_in": true}));
    let last = sign_in(&root, 4);
    assert!(alive(&last["pid"]));
    drop(server);
    eventually("the sign-in ends with the server", || !alive(&last["pid"]));
}

#[test]
fn the_account_does_not_change_under_an_answer() {
    let (_, _held) = other();
    let root = data("account-busy");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    send_json(
        &file,
        "POST",
        "/agent/say",
        &json!({"text": "wait for stop"}),
    );
    let (code, body) = choose(&file, json!({"use": "other"}));
    assert_eq!(code, 409, "{body}");
    assert_eq!(
        body["error"],
        "Claude is still answering. Stop it or wait, then change the account."
    );
    assert!(!root.join("agent/fake-claude.login").exists());
    send_json(&file, "POST", "/agent/stop", &Value::Null);
    let (code, body) = choose(&file, json!({"use": "someone"}));
    assert_eq!(code, 400, "{body}");
}

#[test]
fn a_name_that_is_not_the_sign_ins_is_not_shown_as_the_account_in_use() {
    let (_, _held) = other();
    let root = data("account-unclear");
    // Claude Code keeps the name of the account last seen apart from the sign-in it uses:
    // here Kim's name, and Cedar Ridge's sign-in.
    let mut stale = status_of(&kim());
    stale["subscriptionType"] = json!("enterprise");
    stale["storedLoginOrganizationUuid"] = json!("org-cedar");
    fs::write(root.join("agent/fake-claude.account"), stale.to_string()).unwrap();
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    send_json(&file, "POST", "/agent/sources", &json!({}));
    let v = until(&file, "the account is read", |v| !v["unclear"].is_null());
    assert_eq!(
        v["unclear"],
        json!({"named": "kim@example.com", "plan": "enterprise"})
    );
    assert_eq!(v["account"], Value::Null);
    assert_eq!(v["signed_out"], false);

    // Signing in as Kim is another account, whatever name was shown before.
    choose(&file, json!({"use": "other"}));
    sign_in(&root, 1);
    browser(&root, &kim());
    let v = until(&file, "the sign-in ends", |v| {
        v["signing_in"].is_null() && v["connecting"] == false
    });
    assert_eq!(v["sign_in_note"], Value::Null);
    assert_eq!((&v["using_other"], &v["account"]), (&json!(true), &kim()));
    assert_eq!(v["unclear"], Value::Null);
    // The name beside it would be wrong too, so there is none.
    assert_eq!(v["other_account"], Value::Null);
}

#[test]
fn a_new_accounts_first_start_waits_for_its_connectors_before_it_calls_one_missing() {
    let (dir, _held) = other();
    let root = data("account-slow");
    let server = start_with(&root, vec![server::agent::routes()], vec![]);
    let file = server.info().clone();
    choose(&file, json!({"use": "other"}));
    sign_in(&root, 1);
    // Claude Code sets the new account's folder up on its first start, and lists its
    // claude.ai connectors later than on any other.
    let late = json!([{"name": "claude.ai Gmail", "status": "connected", "type": "claudeai-proxy", "scope": "claudeai", "appears": 5}]);
    let chosen = root.join("agent/chosen");
    fs::write(dir.join("fake-claude.sources"), late.to_string()).unwrap();
    fs::write(&chosen, status_of(&kim()).to_string()).unwrap();
    fs::rename(&chosen, root.join("agent/fake-claude.browser")).unwrap();
    until(&file, "the panel moves to the other account", |v| {
        v["account"] == kim()
    });
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(14);
    let v = loop {
        let v = view(&file);
        if v["connecting"] == false {
            break v;
        }
        assert!(std::time::Instant::now() < limit, "still connecting: {v}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let gmail = v["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "Gmail")
        .unwrap();
    assert_eq!(gmail["status"], "connected", "{v}");
}
