//! A draft-only handoff from the user's agent. The server verifies proposed
//! excerpts against the original. Review and acceptance stay in the browser.
use crate::records::route;
use serde_json::{Value, json};
use server::commands::{Command, CommandModule, Context};
use std::{io, path::Path, process::ExitCode};

const USAGE: &str = "methods draft <text-file> [--stdin] | methods list --json";

pub fn module() -> CommandModule {
    CommandModule {
        name: "methods",
        commands: vec![Command {
            name: "methods",
            about: USAGE,
            hidden: false,
            run: methods,
        }],
    }
}

fn methods(ctx: &Context, args: &[String]) -> ExitCode {
    let result = match args {
        [list, json] if list == "list" && json == "--json" => {
            route(ctx, "methods", "GET", "/methods", None)
        }
        [verb, path, flags @ ..]
            if verb == "draft" && (flags.is_empty() || flags == ["--stdin"]) =>
        {
            let path = Path::new(path);
            // Asked first: a server that stops reading halfway cannot say why.
            if std::fs::metadata(path).is_ok_and(|m| m.len() > intake::methods::LIMIT as u64) {
                eprintln!("rehearsal methods: {}", intake::methods::too_large());
                return ExitCode::FAILURE;
            }
            let text = match std::fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("rehearsal methods: cannot read the text file: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            let mut doc = json!({"origin":"given","name":name,"text":text});
            if !flags.is_empty() {
                let Ok(points @ Value::Array(_)) = serde_json::from_reader(io::stdin().lock())
                else {
                    eprintln!("Expected a JSON array of points with passage, kind and text");
                    return ExitCode::from(2);
                };
                doc["points"] = points;
            }
            route(ctx, "methods", "POST", "/methods", Some(&doc))
        }
        _ => {
            eprintln!("usage: rehearsal {USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(v) => {
            if args[0] == "list" {
                println!("{v}");
            } else {
                println!(
                    "Drafted for review in World → Methods (/world?methods=1). Nothing has been accepted."
                );
            }
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}
