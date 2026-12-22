//! Package 6.2 on the command line: `rehearsal add` with a link, pasted text or a file
//! no importer is named for, through the inbox (sentence 8); and
//! `rehearsal audio install`, which fetches the speech models (sentence 4).

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};
use server::commands::{Command, CommandModule, Context};
use sources::files::audio::{self, Fetched, MODELS, Model};

/// Hand one item to the inbox and print its receipt.
pub fn add(ctx: &Context, body: Value, as_json: bool) -> ExitCode {
    match hand_in(ctx, body, as_json) {
        Some(_) => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}

/// `rehearsal add <file>` for a file whose name says no importer. The inbox recognises
/// it by its content; one it does not file waits there, and the command says how to
/// name its importer instead, as it did before the inbox (2.1).
pub fn add_file(ctx: &Context, path: &Path, as_json: bool) -> ExitCode {
    let Some(item) = hand_in(ctx, json!({ "path": path }), as_json) else {
        return ExitCode::FAILURE;
    };
    if item["state"] == "proposed" && item["route"] == "method" {
        eprintln!("Confirm it there, and its points are drafted in Methods for your review.");
        return ExitCode::from(2);
    }
    if matches!(item["state"].as_str(), Some("proposed" | "unclassified")) {
        eprintln!(
            "Or name its importer: rehearsal add {} --as <importer>. \
             Run rehearsal add for the importers and their options.",
            path.display()
        );
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}

fn hand_in(ctx: &Context, body: Value, as_json: bool) -> Option<Value> {
    match crate::intake::post(ctx, "/inbox/add", body) {
        Ok(item) => {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&item).unwrap_or_default()
                );
            } else {
                println!("{}", item["receipt"].as_str().unwrap_or_default());
                match item["state"].as_str() {
                    Some("proposed" | "unclassified") => println!(
                        "It waits in the inbox on the Sources screen until you confirm where it goes."
                    ),
                    Some("waiting") => println!("It waits in the inbox on the Sources screen."),
                    _ => {}
                }
            }
            Some(item)
        }
        Err(e) => {
            eprintln!("rehearsal add: {e:#}");
            None
        }
    }
}

/// `rehearsal add -`: the text on standard input.
pub fn add_stdin(ctx: &Context, as_json: bool) -> ExitCode {
    let mut text = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut text) {
        eprintln!("rehearsal add: standard input could not be read: {e}");
        return ExitCode::FAILURE;
    }
    add(ctx, json!({ "text": text }), as_json)
}

pub fn module() -> CommandModule {
    CommandModule {
        name: "audio",
        commands: vec![Command {
            name: "audio",
            about: "audio install [--from <mirror>]   Fetch the speech models recordings are transcribed with",
            hidden: false,
            run,
        }],
    }
}

const USAGE: &str = "rehearsal audio install [--from <mirror>]";

fn run(ctx: &Context, args: &[String]) -> ExitCode {
    let mirror = match args {
        [op] if op == "install" => None,
        [op, flag, url] if op == "install" && flag == "--from" => Some(url.trim_end_matches('/')),
        _ => {
            eprintln!("usage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let dir = audio::models_dir(&ctx.data);
    match install(&dir, MODELS, mirror) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rehearsal audio install: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where a file is fetched from: its pinned address, or the same path on a mirror.
fn address(m: &Model, mirror: Option<&str>) -> String {
    match mirror {
        Some(base) => format!("{base}/{}", m.file),
        None => m.url.to_owned(),
    }
}

fn install(dir: &Path, models: &[Model], mirror: Option<&str>) -> Result<(), String> {
    let missing = audio::missing(dir, models);
    let total: u64 = missing.iter().map(|m| m.bytes).sum();
    if missing.is_empty() {
        println!("The speech models are installed in {}.", dir.display());
    } else {
        println!(
            "Fetching {} files, {:.0} MB, into {}. Each is checked against its pinned hash.",
            missing.len(),
            total as f64 / 1e6,
            dir.display()
        );
    }
    let fetch = |url: &str| {
        let m = models
            .iter()
            .find(|m| m.url == url)
            .ok_or_else(|| format!("{url} is not a pinned model file"))?;
        audio::fetch_http(&address(m, mirror))
    };
    for done in audio::install(dir, models, &fetch)? {
        match done {
            Fetched::Fetched(file) => println!("  fetched and checked  {file}"),
            Fetched::Kept(file) => println!("  already here         {file}"),
        }
    }
    println!("Recordings are transcribed on this machine. Nothing is sent anywhere.");
    Ok(())
}
