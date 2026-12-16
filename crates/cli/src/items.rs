//! `rehearsal items` (package 4.4, Builds 3, 8 and 11): open items in both directions
//! and the "maybe" list, in the terminal, and your answers to them. Each calls the
//! running server's route, starting the server first if none runs.
//!
//! - `items [--json]`: what you owe, what is owed to you, the "maybe" list, and how
//!   extraction does on each source. First, how many people your records name that you
//!   have not confirmed, whose asks are not listed yet.
//! - `items confirm <id> [--owner <name>]`: it is a promise; `--owner` says who owes it
//!   when the record does not name them.
//! - `items dismiss <id>`: it is not a promise.
//! - `items correct <id> [--owner <name>] [--due YYYY-MM-DD]`: its owner or its date.
//!
//! [`context_items`] is the items section of `rehearsal context <entity>`: what you owe
//! them and what they owe you.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::{Command as Process, ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use commitments::view::Way;
use commitments::{Commitments, State};
use kernel::api::StoreError;
use kernel::nouns::{EntityId, Time};
use serde_json::Value;
use server::ServerFile;
use server::client;
use server::commands::{Command, CommandModule, Context};
use server::context_items as context;
use server::views::format;
use store::Db;

pub fn module() -> CommandModule {
    CommandModule {
        name: "commitments",
        commands: vec![Command {
            name: "items",
            about: "items [--json] | items confirm|dismiss|correct <id> …: what you owe, what is owed to you, and the \"maybe\" list",
            hidden: false,
            run: items,
        }],
    }
}

const WAIT: Duration = Duration::from_secs(120);

const USAGE: &str = "rehearsal items [--json]\n       rehearsal items confirm <id> [--owner <name>]\n       \
                     rehearsal items dismiss <id>\n       rehearsal items correct <id> [--owner <name>] [--due YYYY-MM-DD]";

/// The running server, started if none runs.
fn server(ctx: &Context) -> Result<ServerFile, String> {
    if let Some(file) = client::running_server(&ctx.data) {
        return Ok(file);
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let up = Process::new(exe)
        .arg("--data")
        .arg(&ctx.data)
        .arg("up")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("the server could not be started: {e}"))?;
    if !up.status.success() {
        return Err(String::from_utf8_lossy(&up.stderr).trim().to_owned());
    }
    client::running_server(&ctx.data).ok_or_else(|| "the server started but does not answer".into())
}

/// One request to the server with a JSON body, or none for `null`. Returns the status and
/// the reply's JSON. The request goes out in one write: body bytes the server has not read
/// when it closes make it reset the connection, and the reset can lose its reply.
fn call(file: &ServerFile, method: &str, path: &str, body: &Value) -> io::Result<(u16, Value)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(WAIT))?;
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
        port = file.port,
        token = file.token,
        len = body.len(),
    );
    stream.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not an HTTP reply");
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(bad)?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(bad)?;
    let json = serde_json::from_slice(&raw[split + 4..]).unwrap_or(Value::Null);
    Ok((status, json))
}

/// Call a route and print its error if it refused. `Ok` carries the reply.
fn route(ctx: &Context, method: &str, path: &str, body: &Value) -> Result<Value, ExitCode> {
    let file = server(ctx).map_err(|why| {
        eprintln!("rehearsal items: {why}");
        ExitCode::FAILURE
    })?;
    match call(&file, method, path, body) {
        Ok((200, json)) => Ok(json),
        Ok((_, json)) => {
            let why = json["error"].as_str().unwrap_or("the server refused it");
            eprintln!("rehearsal items: {why}");
            Err(ExitCode::FAILURE)
        }
        Err(e) => {
            eprintln!("rehearsal items: the server did not answer: {e}");
            Err(ExitCode::FAILURE)
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

fn items(ctx: &Context, args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        None => list(ctx, false),
        Some("--json") if args.len() == 1 => list(ctx, true),
        Some(verb @ ("confirm" | "dismiss" | "correct")) => answer(ctx, verb, &args[1..]),
        _ => usage(),
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

/// A party as a list names them.
fn party(p: &Value) -> String {
    match text(p, "kind") {
        "you" => "you".into(),
        "unnamed" => format!("an unnamed speaker ({})", text(p, "label")),
        _ => p["entity"]
            .as_str()
            .unwrap_or_else(|| text(p, "handle"))
            .to_owned(),
    }
}

/// A day as `YYYY-MM-DD`: a date is kept as the end of that day, in UTC.
fn day(v: &Value) -> Option<String> {
    v.as_str().and_then(|t| t.get(..10)).map(str::to_owned)
}

/// One item's lines.
fn show(item: &Value, way: &str) {
    let who = match way {
        "owe" => format!("to {}", party(&item["to"])),
        _ => format!("from {}", party(&item["owner"])),
    };
    let mut line = format!("  {}  {} {who}", text(item, "id"), text(item, "what"));
    match day(&item["due"]) {
        Some(d) if item["due_from_text"] == true => {
            line.push_str(&format!(", due {d} (read from the message)"));
        }
        Some(d) => line.push_str(&format!(", due {d}")),
        None => {
            if let Some(r) = day(&item["review_at"]) {
                line.push_str(&format!(", no date (review on {r})"));
            }
        }
    }
    if item["late"] == true {
        line.push_str("  LATE");
    }
    if item["at_risk"] == true {
        line.push_str("  AT RISK");
    }
    if let Some(p) = item["p_kept"].as_f64() {
        line.push_str(&format!("  {:.0}% kept by its date", p * 100.0));
    }
    let record = &item["record_of_owner"];
    if record["of"].as_u64().is_some_and(|n| n > 0) && way != "maybe" {
        line.push_str(&format!(
            "  ({} of {} dated promises kept)",
            record["kept"], record["of"]
        ));
    }
    if way == "maybe"
        && let Some(d) = day(&item["leaves_at"])
    {
        line.push_str(&format!("  leaves {d}"));
    }
    println!("{line}");
    println!("      \"{}\"", text(item, "sentence"));
}

/// A list, and how many more of it are kept on this machine (issue 263).
fn section(title: &str, list: &Value, way: &str, withheld: &Value) {
    let items = list.as_array().cloned().unwrap_or_default();
    let withheld = withheld.as_u64().unwrap_or(0);
    println!("{title} ({})", items.len());
    for item in &items {
        show(item, way);
    }
    if withheld > 0 {
        println!("  {withheld} more kept on this machine, not shown here.");
    } else if items.is_empty() {
        println!("  none");
    }
    println!();
}

/// "You owe": the items, then each coding-agent session waiting for your answer (#274),
/// by its name and how long it has waited, with its question, and how many more are kept
/// on this machine (issue 263).
fn you_owe(lists: &Value, withheld: &Value) {
    let items = lists["you_owe"].as_array().cloned().unwrap_or_default();
    let sessions = lists["waiting_sessions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    println!("You owe ({})", items.len() + sessions.len());
    for item in &items {
        show(item, "owe");
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = Time(now.map_or(0, |d| d.as_secs() as i64));
    for s in &sessions {
        let at = text(s, "asked_at");
        let asked = Time::parse(at).map_or_else(|_| at.to_owned(), |t| format::ago(t, now));
        println!("  {}, asked {asked}", text(s, "name"));
        println!("      \"{}\"", text(s, "question"));
    }
    let withheld = withheld.as_u64().unwrap_or(0);
    if withheld > 0 {
        println!("  {withheld} more kept on this machine, not shown here.");
    } else if items.is_empty() && sessions.is_empty() {
        println!("  none");
    }
    println!();
}

/// `rehearsal items [--json]`.
fn list(ctx: &Context, as_json: bool) -> ExitCode {
    let lists = match route(ctx, "GET", "/items", &Value::Null) {
        Ok(l) => l,
        Err(code) => return code,
    };
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&lists).expect("JSON prints")
        );
        return ExitCode::SUCCESS;
    }
    // Asks are read only from people you confirmed (#261). Today says the same.
    match lists["unconfirmed_people"].as_u64().unwrap_or(0) {
        0 => {}
        1 => println!(
            "1 person in your records is not confirmed. Asks from them are not listed yet. \
             Review them in World or with `rehearsal intake list`.\n"
        ),
        n => println!(
            "{n} people in your records are not confirmed. Asks from them are not listed yet. \
             Review them in World or with `rehearsal intake list`.\n"
        ),
    }
    let withheld = &lists["withheld"];
    you_owe(&lists, &withheld["you_owe"]);
    section(
        "Owed to you",
        &lists["owed_to_you"],
        "owed",
        &withheld["owed_to_you"],
    );
    section(
        "Maybe: confirm or dismiss",
        &lists["maybe"],
        "maybe",
        &withheld["maybe"],
    );
    let held = ["you_owe", "owed_to_you", "maybe"]
        .iter()
        .any(|list| withheld[list].as_u64().unwrap_or(0) > 0);
    if held {
        println!("Open them on this machine: {}\n", text(&lists, "address"));
    }
    let sources = lists["sources"].as_array().cloned().unwrap_or_default();
    if !sources.is_empty() {
        println!("Extraction by source");
        for s in &sources {
            let brier = s["brier"]
                .as_f64()
                .map_or("no answers yet".to_owned(), |b| format!("Brier {b:.2}"));
            let open = if s["shows_open"] == true {
                "shows as open"
            } else {
                "all to maybe"
            };
            let items = if s["items"] == 1 { "item" } else { "items" };
            println!(
                "  {}: {} {items}, {} confirmed, {} dismissed, {brier}, {open}",
                text(s, "source"),
                s["items"],
                s["confirmed"],
                s["dismissed"]
            );
        }
    }
    ExitCode::SUCCESS
}

/// The items section of `rehearsal context <entity>` and of the Entity card (Build 12),
/// registered in [`crate::modules::CONTEXT_ITEMS`]: the live promises between you and
/// `entity`, what you owe them and what they owe you. It only reads: a data folder that
/// never held an item has none, and nothing is confirmed here.
pub fn context_items(db: &Db, entity: &EntityId) -> Result<Vec<context::Item>, StoreError> {
    let fail = |e: commitments::CommitmentsError| StoreError(e.to_string());
    if !commitments::present(db).map_err(fail)? {
        return Ok(Vec::new());
    }
    let people = server::commitments_routes::people(db);
    let between = Commitments::open(db)
        .and_then(|c| c.between(entity, &*people))
        .map_err(fail)?;
    Ok(between
        .into_iter()
        .map(|b| context::Item {
            entity: entity.clone(),
            owner: match b.way {
                Way::YouOwe => context::Owner::You,
                Way::OwedToYou if b.unnamed => context::Owner::Unnamed,
                Way::OwedToYou => context::Owner::Them,
            },
            state: match b.state {
                State::Open => context::State::Open,
                State::Maybe => context::State::Maybe,
                _ => context::State::Closed,
            },
            sentence: b.sentence,
        })
        .collect())
}

/// `rehearsal items confirm|dismiss|correct <id> …`.
fn answer(ctx: &Context, verb: &str, args: &[String]) -> ExitCode {
    let Some((id, rest)) = args.split_first() else {
        return usage();
    };
    if id.starts_with('-') || id.contains('/') {
        return usage();
    }
    let mut body = serde_json::Map::new();
    let mut flags = rest.iter();
    while let Some(flag) = flags.next() {
        let key = match (verb, flag.as_str()) {
            ("confirm" | "correct", "--owner") => "owner",
            ("correct", "--due") => "due",
            _ => return usage(),
        };
        let Some(value) = flags.next() else {
            return usage();
        };
        body.insert(key.into(), Value::String(value.clone()));
    }
    if verb == "correct" && body.is_empty() {
        return usage();
    }
    let path = format!("/items/{id}/{verb}");
    let item = match route(ctx, "POST", &path, &Value::Object(body)) {
        Ok(i) => i,
        Err(code) => return code,
    };
    println!("{} is {}.", text(&item, "id"), text(&item, "state"));
    let way = if item["owner"]["kind"] == "you" {
        "owe"
    } else {
        "owed"
    };
    show(&item, way);
    ExitCode::SUCCESS
}
