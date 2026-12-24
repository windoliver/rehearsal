//! A few rounds, read by your agent and at the terminal: `get_rounds` and `rehearsal
//! rounds` give the answer of `GET /situations/{id}/rounds`, which is Compare's
//! "A few rounds" held back by the same rules as the agent's read of a comparison.
//!
//! The world is the people pack with its invented people and fortnight, on a server in
//! this process whose clock moves only when told. Maya's reply is assumed, so no run calls
//! a model. Where a test needs a person who spoke, it writes the row a voice leaves, and
//! no model is called either.

#[path = "../../server/tests/support/mod.rs"]
mod support;
mod utc;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kernel::api::{Cursor, LogId, Row, Store};
use kernel::nouns::{SourceId, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::Clock;
use serde_json::{Value, json};
use server::ServerFile;
use store::Db;
use support::*;
use utc::in_utc;

/// Every source stays on this machine.
const LOCAL: &str = "[endpoints]\ndefault = \"local\"\nwork = \"local\"\n";
/// Every source may leave it: a label only, no model is called.
const HOSTED: &str = "[endpoints]\ndefault = \"main\"\nwork = \"main\"\n";

fn pack() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// A data folder with the people pack, its people and its fortnight, its mail read to
/// `read_to` so nothing syncs first, and `settings`.
fn people_folder(name: &str, settings: &str, read_to: Time) -> PathBuf {
    let root = folder(name);
    copy_dir(&pack(), &root.join("packs/people"));
    fs::write(root.join("settings.toml"), settings).unwrap();
    let db = Db::open(&root).unwrap();
    let packs = server::wire::packs(&root).expect("the people pack loads");
    let at = t("2026-03-01T00:00:00Z");
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack(), &[]).unwrap()).unwrap();
    for entity in fixtures.world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    let mut by_time: BTreeMap<Time, Vec<Row>> = BTreeMap::new();
    for e in fixtures.events.iter().filter(|e| e.recorded_at <= read_to) {
        by_time
            .entry(e.recorded_at)
            .or_default()
            .push(Row::Event(e.clone()));
    }
    for (at, rows) in by_time {
        db.append(LogId::Observed, at, &rows, None).unwrap();
    }
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: read_to.to_string(),
        watermark: read_to,
    };
    db.append(LogId::Observed, read_to, &[], Some(&cursor))
        .unwrap();
    let ingest::job::Claim::Taken(lease) =
        ingest::job::claim(&db, &SourceId::new("mail"), read_to).unwrap()
    else {
        panic!("no other sync runs");
    };
    ingest::job::finish(&db, lease, Ok(()), read_to).unwrap();
    root
}

fn ask(file: &ServerFile, method: &str, path: &str, body: Value) -> Value {
    let (code, reply) = send_json(file, method, path, &body);
    assert_eq!(code, 200, "{method} {path} {body} → {reply}");
    reply
}

/// A situation from your own words about `about`. Its choices are played after.
fn describe(file: &ServerFile, text: &str, about: &str) -> String {
    let body = json!({"text": text, "about": about, "wait_ms": 0});
    let reply = ask(file, "POST", "/recommend", body);
    reply["described"].as_str().unwrap().to_owned()
}

/// Compare's view once the comparison is done. Reading it while your own guess is owed
/// shows no share, so it does not close the question.
fn done(file: &ServerFile, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(600);
    loop {
        let view = ask(file, "GET", &format!("/view/compare/{id}"), Value::Null);
        if view["progress"]["state"] == "done" {
            return view;
        }
        assert!(Instant::now() < deadline, "its runs never ended: {view}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// What Compare's "A few rounds" reads.
fn screen(file: &ServerFile, id: &str) -> Value {
    ask(
        file,
        "GET",
        &format!("/view/compare/{id}/rounds"),
        Value::Null,
    )
}

/// One request to `rehearsal mcp`, as an agent sends it.
fn rpc(root: &Path, request: Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(
        input,
        r#"{{"jsonrpc":"2.0","method":"initialize","params":{{"protocolVersion":"2025-06-18"}},"id":1}}"#
    )
    .unwrap();
    writeln!(input, "{request}").unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let lines: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    lines[1]["result"].clone()
}

fn call(root: &Path, name: &str, args: Value) -> Value {
    rpc(
        root,
        json!({"jsonrpc":"2.0","id":"second","method":"tools/call","params":{"name":name,"arguments":args}}),
    )
}

/// What a tool gave, checked to say the same in its text and its structured content.
fn both(out: Value) -> Value {
    assert_ne!(out["isError"], true, "{out}");
    let v = &out["structuredContent"];
    let text = out["content"][0]["text"].as_str().unwrap();
    match v["link"].as_str() {
        Some(link) if v.as_object().unwrap().len() == 1 => assert_eq!(text, link),
        _ => assert_eq!(&serde_json::from_str::<Value>(text).unwrap(), v),
    }
    v.clone()
}

/// `rehearsal <args>` on this folder: whether it succeeded, and what it printed.
fn cli(root: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn ok(root: &Path, args: &[&str]) -> String {
    let (ok, text) = cli(root, args);
    assert!(ok, "rehearsal {args:?}: {text}");
    text
}

/// The route for the terminal and the agent, `rehearsal rounds --json` and `get_rounds`
/// give the same answer. Returns it.
fn same_three(root: &Path, file: &ServerFile, id: &str) -> Value {
    let door = ask(
        file,
        "GET",
        &format!("/situations/{id}/rounds"),
        Value::Null,
    );
    let printed: Value = serde_json::from_str(&ok(root, &["rounds", id, "--json"])).unwrap();
    assert_eq!(printed, door);
    let tool = in_utc(&both(call(root, "get_rounds", json!({"situation": id}))));
    if door["local_only"] == true {
        assert_eq!(tool, json!({"link": door["link"]}), "{door}");
    } else {
        assert_eq!(tool, door);
    }
    door
}

/// "4 of 40 runs", as Compare and the terminal count a share.
fn of(share: &Value, runs: &Value) -> String {
    let runs = runs.as_u64().unwrap();
    let k = (share.as_f64().unwrap() * runs as f64).round();
    format!("{k} of {runs} runs")
}

/// Your own guess comes first at every door. Then the route, the terminal command and the
/// agent's tool give Compare's rounds unchanged, and the terminal prints each move, what
/// came back by the next round, and each next move from there. Reading changes nothing.
#[test]
fn the_tool_the_terminal_and_the_route_give_compares_rounds() {
    let clock = clock();
    let root = people_folder("rounds-same", HOSTED, clock.now());
    let running = start(options(&root, &clock).routes(cli::modules::routes()));
    let file = running.info().clone();

    // The tool reads one situation, and only an unrestricted door offers it.
    let tools = rpc(
        &root,
        json!({"jsonrpc":"2.0","id":"second","method":"tools/list"}),
    );
    let tool = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "get_rounds")
        .unwrap_or_else(|| panic!("no get_rounds: {tools}"))
        .clone();
    assert_eq!(
        tool["inputSchema"]["required"],
        json!(["situation"]),
        "{tool}"
    );

    // #257: with your own guesses on, the rounds wait for yours, at every door.
    ask(&file, "POST", "/ledger/guesses", json!({"on": true}));
    let id = describe(&file, "Maya asked me to move our Thursday call", "maya");
    done(&file, &id);
    let held = screen(&file, &id);
    assert!(
        held["withheld"]
            .as_str()
            .is_some_and(|w| w.contains("guess")),
        "{held}"
    );
    assert_eq!(same_three(&root, &file, &id), held);
    let text = ok(&root, &["rounds", &id]);
    assert!(text.contains("guess"), "{text}");
    assert!(!text.contains("maya"), "{text}");

    ask(
        &file,
        "POST",
        &format!("/situations/{id}/guess"),
        json!({"answer": "skip"}),
    );
    let shown = screen(&file, &id);
    let rounds = &shown["rounds"];
    assert!(rounds.is_object(), "{shown}");
    assert_eq!(same_three(&root, &file, &id), shown);

    // What the rounds hold: Maya acts in the runs, and each move counts every run.
    let maya = rounds["players"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["entity"] == "maya")
        .unwrap_or_else(|| panic!("Maya is not involved: {rounds}"));
    assert_eq!(maya["did"][0]["event"], "people/replied", "{maya}");
    let moves = rounds["moves"].as_array().unwrap();
    assert!(moves.len() >= 2, "{rounds}");
    let total: u64 = moves.iter().map(|m| m["runs"].as_u64().unwrap()).sum();

    // The terminal prints the same tree in lines.
    let text = ok(&root, &["rounds", &id]);
    assert!(text.contains("Who is involved"), "{text}");
    let did = &maya["did"][0];
    assert!(
        text.contains(&format!(
            "maya · people/replied in {} of {total} runs",
            did["runs"]
        )),
        "{text}"
    );
    let silent = moves
        .iter()
        .flat_map(|m| {
            let runs = m["runs"].clone();
            m["responses"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |r| (r.clone(), runs.clone()))
        })
        .find(|(r, _)| r["step"].is_null() && !r["next"].as_array().unwrap().is_empty())
        .unwrap_or_else(|| panic!("no move waits on a silence: {rounds}"));
    let (silent, runs) = silent;
    assert!(
        text.contains(&format!(
            "Nothing back yet · {}",
            of(&silent["share"], &runs)
        )),
        "{text}"
    );
    let percent = |v: &Value| format!("{}%", (v.as_f64().unwrap() * 1000.0).round() / 10.0);
    assert!(
        text.contains(&format!(
            "Wait · {} reach the goal",
            percent(&silent["wait"])
        )),
        "{text}"
    );
    let day = moves
        .iter()
        .find(|m| m["responses"].as_array().unwrap().contains(&silent))
        .map(|m| m["next_at"].as_str().unwrap()[..10].to_owned())
        .unwrap();
    for next in silent["next"].as_array().unwrap() {
        let line = format!(
            "{} on {day} · {} reach the goal",
            next["choice"].as_str().unwrap(),
            percent(&next["reached"])
        );
        assert!(text.contains(&line), "{line}: {text}");
    }
    for m in moves {
        assert!(text.contains(m["choice"].as_str().unwrap()), "{text}");
    }
    assert!(text.contains("not a chance"), "{text}");
    assert!(text.contains("no one a payoff"), "{text}");

    // Reading took, dismissed and recorded nothing.
    let view = done(&file, &id);
    assert_eq!(view["open"], true, "{view}");
    assert!(view["taken"].is_null(), "{view}");

    // An unknown situation is refused at each door, and says so.
    let (code, unknown) = send_json(&file, "GET", "/situations/nope/rounds", &Value::Null);
    assert_eq!(code, 404, "{unknown}");
    let (fine, text) = cli(&root, &["rounds", "nope"]);
    assert!(!fine, "{text}");
    assert!(text.contains("nope"), "{text}");
    let refused = call(&root, "get_rounds", json!({"situation": "nope"}));
    assert_eq!(refused["isError"], true, "{refused}");
    let (_, usage) = cli(&root, &["rounds"]);
    assert!(
        usage.contains("usage: rehearsal rounds <situation>"),
        "{usage}"
    );
    running.stop();
}

/// One run in which `who` spoke through a model, as a voice keeps it. No model is called.
fn spoke(root: &Path, job: &str, who: &str) {
    let said = json!([{"entity": who, "trigger": "people/message_sent",
        "at": "2026-12-01T09:00:00Z", "does": "people/replied",
        "event_at": "2026-12-01T10:00:00Z", "key": "invented", "prompt": "voice@1",
        "model": "invented", "cached": true, "cites": []}]);
    let db = Db::open(root).unwrap();
    let changed = db
        .write_sql(|c| {
            c.execute(
                "UPDATE advisor_runs SET said = ?2 WHERE job = ?1
                 AND seed = (SELECT min(seed) FROM advisor_runs WHERE job = ?1)",
                (job, said.to_string()),
            )
        })
        .unwrap();
    assert_eq!(changed, 1);
}

/// Why decision `id` has no pick, in a list of cards.
fn reason(cards: &Value, id: &str) -> String {
    let card = cards.as_array().unwrap().iter().find(|c| c["id"] == id);
    let card = card.unwrap_or_else(|| panic!("no {id}: {cards}"));
    card["verdict"]["why"].as_str().unwrap().to_owned()
}

/// No one has spoken in the runs, and a person may under the set-up of a question that is
/// not the lead's.
fn may_speak_elsewhere(root: &Path, job: &str) {
    let db = Db::open(root).unwrap();
    let changed = db
        .write_sql(|c| {
            c.execute("UPDATE advisor_runs SET said = '[]' WHERE job = ?1", [job])?;
            c.execute(
                "UPDATE advisor_run_sets SET plan = json_set(plan, '$.also', json_array(json_set(
                     json_extract(plan, '$.frame.setup'), '$.behaviours[0].form', 'voice')))
                 WHERE job = ?1 AND json_type(plan, '$.frame.setup.behaviours[0].form') = 'text'",
                [job],
            )
        })
        .unwrap();
    assert_eq!(changed, 1);
}

/// Put `name` on the card of `who`: a new version of it, which is where a reviewed name is
/// kept.
fn named(root: &Path, who: &str, name: &str) {
    let db = Db::open(root).unwrap();
    let schema = server::wire::world(&db).unwrap().schema;
    // Everyone has a saved card once the app reads them.
    intake::Intake::open(&db, schema, t("2026-03-01T00:00:00Z")).unwrap();
    let changed = db
        .write_sql(|c| {
            c.execute(
                "INSERT INTO intake_versions (object, file, body, recorded_at)
                 SELECT object, file, json_set(body, '$.name', ?2), recorded_at
                 FROM intake_versions WHERE object = 'entity:' || ?1
                 ORDER BY seq DESC LIMIT 1",
                (who, name),
            )
        })
        .unwrap();
    assert_eq!(changed, 1, "{who} has a card");
}

/// Where what is known about a person may only reach a local model, and a person in the
/// runs spoke through one, the terminal and the agent get the decision's address and
/// nothing else, not even why the screen holds the rounds back. With no source kept here,
/// they hold back as the screen does.
#[test]
fn where_a_person_spoke_through_a_local_model_only_the_address_leaves() {
    let clock = clock();
    let root = people_folder("rounds-local", LOCAL, clock.now());
    let running = start(options(&root, &clock).routes(cli::modules::routes()));
    let file = running.info().clone();
    let id = describe(&file, "Maya asked me to move our Thursday call", "maya");
    let view = done(&file, &id);
    let job = view["job"].as_str().unwrap().to_owned();

    // No one speaks in these runs: the door gives what the screen does, as the agent's
    // read of the comparison does.
    let shown = screen(&file, &id);
    assert!(shown["rounds"].is_object(), "{shown}");
    assert_eq!(same_three(&root, &file, &id), shown);

    spoke(&root, &job, "maya");
    named(&root, "maya", "Maya Haddad");
    let held = screen(&file, &id);
    let why = held["withheld"]
        .as_str()
        .unwrap_or_else(|| panic!("{held}"));
    assert!(
        why.starts_with("Maya Haddad · "),
        "the screen says why, with the name on her card (issue 329): {held}"
    );
    // The list of what is missing names the subject, but its reason can be about a second
    // speaker, whom it does not check for being kept here. So the reason has the identifier.
    let list = ask(&file, "GET", &format!("/missing/{id}"), Value::Null);
    let waiting = &list["decisions"][0]["waiting"];
    assert!(
        waiting.as_str().is_some_and(|w| w.starts_with("maya · ")),
        "{list}"
    );
    let address = format!("http://127.0.0.1:{}/s/{id}", file.port);
    let door = same_three(&root, &file, &id);
    assert_eq!(door, json!({"local_only": true, "link": address}));
    let text = ok(&root, &["rounds", &id]);
    assert!(text.contains(&address), "{text}");
    assert!(!text.contains("maya"), "{text}");
    // Today says who by the name on the card. The agent's list of decisions only counts it.
    let today = ask(&file, "GET", "/view/today", Value::Null);
    let why = reason(&today["cards"], &id);
    assert!(why.starts_with("Maya Haddad · "), "{why}");
    let listed = both(call(&root, "list_situations", json!({})));
    assert_eq!(listed["situations"], json!([]), "{listed}");
    assert!(
        !listed.to_string().to_lowercase().contains("maya"),
        "{listed}"
    );

    // With no source kept here the list has it, and says who by the identifier.
    fs::write(root.join("settings.toml"), HOSTED).unwrap();
    assert_eq!(same_three(&root, &file, &id), held);
    let listed = both(call(&root, "list_situations", json!({})));
    let why = reason(&listed["situations"], &id);
    assert!(why.starts_with("maya · "), "{why}");

    // One who has not spoken yet, and may only under the set-up of a question other than
    // the lead's, is kept here too.
    fs::write(root.join("settings.toml"), LOCAL).unwrap();
    may_speak_elsewhere(&root, &job);
    assert_eq!(
        screen(&file, &id)["withheld"],
        held["withheld"],
        "the screen still says why"
    );
    assert_eq!(same_three(&root, &file, &id), door);
    running.stop();
}
