//! What a decision is missing, read by your agent, at the terminal and over a route, and a
//! hand-in that names one of its entries (issue #300). One invented world, the field
//! example, on a server in this process whose clock moves only when told: a situation's
//! seed, its runs and its list are the same each time. No run calls a model and no record
//! is real.

mod lookup;
#[path = "../../server/tests/support/mod.rs"]
mod support;
mod utc;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernel::schema::load_pack;
use schedule::{Clock, ManualClock};
use serde_json::{Value, json};
use server::ServerFile;
use store::Db;
use support::*;
use utc::in_utc;

/// Every source an entity has stays on this machine.
const LOCAL: &str = "[endpoints]\ndefault = \"local\"\nwork = \"local\"\n";
/// Every source may leave it: a label only, no model is called.
const HOSTED: &str = "[endpoints]\ndefault = \"main\"\nwork = \"main\"\n";

/// At the low end of the estimate's range another choice leads (issue #202).
const UPLOAD: &str = "When should the survey upload start?";

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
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

fn ask(file: &ServerFile, method: &str, path: &str, body: Value) -> Value {
    let (code, reply) = send_json(file, method, path, &body);
    assert_eq!(code, 200, "{method} {path} {body} → {reply}");
    reply
}

/// The field example's invented world, confirmed as `./start field` does, on a server
/// that serves every route the binary does.
fn field(name: &str, settings: &str, clock: &Arc<ManualClock>) -> (server::Running, PathBuf) {
    let root = folder(name);
    copy_dir(
        &repo("integrations/examples/fieldsite"),
        &root.join("packs/fieldsite"),
    );
    fs::write(root.join("settings.toml"), settings).unwrap();
    let pack = load_pack(&repo("integrations/examples/fieldsite"), &[]).unwrap();
    let db = Db::open(&root).unwrap();
    for kind in pack.schema.kinds.values() {
        db.put_kind(kind, t("2026-03-01T00:00:00Z")).unwrap();
    }
    drop(db);
    let running = start(options(&root, clock).routes(cli::modules::routes()));
    let world = fs::read_to_string(repo("integrations/examples/fieldsite-world.json")).unwrap();
    let world: Value = serde_json::from_str(&world).unwrap();
    ask(
        running.info(),
        "POST",
        "/intake",
        json!({"action": "import", "world": world, "apply": true}),
    );
    (running, root)
}

/// A new question about `about`. Its comparison is planned at once and runs after.
fn raise(file: &ServerFile, about: &str, text: &str) -> String {
    let body = json!({"text": text, "about": about, "wait_ms": 0});
    let reply = ask(file, "POST", "/recommend", body);
    reply["described"].as_str().unwrap().to_owned()
}

/// Wait up to ten minutes, on a shared machine, until `ready` holds of what `read` gives.
fn until(what: &str, mut read: impl FnMut() -> Value, ready: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(600);
    loop {
        let v = read();
        if ready(&v) {
            return v;
        }
        assert!(Instant::now() < deadline, "{what} never came: {v}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Compare's view of situation `id`, once its comparison is done and its list is built.
fn compared(file: &ServerFile, id: &str, after: Option<&str>) -> Value {
    until(
        "the comparison",
        || ask(file, "GET", &format!("/view/compare/{id}"), Value::Null),
        |v| {
            v["progress"]["state"] == "done"
                && v["missing"]["entries"].is_array()
                && after.is_none_or(|job| v["job"] != job)
        },
    )
}

fn entries(view: &Value) -> &Vec<Value> {
    view["missing"]["entries"].as_array().unwrap()
}

/// The decision `id` in a read of the list.
fn decision<'v>(read: &'v Value, id: &str) -> &'v Value {
    read["decisions"]
        .as_array()
        .unwrap_or_else(|| panic!("no decisions: {read}"))
        .iter()
        .find(|d| d["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not in {read}"))
}

/// The entry `entry` of decision `id`, as the route gives it, or null while the decision
/// lists nothing, as during a comparison.
fn found(file: &ServerFile, id: &str, entry: &str) -> Value {
    let read = ask(file, "GET", &format!("/missing/{id}"), Value::Null);
    decision(&read, id)["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == entry)
        .cloned()
        .unwrap_or(Value::Null)
}

/// The entry `entry` of decision `id`, as the route gives it.
fn listed(file: &ServerFile, id: &str, entry: &str) -> Value {
    let e = found(file, id, entry);
    assert!(e.is_object(), "{entry} is not listed in {id}");
    e
}

/// One request to `rehearsal mcp`, as an agent sends it, with `env` set for the door.
fn rpc(root: &Path, request: Value, env: &[(&str, &str)]) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .arg("mcp")
        .envs(env.iter().copied())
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
        &[],
    )
}

/// What a tool gave, checked to say the same in its text and its structured content.
fn both(out: Value) -> Value {
    assert_ne!(out["isError"], true, "{out}");
    let v = &out["structuredContent"];
    let text = out["content"][0]["text"].as_str().unwrap();
    assert_eq!(&serde_json::from_str::<Value>(text).unwrap(), v);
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

/// Point 1: the route, the terminal command and the agent tool give the same answer, for
/// every open decision and for one.
fn same_three(root: &Path, file: &ServerFile, id: &str) -> Value {
    let every = ask(file, "GET", "/missing", Value::Null);
    let one = ask(file, "GET", &format!("/missing/{id}"), Value::Null);
    assert_eq!(one["decisions"].as_array().unwrap().len(), 1, "{one}");
    assert_eq!(decision(&one, id), decision(&every, id));
    let json = |args: &[&str]| -> Value { serde_json::from_str(&ok(root, args)).unwrap() };
    assert_eq!(json(&["missing", "--json"]), every);
    assert_eq!(json(&["missing", id, "--json"]), one);
    let told = |args| in_utc(&both(call(root, "list_missing", args)));
    assert_eq!(told(json!({})), every);
    assert_eq!(told(json!({"situation": id})), one);
    every
}

/// How many records the folder holds.
fn records(root: &Path) -> i64 {
    Db::open(root)
        .unwrap()
        .read_sql(|c| c.query_row("SELECT count(*) FROM observed", [], |r| r.get(0)))
        .unwrap()
}

/// The seed a run set was planned on.
fn seed(root: &Path, job: &str) -> i64 {
    Db::open(root)
        .unwrap()
        .read_sql(|c| {
            c.query_row(
                "SELECT json_extract(plan, '$.frame.seed') FROM advisor_run_sets WHERE job = ?1",
                [job],
                |r| r.get(0),
            )
        })
        .unwrap()
}

/// A choice by the name Compare gives it.
fn named(view: &Value, choice: &str) -> String {
    let c = view["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["choice"] == choice)
        .unwrap_or_else(|| panic!("{choice} is not a choice: {}", view["choices"]));
    c["said"]
        .as_str()
        .or(c["about"].as_str())
        .unwrap()
        .to_owned()
}

/// A page of one field-log record, handed in for `entry`.
fn page(entry: &str, native: &str, line: &str) -> Value {
    json!({"source": "field-log", "entry": entry, "records": [{
        "type": "document", "native_id": native, "source_ts": "2026-11-30T10:00:00Z",
        "title": "Upload log", "body_text": line}]})
}

/// A scope the agent may hand field-log records in to, as `rehearsal scope` sets it.
fn field_log(root: &Path) {
    ok(root, &["set", "handoff.unattended", "on"]);
    ok(root, &["scope", "add", "field-log"]);
    ok(root, &["scope", "allow", "field-log", "all"]);
}

/// Points 1, 6, 7 and 8: the read answers the same through the tool, the terminal and the
/// route. What is kept on this machine is counted there, with the screen's address, and
/// Compare shows it all. A restricted hand-off is not offered the read, and reading takes,
/// dismisses and confirms nothing.
#[test]
fn the_tool_the_terminal_and_the_route_give_the_same_list() {
    let clock = clock();
    let (running, root) = field("missing-read", LOCAL, &clock);
    let file = running.info().clone();
    let id = raise(&file, "cedar-ridge", UPLOAD);
    let view = compared(&file, &id, None);
    let shown: Vec<&Value> = entries(&view).iter().map(|e| &e["id"]).collect();
    assert!(!shown.is_empty(), "{view}");

    // Every source of the field example stays here: the screen shows each entry, the
    // terminal and the agent count them and give the screen's address.
    let every = same_three(&root, &file, &id);
    let held = decision(&every, &id);
    assert_eq!(held["entries"], json!([]), "{held}");
    assert_eq!(held["withheld"], shown.len(), "{held}");
    let address = format!("http://127.0.0.1:{}/s/{id}", file.port);
    assert_eq!(held["address"], address.as_str(), "{held}");

    fs::write(root.join("settings.toml"), HOSTED).unwrap();
    let every = same_three(&root, &file, &id);
    let open = decision(&every, &id);
    assert_eq!(open["withheld"], 0, "{open}");
    let read: Vec<&Value> = open["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["id"])
        .collect();
    assert_eq!(read, shown);
    let first = &open["entries"][0];
    assert_eq!(first["name"], "Hours per upload", "{first}");
    assert_eq!(first["entityName"], "Cedar Ridge", "{first}");
    assert_eq!(first["effect"], "changes", "{first}");
    assert!(first.get("handed").is_none(), "{first}");
    let text = ok(&root, &["missing", &id]);
    assert!(text.contains("Hours per upload"), "{text}");

    // Point 8: nothing was taken, dismissed or confirmed by reading.
    let after = ask(&file, "GET", &format!("/view/compare/{id}"), Value::Null);
    assert_eq!(after["open"], true, "{after}");
    assert!(after["taken"].is_null(), "{after}");
    assert_eq!(after["job"], view["job"]);

    // Point 6: a restricted hand-off offers no read, and no entry on its one tool.
    let source = [("REHEARSAL_HANDOFF_SOURCE", "field-log")];
    let tools = rpc(
        &root,
        json!({"jsonrpc":"2.0","id":"second","method":"tools/list"}),
        &source,
    );
    let tools = tools["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["get_scope", "ingest_records"], "{tools:?}");
    let records = &tools[1]["inputSchema"]["properties"];
    assert!(records.get("entry").is_none(), "{records}");
    let unrestricted = rpc(
        &root,
        json!({"jsonrpc":"2.0","id":"second","method":"tools/list"}),
        &[],
    );
    let tool = |name: &str| {
        unrestricted["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .clone()
    };
    assert!(tool("list_missing")["inputSchema"]["properties"]["situation"].is_object());
    for name in ["ingest_records", "ingest_file", "draft_things"] {
        assert!(
            tool(name)["inputSchema"]["properties"]["entry"].is_object(),
            "{name}"
        );
    }
    running.stop();
}

/// Points 2 to 5 and 9: a hand-in that names an unknown entry is refused and stores
/// nothing. One that names an entry is stored as any other, confirms nothing, and moves
/// the entry to "waiting for your review" with its count and source. Once the estimate is
/// corrected, the comparison runs again on the same seed by itself, and the entry says in
/// words that the lead moved, on Compare and in the read.
#[test]
fn a_hand_in_for_an_entry_waits_for_review_and_then_says_the_lead_moved() {
    let clock = clock();
    let (running, root) = field("missing-moved", HOSTED, &clock);
    let file = running.info().clone();
    let id = raise(&file, "cedar-ridge", UPLOAD);
    let view = compared(&file, &id, None);
    let entry = entries(&view)[0].clone();
    assert_eq!(entry["effect"], "changes", "{entry}");
    let flip = entry["ends"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["flips"] == true)
        .unwrap()
        .clone();
    let entry = entry["id"].as_str().unwrap().to_owned();
    let job = view["job"].as_str().unwrap().to_owned();
    let leader = view["shown"]["leader"].as_str().unwrap().to_owned();
    field_log(&root);

    // Point 2: an unknown entry refuses the call, and nothing is stored.
    let before = records(&root);
    let unknown = "miss-000000000000";
    let line = format!("Cedar Ridge: {} hours per upload", flip["value"]);
    let refused = call(&root, "ingest_records", page(unknown, "log-1", &line));
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(refused.to_string().contains(unknown), "{refused}");
    let note = json!({"text": "An invented upload note.", "entry": unknown});
    assert_eq!(call(&root, "ingest_file", note)["isError"], true);
    let things = json!({"entry": unknown, "things": [{"kind": "fieldsite/station",
        "name": "Pine Hollow", "summary": "Pine Hollow", "records": []}]});
    assert_eq!(call(&root, "draft_things", things)["isError"], true);
    assert_eq!(records(&root), before);
    let inbox = ask(&file, "GET", "/inbox", Value::Null);
    assert_eq!(inbox["items"], json!([]), "{inbox}");

    // Points 2 to 4: stored as any hand-in, the receipt repeats the entry, and the entry
    // waits for your review with how many records came and from where.
    let card = ask(&file, "GET", "/view/entity/cedar-ridge", Value::Null);
    let receipt = both(call(&root, "ingest_records", page(&entry, "log-1", &line)));
    assert_eq!(receipt["entry"], entry.as_str(), "{receipt}");
    assert_eq!(receipt["counts"]["added"], 1, "{receipt}");
    assert_eq!(records(&root), before + 1);
    let now = listed(&file, &id, &entry);
    assert_eq!(
        now["handed"],
        json!({"records": 1, "files": 0, "sources": ["field-log"], "state": "waiting"}),
        "{now}"
    );
    // Point 3: naming an entry confirms nothing and changes no card.
    assert_eq!(now["state"], "open", "{now}");
    let unchanged = ask(&file, "GET", "/view/entity/cedar-ridge", Value::Null);
    for part in ["estimate", "statements", "links"] {
        assert_eq!(
            unchanged["overview"][part], card["overview"][part],
            "{part}"
        );
    }
    // The record is an update on Today and on the card, for you to review.
    assert_eq!(unchanged["overview"]["update"]["reason"], "New measurement");
    // Compare shows the same on the entry.
    let screen = ask(&file, "GET", &format!("/view/compare/{id}"), Value::Null);
    let on = entries(&screen).iter().find(|e| e["id"] == entry.as_str());
    assert_eq!(on.unwrap()["handed"], now["handed"], "{screen}");
    assert_eq!(
        screen["job"],
        job.as_str(),
        "nothing runs before your review"
    );

    // Point 5: you correct the estimate to what the record says. The comparison runs
    // again by itself, on the same seed.
    clock.advance(kernel::nouns::Span(3_600));
    let was = card["overview"]["estimate"].clone();
    let mut range = was.clone();
    let value = flip["value"].as_f64().unwrap();
    range["best"] = json!(value);
    range["low"] = json!(value - 0.5);
    range["high"] = json!(value + 0.5);
    ask(
        &file,
        "POST",
        "/intake",
        json!({"action": "estimate", "entity": "cedar-ridge", "previous": was, "range": range}),
    );
    let done = until(
        "the comparison after your review",
        || found(&file, &id, &entry),
        |e| e["handed"]["state"] == "compared",
    );
    let again = compared(&file, &id, Some(&job));
    let next = again["job"].as_str().unwrap();
    assert_eq!(seed(&root, next), seed(&root, &job), "the same seed");
    let moved = again["shown"]["leader"].as_str().unwrap();
    assert_ne!(moved, leader, "{again}");
    assert_eq!(moved, flip["leader"], "{again}");
    let words = format!(
        "The lead moved from \u{201c}{}\u{201d} to \u{201c}{}\u{201d}.",
        named(&view, &leader),
        named(&again, moved)
    );
    assert_eq!(done["handed"]["words"], words.as_str(), "{done}");
    assert_eq!(done["handed"]["records"], 1, "{done}");
    let screen = entries(&again)
        .iter()
        .find(|e| e["id"] == entry.as_str())
        .unwrap_or_else(|| panic!("{entry} is not on Compare: {}", again["missing"]));
    assert_eq!(screen["handed"], done["handed"]);
    running.stop();
}

/// Point 5, the other way: you look at the update the record brought and leave the card
/// as it is. The comparison runs again on the same seed and says the lead is unchanged.
#[test]
fn an_update_you_ignore_leaves_the_lead_unchanged_on_the_same_seed() {
    let clock = clock();
    let (running, root) = field("missing-unchanged", HOSTED, &clock);
    let file = running.info().clone();
    let id = raise(&file, "cedar-ridge", UPLOAD);
    let view = compared(&file, &id, None);
    let entry = entries(&view)[0]["id"].as_str().unwrap().to_owned();
    let job = view["job"].as_str().unwrap().to_owned();
    let leader = view["shown"]["leader"].as_str().unwrap().to_owned();
    field_log(&root);
    let page = page(&entry, "log-2", "Cedar Ridge: 4 hours per upload");
    both(call(&root, "ingest_records", page));
    assert_eq!(listed(&file, &id, &entry)["handed"]["state"], "waiting");

    // Today's update from that record, which you mark seen.
    let today = ask(&file, "GET", "/view/today", Value::Null);
    let update = today["updates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["entity"] == "cedar-ridge" && u["reason"] == "New measurement")
        .unwrap_or_else(|| panic!("no update: {}", today["updates"]))
        .clone();
    clock.advance(kernel::nouns::Span(3_600));
    ask(&file, "POST", "/decision/seen", json!([update["token"]]));
    let done = until(
        "the comparison after your review",
        || found(&file, &id, &entry),
        |e| e["handed"]["state"] == "compared",
    );
    let again = compared(&file, &id, Some(&job));
    let next = again["job"].as_str().unwrap();
    assert_eq!(seed(&root, next), seed(&root, &job), "the same seed");
    assert_eq!(again["shown"]["leader"], leader.as_str(), "{again}");
    let words = format!(
        "The lead is unchanged: \u{201c}{}\u{201d} still leads.",
        named(&view, &leader)
    );
    assert_eq!(done["handed"]["words"], words.as_str(), "{done}");
    running.stop();
}

/// Source `source` in scope, read up to `days` before now, as a connector's cursor saves it.
fn lagging(root: &Path, clock: &Arc<ManualClock>, source: &str, days: i64) {
    ok(root, &["scope", "add", source]);
    ok(root, &["scope", "allow", source, "all"]);
    let now = clock.now().0;
    let read = now - days * 86_400;
    Db::open(root)
        .unwrap()
        .write_sql(|tx| {
            tx.execute(
                "INSERT INTO cursors (source, position, watermark, recorded_at) VALUES (?1, ?2, ?3, ?4)",
                store::rusqlite::params![source, read.to_string(), read, now],
            )
        })
        .unwrap();
}

/// What the agent would hand in after a helper looked entry `e` up: invented field-log
/// lines, dated inside the entry's window. No connector is read.
fn looked_up(e: &Value) -> (&'static str, Value) {
    let id = e["id"].as_str().unwrap();
    let page = match e["kind"].as_str() {
        Some("input") => page(id, "lookup-1", "Cedar Ridge: 5 hours per upload"),
        Some("source") => page(id, "lookup-2", "Cedar Ridge relay up; upload finished."),
        _ => panic!("no stored reply for {e}"),
    };
    let at = page["records"][0]["source_ts"].as_str().unwrap();
    let (from, to) = (e["from"].as_str().unwrap(), e["to"].as_str().unwrap());
    assert!(from <= at && at <= to, "{at} is outside {from} to {to}");
    ("ingest_records", page)
}

/// Issue 301, points 2 to 5 and 9: the checkout skill's steps for what a decision is
/// missing, driven through the tools in the order its section names them. Each entry the
/// read gives to look for is handed in once, by name, from a stored reply. One the person
/// declined is skipped, and a hand-in for it is refused. Then every entry is handed in or
/// skipped, and nothing is confirmed, run or taken.
#[test]
fn the_skill_steps_hand_each_entry_in_by_name_or_skip_it_and_confirm_nothing() {
    let clock = clock();
    let (running, root) = field("missing-skill", HOSTED, &clock);
    let file = running.info().clone();
    field_log(&root);
    lagging(&root, &clock, "field-log", 20);
    lagging(&root, &clock, "survey-notes", 30);
    let id = raise(&file, "cedar-ridge", UPLOAD);
    let view = compared(&file, &id, None);
    let job = view["job"].as_str().unwrap().to_owned();
    // The person said on Compare not to look for one entry.
    let skipped = entries(&view)
        .iter()
        .find(|e| e["source"] == "survey-notes")
        .unwrap_or_else(|| panic!("no entry for survey-notes: {}", view["missing"]))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/decision/{id}/missing/{skipped}");
    ask(&file, "POST", &path, json!({"state": "declined"}));
    let card = ask(&file, "GET", "/view/entity/cedar-ridge", Value::Null);
    let drafts = both(call(&root, "list_drafts", json!({})));

    // The tools the section names, in its order.
    let offered = rpc(
        &root,
        json!({"jsonrpc":"2.0","id":"second","method":"tools/list"}),
        &[],
    );
    let offered: Vec<&str> = offered["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    let order: Vec<String> = lookup::steps()
        .iter()
        .flat_map(|s| lookup::named(s))
        .filter(|n| offered.contains(&n.as_str()))
        .collect();

    let mut read: Option<Value> = None;
    let mut planned: Vec<Value> = Vec::new();
    let mut receipts: Vec<Value> = Vec::new();
    for tool in &order {
        match tool.as_str() {
            "list_missing" => {
                let every = both(call(&root, "list_missing", json!({"situation": id})));
                let now = decision(&every, &id).clone();
                if read.is_none() {
                    // Step 2: an open entry that can change the lead or was not tested, with
                    // no hand-in waiting. Step 3 shows each with its source and dates.
                    planned = now["entries"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|e| {
                            e["state"] == "open"
                                && (e["effect"] == "changes" || e["effect"] == "untested")
                                && e["handed"]["state"] != "waiting"
                        })
                        .cloned()
                        .collect();
                    for e in &planned {
                        for part in ["entityName", "settle", "from", "to"] {
                            assert!(e[part].is_string(), "{part}: {e}");
                        }
                    }
                }
                read = Some(now);
            }
            "ingest_records" | "ingest_file" | "draft_things" => {
                assert!(
                    read.is_some(),
                    "the section names {tool} before it reads the list"
                );
                for e in &planned {
                    let (way, args) = looked_up(e);
                    if way != tool {
                        continue;
                    }
                    let receipt = both(call(&root, tool, args));
                    assert_eq!(receipt["entry"], e["id"], "{receipt}");
                    assert_eq!(receipt["counts"]["added"], 1, "{receipt}");
                    receipts.push(receipt);
                }
            }
            other => panic!("the section names {other}, which this test does not drive"),
        }
    }
    assert_eq!(
        order.last().map(String::as_str),
        Some("list_missing"),
        "the section closes by reading the list: {order:?}"
    );
    let last = read.expect("the section reads the list");

    // One hand-in for each entry looked up: the hours and the source not read up.
    let kinds: Vec<&str> = planned
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["input", "source"], "{planned:?}");
    assert_eq!(receipts.len(), planned.len(), "one hand-in per entry");
    // The closing facts: each entry handed in and waiting for review, or skipped.
    // The hours raised an update for the person to review. The upload line raised
    // nothing, so its hand-in needs no review, and its decision plays again once no other
    // hand-in of it waits (#300).
    for e in last["entries"].as_array().unwrap() {
        if planned.iter().any(|p| p["id"] == e["id"]) {
            let state = if e["kind"] == "input" {
                "waiting"
            } else {
                "comparing"
            };
            assert_eq!(
                e["handed"],
                json!({"records": 1, "files": 0, "sources": ["field-log"], "state": state}),
                "{e}"
            );
            assert_eq!(
                e["state"], "open",
                "naming an entry answers nothing by itself: {e}"
            );
        } else {
            assert!(
                e["state"] == "declined" || e["effect"] == "holds",
                "{e} was neither looked up nor skipped"
            );
            assert!(e.get("handed").is_none(), "{e}");
        }
    }
    let declined = last["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == skipped.as_str())
        .unwrap();
    assert_eq!(declined["state"], "declined", "{declined}");

    // A hand-in for the declined entry is refused, and nothing is stored.
    let before = records(&root);
    let refused = call(
        &root,
        "ingest_records",
        page(&skipped, "lookup-3", "Invented."),
    );
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(records(&root), before);

    // Nothing confirmed: the card is as it was, no draft is gone, the comparison has not
    // run again before the person's review, and no choice is taken.
    let after = ask(&file, "GET", "/view/entity/cedar-ridge", Value::Null);
    for part in ["estimate", "statements", "links"] {
        assert_eq!(after["overview"][part], card["overview"][part], "{part}");
    }
    assert_eq!(both(call(&root, "list_drafts", json!({}))), drafts);
    let screen = ask(&file, "GET", &format!("/view/compare/{id}"), Value::Null);
    assert_eq!(
        screen["job"],
        job.as_str(),
        "nothing runs before the review"
    );
    assert_eq!(screen["open"], true, "{screen}");
    assert!(screen["taken"].is_null(), "{screen}");
    running.stop();
}
