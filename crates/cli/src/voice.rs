//! `rehearsal voice` (issue #133): your own card, read only from messages you sent, in
//! the terminal. Each calls the running server's route, starting the server first if
//! none runs.
//!
//! - `voice [--json]`: each line with the records it was read from, the lines you
//!   removed, and whether a first draft uses the card yet.
//! - `voice edit <line> <your words>`: your words in place of a line.
//! - `voice remove <line>`: leave a line out.

use std::process::ExitCode;

use serde_json::{Value, json};
use server::commands::{Command, CommandModule, Context};

use crate::records::route;

const USAGE: &str = "rehearsal voice [--json]\n       rehearsal voice edit <line> <your words>\n       \
                     rehearsal voice remove <line>";

/// Records a line names in the terminal before "and N more".
const NAMED: usize = 5;

pub fn module() -> CommandModule {
    CommandModule {
        name: "voice",
        commands: vec![Command {
            name: "voice",
            about: "voice [--json] | voice edit|remove <line> …: how you write, read from messages you sent",
            hidden: false,
            run: voice,
        }],
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

fn voice(ctx: &Context, args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => route(ctx, "voice", "GET", "/voice", None).map(|v| print!("{}", shown(&v))),
        ["--json"] => route(ctx, "voice", "GET", "/voice", None).map(|v| {
            println!("{}", serde_json::to_string_pretty(&v).expect("JSON prints"));
        }),
        ["edit", line, words @ ..] if !words.is_empty() => {
            let body = json!({ "line": line, "text": words.join(" ") });
            route(ctx, "voice", "POST", "/voice/edit", Some(&body))
                .map(|v| print!("{}", line_shown(&v)))
        }
        ["remove", line] => {
            let body = json!({ "line": line });
            route(ctx, "voice", "POST", "/voice/remove", Some(&body)).map(|_| {
                println!("Removed {line}: no draft reads it.");
            })
        }
        _ => return usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

fn records(line: &Value) -> String {
    let ids: Vec<&str> = line["records"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["record"].as_str())
        .collect();
    let named = ids
        .iter()
        .take(NAMED)
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    match ids.len().saturating_sub(NAMED) {
        0 => named,
        more => format!("{named} and {more} more"),
    }
}

fn line_shown(line: &Value) -> String {
    let key = line["key"].as_str().unwrap_or("?");
    let text = line["text"].as_str().unwrap_or("");
    let mut out = if line["edited"] == true {
        format!(
            "- {key} (your words): {text}\n  read as: {}\n",
            line["built"].as_str().unwrap_or("")
        )
    } else {
        format!("- {key}: {text}\n")
    };
    out.push_str(&format!("  records: {}\n", records(line)));
    out
}

fn shown(card: &Value) -> String {
    let sent = card["sent"].as_u64().unwrap_or(0);
    let needed = card["needed"].as_u64().unwrap_or(0);
    let mut out = format!("Your card, read from {sent} messages you sent.\n");
    if card["enough"] != true {
        out.push_str(&format!(
            "First drafts do not use it yet: {needed} sent messages are needed.\n"
        ));
    }
    let lines = card["lines"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if lines.is_empty() {
        out.push_str("No line yet: your messages show nothing often enough.\n");
    }
    for line in lines {
        out.push_str(&line_shown(line));
    }
    let removed: Vec<&str> = card["removed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !removed.is_empty() {
        out.push_str(&format!("Removed: {}\n", removed.join(", ")));
    }
    out
}
