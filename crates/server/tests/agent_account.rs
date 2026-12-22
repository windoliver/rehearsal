//! Another Claude account for the page's Claude panel, beside the one Claude Code uses in
//! your terminal. It signs in to a settings folder of its own, so yours stays signed in.
//! Its own test binary, because it points `REHEARSAL_CLAUDE_OTHER` at that folder. The
//! stand-in for `claude` (`fixtures/fake-claude`) signs in when the test writes the account
//! chosen in the browser.
//!
//! Each hand-off source reads with the account chosen for it (issue 335), whatever the panel
//! uses later.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use kernel::nouns::Span;
use schedule::ManualClock;
use serde_json::{Value, json};
use server::{Running, ServerFile};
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

/// A server that hands off every half hour, on a clock the test moves.
fn handing_off(root: &Path) -> (Running, Arc<ManualClock>) {
    server::settings::set(root, "handoff.unattended", "on").unwrap();
    let clock = clock();
    let routes = vec![
        server::core_routes(),
        server::agent::routes(),
        server::live::routes(),
        server::ingest_routes::routes::<server::live::Live>(),
        server::screens::routes::<server::live::Live>(),
    ];
    let options = options(root, &clock).routes(routes);
    let jobs = vec![server::live::handoff::jobs()];
    (start(options.jobs(jobs)), clock)
}

/// Kim is signed in to the other account, as when you did it earlier from the panel.
fn beside(dir: &Path, account: &Value) {
    fs::create_dir_all(dir).unwrap();
    calendar(dir);
    fs::write(dir.join("account.json"), status_of(account).to_string()).unwrap();
}

/// Set a hand-off source up as the form does, reading with `claude`, and turn it on. With
/// no `claude`, nothing is said about the account.
fn connect(file: &ServerFile, source: &str, claude: Option<&str>) -> (u16, Value) {
    connect_tool(file, source, claude, "mcp__gmail__list_messages")
}

fn connect_tool(file: &ServerFile, source: &str, claude: Option<&str>, tool: &str) -> (u16, Value) {
    let mut body = json!({"source": source, "work": true, "sensitive": false, "on": "all",
        "value": "", "endpoint": "local", "config": {"kind": "handoff",
        "account": "sam@example.com", "tool": tool}});
    if let Some(which) = claude {
        body["claude"] = json!(which);
    }
    let done = send_json(file, "POST", "/live/connect", &body);
    let on = json!({"action": "enable", "source": source});
    send_json(file, "POST", "/scope", &on);
    done
}

/// The source's row on the Sources screen.
fn row(file: &ServerFile, source: &str) -> Value {
    let (code, body) = get(file, "/view/sources");
    assert_eq!(code, 200, "{body}");
    let view: Value = serde_json::from_str(&body).unwrap();
    let rows = view["panels"]["sources"]["data"]["rows"].as_array();
    let found = rows.unwrap().iter().find(|r| r["name"] == source);
    found.unwrap_or_else(|| panic!("{view}")).clone()
}

/// The hand-offs that started: the source and the settings folder it read with.
fn handed_off(root: &Path) -> Vec<(String, Value)> {
    lines(root.join("fake-claude.sync"))
        .into_iter()
        .map(|l| {
            (
                l["source"].as_str().unwrap().to_owned(),
                l["config"].clone(),
            )
        })
        .collect()
}

#[test]
fn a_hand_off_reads_with_the_account_chosen_for_its_source_whatever_the_panel_uses_later() {
    let (dir, _held) = other();
    let root = data("handoff-account");
    beside(&dir, &kim());
    let (server, clock) = handing_off(&root);
    let file = server.info().clone();
    let accounts = || -> Value {
        let (code, body) = get(&file, "/live/accounts");
        assert_eq!(code, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    };
    // The form offers both accounts, and starts at the panel's.
    assert_eq!(
        accounts(),
        json!({"panel": "usual", "sources": {}, "accounts": [
            {"use": "usual", "name": "sam@example.com, Cedar Ridge", "signed_out": false},
            {"use": "other", "name": "kim@example.com", "signed_out": false}]})
    );
    for (source, claude) in [
        ("letters", Some("other")),
        ("office", Some("usual")),
        ("unsaid", None),
    ] {
        let (code, body) = connect(&file, source, claude);
        assert_eq!(code, 200, "{body}");
    }
    // Set up again with nothing said about the account, a source keeps its own.
    let (code, body) = connect(&file, "letters", None);
    assert_eq!(code, 200, "{body}");
    let shown = |source: &str| row(&file, source)["howNote"].as_str().unwrap().to_owned();
    assert_eq!(shown("letters"), "Agent sign-in · kim@example.com · local");
    assert_eq!(
        shown("office"),
        "Agent sign-in · sam@example.com, Cedar Ridge · local"
    );

    // The panel moves to Kim's account: only a source set up from now on starts there.
    let (code, body) = choose(&file, json!({"use": "other"}));
    assert_eq!(code, 200, "{body}");
    until(&file, "the panel moves to the other account", |v| {
        v["account"] == kim() && v["connecting"] == false
    });
    let (code, body) = connect(&file, "later", None);
    assert_eq!(code, 200, "{body}");
    let (code, body) = connect(&file, "office", None);
    assert_eq!(code, 200, "{body}");
    let now = accounts();
    assert_eq!(now["panel"], "other");
    assert_eq!(
        now["sources"],
        json!({"later": "other", "letters": "other", "office": "usual", "unsaid": "usual"})
    );

    clock.advance(Span(1801));
    eventually("every source is handed off", || {
        handed_off(&root).len() == 4
    });
    let mut went = handed_off(&root);
    went.sort_by(|a, b| a.0.cmp(&b.0));
    let kims = json!(dir);
    let wanted = [
        ("later", &kims),
        ("letters", &kims),
        ("office", &Value::Null),
        ("unsaid", &Value::Null),
    ];
    assert_eq!(went, wanted.map(|(s, c)| (s.to_owned(), c.clone())));
    // The other account gets no sign-in or gateway the environment sets for yours.
    for line in lines(root.join("fake-claude.sync")) {
        assert_eq!(
            line["brought"] == json!([]),
            !line["config"].is_null(),
            "{line}"
        );
    }
}

#[test]
fn a_signed_out_or_replaced_account_is_named_on_its_source_and_nothing_is_read() {
    let (dir, _held) = other();
    let root = data("handoff-signed-out");
    beside(&dir, &kim());
    let (server, clock) = handing_off(&root);
    let file = server.info().clone();
    connect(&file, "letters", Some("other"));
    connect(&file, "office", Some("usual"));
    let note = |source: &str| row(&file, source)["stateNote"].clone();
    assert_eq!(note("letters"), Value::Null);

    // Kim signs out: the source on that account says so, and the other one still reads.
    fs::remove_file(dir.join("account.json")).unwrap();
    clock.advance(Span(1801));
    let out = "Claude Code is signed out of kim@example.com. Sign in to it in the Claude panel, then choose Sync now.";
    eventually("the source says its account is signed out", || {
        note("letters") == out
    });
    eventually("the other source is handed off", || {
        handed_off(&root).len() == 1
    });
    assert_eq!(handed_off(&root), [("office".to_owned(), Value::Null)]);
    assert_eq!(row(&file, "letters")["state"]["text"], "Needs attention");
    assert_eq!(note("office"), Value::Null);
    let (code, body) = connect(&file, "another", Some("other"));
    assert_eq!(code, 400, "{body}");
    assert_eq!(
        body["error"],
        "Claude Code is signed out of the other Claude account. Sign in to it in the Claude panel first."
    );

    // Someone else is signed in there now: their mail is not Kim's.
    beside(
        &dir,
        &json!({"email": "maya@example.com", "organization": "Maya's own", "plan": "pro"}),
    );
    clock.advance(Span(1801));
    eventually("the source says who is signed in instead", || {
        note("letters")
            == "This source reads with kim@example.com, but Claude Code is signed in to maya@example.com, Maya's own there now. Sign in to kim@example.com in the Claude panel, or reconnect this source with another Claude account."
    });
    // The same run then reads the other source. Wait for it, so nothing else is under way.
    let office = ("office".to_owned(), Value::Null);
    eventually("the other source is handed off again", || {
        handed_off(&root).len() == 2
    });
    assert_eq!(handed_off(&root), [office.clone(), office.clone()]);

    // Kim signs in again, on another plan. Starting nothing used up no half hour, so Sync
    // now reads at once.
    let mut back = kim();
    back["plan"] = json!("pro");
    beside(&dir, &back);
    press_sync(&file);
    let letters = ("letters".to_owned(), json!(dir));
    assert_eq!(handed_off(&root), [office.clone(), office, letters]);
    assert_eq!(note("letters"), Value::Null);

    // The usual account is named too.
    fs::write(
        root.join("agent/fake-claude.account"),
        json!({"loggedIn": false, "authMethod": "none"}).to_string(),
    )
    .unwrap();
    clock.advance(Span(1801));
    let out = "Claude Code is signed out of sam@example.com, Cedar Ridge. Sign in to it in the Claude panel, then choose Sync now.";
    eventually("the usual account is named", || note("office") == out);
}

#[test]
fn a_source_from_before_accounts_were_stored_keeps_the_usual_one() {
    let (dir, _held) = other();
    let root = data("handoff-before");
    beside(&dir, &kim());
    let (server, clock) = handing_off(&root);
    let file = server.info().clone();
    connect(&file, "office", Some("other"));
    // As 0.5.0 wrote it.
    let saved = fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.starts_with("live-") && name.ends_with(".json")
        });
    let saved = saved.unwrap();
    let mut old: Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
    assert!(old.as_object_mut().unwrap().remove("claude").is_some());
    fs::write(&saved, old.to_string()).unwrap();
    assert_eq!(
        row(&file, "office")["howNote"],
        "Agent sign-in · your usual Claude Code account · local"
    );
    clock.advance(Span(1801));
    eventually("it is handed off", || handed_off(&root).len() == 1);
    assert_eq!(handed_off(&root), [("office".to_owned(), Value::Null)]);
}

/// The connectors of the account signed in to in `dir`: Gmail as `gmail` says, and
/// Rehearsal's plugin unless `plugin` is false.
fn reaching(dir: &Path, gmail: Value, plugin: bool) {
    let mut list = vec![];
    if let Value::Object(mut row) = gmail {
        row.insert("name".into(), json!("claude.ai Gmail"));
        row.insert("scope".into(), json!("claudeai"));
        list.push(Value::Object(row));
    }
    if plugin {
        // Its own tools come up after claude.ai's here, as they can in Claude Code.
        list.push(json!({"name": "plugin:rehearsal:rehearsal", "status": "connected", "pending_for": 1.5}));
    }
    fs::write(dir.join("fake-claude.sources"), json!(list).to_string()).unwrap();
}

#[test]
fn gmail_on_claude_ai_is_read_only_once_it_and_rehearsals_own_tools_are_connected() {
    let (dir, _held) = other();
    let root = data("handoff-gmail");
    beside(&dir, &kim());
    // Listed late and then asking for a sign-in, as claude.ai's are in a headless session.
    reaching(
        &dir,
        json!({"status": "needs-auth", "appears": 0.6, "connects": true}),
        true,
    );
    let (server, clock) = handing_off(&root);
    let file = server.info().clone();
    let tool = "mcp__claude_ai_Gmail__search_threads";
    let (code, body) = connect_tool(&file, "letters", Some("other"), tool);
    assert_eq!(code, 200, "{body}");
    clock.advance(Span(1801));
    eventually("the source is handed off", || handed_off(&root).len() == 1);
    let went = lines(root.join("fake-claude.sync"));
    assert_eq!(went[0]["said"], "/rehearsal:sync");
    assert_eq!(went[0]["config"], json!(dir));
    assert_eq!(
        went[0]["connected"],
        json!(["claude.ai Gmail", "plugin:rehearsal:rehearsal"])
    );
    let asked = lines(root.join("fake-claude.control"));
    let again: Vec<&Value> = asked
        .iter()
        .filter(|r| r["subtype"] == "mcp_reconnect")
        .collect();
    assert_eq!(
        again,
        [&json!({"subtype": "mcp_reconnect", "serverName": "claude.ai Gmail"})]
    );
    assert_eq!(row(&file, "letters")["stateNote"], Value::Null);
}

#[test]
fn gmail_not_connected_or_no_plugin_is_named_on_the_source_and_uses_up_no_half_hour() {
    let (dir, _held) = other();
    let root = data("handoff-gmail-missing");
    beside(&dir, &kim());
    reaching(&dir, json!({"status": "needs-auth"}), true);
    let (server, _clock) = handing_off(&root);
    let file = server.info().clone();
    let tool = "mcp__claude_ai_Gmail__search_threads";
    connect_tool(&file, "letters", Some("other"), tool);
    let note = || row(&file, "letters")["stateNote"].clone();

    press_sync(&file);
    assert_eq!(
        note(),
        "Gmail is not connected on claude.ai for kim@example.com. Connect it there, then choose Sync now."
    );
    // Connected there, but Rehearsal's plugin is not on that account.
    reaching(&dir, json!({"status": "connected"}), false);
    press_sync(&file);
    assert_eq!(
        note(),
        "Claude Code did not start the Rehearsal plugin for kim@example.com. Install it for that account, then choose Sync now."
    );
    assert_eq!(handed_off(&root), []);

    // No message was sent either time, so nothing was used up: Sync now reads at once.
    reaching(&dir, json!({"status": "connected"}), true);
    press_sync(&file);
    assert_eq!(
        handed_off(&root),
        [("letters".to_owned(), json!(dir.clone()))]
    );
    assert_eq!(note(), Value::Null);
}

/// Press Sync now on the page: its cookie and origin make it yours, not a program's.
fn press_sync(file: &ServerFile) {
    let headers = [
        ("Host", format!("127.0.0.1:{}", file.port)),
        ("Origin", format!("http://127.0.0.1:{}", file.port)),
        ("Cookie", format!("rehearsal-{}={}", file.port, file.token)),
        ("Content-Type", "application/json".to_owned()),
    ];
    let (code, _, body) = exchange(file.port, "POST /sync", &headers, b"{}");
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
}
