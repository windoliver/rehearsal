//! `rehearsal missing` (issue #300): what each open decision is missing, the entries that
//! could change the lead first, and what was handed in for each. It calls the running
//! server's route, starting the server first if none runs, and only reads.
//!
//! - `missing [<situation>] [--json]`: every open decision, or one. `--json` prints the
//!   route's answer unchanged, the same one your agent's `list_missing` gets.
//!
//! An entry about something kept on this machine is counted, with the address of the page
//! that shows it. Names in the list are data.

use std::process::ExitCode;
use std::time::Duration;

use serde_json::Value;
use server::client;
use server::commands::{Command, CommandModule, Context};

pub fn module() -> CommandModule {
    CommandModule {
        name: "missing",
        commands: vec![Command {
            name: "missing",
            about: "missing [<situation>] [--json]: what each open decision is missing, what could change the lead first; nothing is fetched",
            hidden: false,
            run: missing,
        }],
    }
}

const USAGE: &str = "rehearsal missing [<situation>] [--json]";

/// How long a read may take: it may build a list the first time.
const WAIT: Duration = Duration::from_secs(60);

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

fn missing(ctx: &Context, args: &[String]) -> ExitCode {
    let mut json = false;
    let mut situation: Option<&str> = None;
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            s if !s.starts_with('-')
                && situation.is_none()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b)) =>
            {
                situation = Some(s)
            }
            _ => return usage(),
        }
    }
    let file = match crate::note::server(ctx) {
        Ok(f) => f,
        Err(why) => {
            eprintln!("rehearsal missing: {why}");
            return ExitCode::FAILURE;
        }
    };
    let path = match situation {
        Some(id) => format!("/missing/{id}"),
        None => "/missing".to_owned(),
    };
    let reply = match client::request(&file, "GET", &path, WAIT) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rehearsal missing: the server did not answer: {e}");
            return ExitCode::FAILURE;
        }
    };
    let body: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    if reply.status != 200 {
        let why = body["error"].as_str().unwrap_or("the server refused it");
        eprintln!("rehearsal missing: {why}");
        return ExitCode::FAILURE;
    }
    if json {
        println!("{body}");
        return ExitCode::SUCCESS;
    }
    let decisions = body["decisions"].as_array().cloned().unwrap_or_default();
    if decisions.is_empty() {
        println!("No decision is open.");
    }
    for d in &decisions {
        print!("{}", shown(d));
    }
    ExitCode::SUCCESS
}

/// One decision as lines: its words, then each entry, then what is kept here.
fn shown(d: &Value) -> String {
    let mut out = format!(
        "{} · {}\n",
        d["text"].as_str().unwrap_or_default(),
        d["id"].as_str().unwrap_or_default()
    );
    if let Some(why) = d["waiting"].as_str() {
        out.push_str(&format!("  {why}\n"));
    }
    if let Some(line) = d["line"].as_str() {
        out.push_str(&format!("  {line}\n"));
    }
    let entries = d["entries"].as_array().cloned().unwrap_or_default();
    if entries.is_empty() && d["waiting"].is_null() && d["withheld"] == 0 {
        out.push_str("  Nothing is missing.\n");
    }
    for e in &entries {
        out.push_str(&format!("  {}\n", entry(e)));
    }
    let withheld = d["withheld"].as_u64().unwrap_or(0);
    if withheld > 0 {
        let what = if withheld == 1 {
            "1 entry is".to_owned()
        } else {
            format!("{withheld} entries are")
        };
        let address = d["address"].as_str().unwrap_or_default();
        out.push_str(&format!(
            "  {what} kept on this machine, not shown here. Open the decision at {address}\n"
        ));
    }
    out
}

/// One entry in a line: what it is, about whom, what it does to the lead, and its state.
fn entry(e: &Value) -> String {
    let what = e["name"]
        .as_str()
        .or(e["source"].as_str())
        .or(e["question"].as_str())
        .unwrap_or_default();
    let effect = match e["effect"].as_str() {
        Some("changes") => "can change the lead",
        Some("untested") => "not tested",
        _ => "cannot change the lead",
    };
    let mut line = format!(
        "{} · {what} · {} · {effect} · {}",
        e["id"].as_str().unwrap_or_default(),
        e["entityName"].as_str().unwrap_or_default(),
        e["state"].as_str().unwrap_or_default(),
    );
    let h = &e["handed"];
    if h.is_object() {
        let sources: Vec<&str> = h["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        line.push_str(&format!(
            " · {} records, {} files handed in from {}",
            h["records"],
            h["files"],
            if sources.is_empty() {
                "no source yet".to_owned()
            } else {
                sources.join(", ")
            }
        ));
        line.push_str(match h["state"].as_str() {
            Some("waiting") => " · waiting for your review",
            Some("comparing") => " · comparing again on the same seed",
            _ => "",
        });
        if let Some(words) = h["words"].as_str() {
            line.push_str(&format!(" · {words}"));
        }
    }
    line
}
