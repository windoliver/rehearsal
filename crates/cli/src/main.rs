//! `rehearsal [--data <folder>] <command> [arguments]`
//!
//! The data folder is `--data`, else `$REHEARSAL_HOME`, else `~/Rehearsal` (`~/.rehearsal`
//! when that is a git checkout). Every command comes from the command registry
//! ([`cli::modules::commands`]); two modules that register the same name stop the binary
//! at start, and the message names both.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use server::commands::{Commands, Context};

fn main() -> ExitCode {
    // Package 6.3: a folder's key is kept in this computer's keychain.
    privacy::keys::install();
    let commands = match Commands::new(cli::modules::commands()) {
        Ok(commands) => commands,
        Err(e) => {
            eprintln!("rehearsal: {e}");
            return ExitCode::from(70);
        }
    };

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut data = None;
    while let Some(first) = args.first() {
        if first == "--data" {
            let Some(folder) = args.get(1) else {
                eprintln!("rehearsal: --data needs a folder");
                return ExitCode::from(2);
            };
            data = Some(PathBuf::from(folder));
            args.drain(..2);
        } else if let Some(folder) = first.strip_prefix("--data=") {
            data = Some(PathBuf::from(folder));
            args.remove(0);
        } else {
            break;
        }
    }
    let Some(data) = data.or_else(default_folder) else {
        eprintln!("rehearsal: no data folder; pass --data <folder> or set REHEARSAL_HOME");
        return ExitCode::from(2);
    };
    let data = std::path::absolute(&data).unwrap_or(data);
    let context = Context {
        data,
        version: env!("CARGO_PKG_VERSION"),
    };

    // A slash is optional only on the verb. File arguments and free text
    // pass through unchanged. No command string is evaluated as a shell.
    let verb = args.first().map(|arg| arg.strip_prefix('/').unwrap_or(arg));
    match verb {
        None | Some("" | "help" | "--help" | "-h") => {
            print!("{}", help(&commands));
            ExitCode::SUCCESS
        }
        Some("--version") => {
            println!("rehearsal {}", context.version);
            ExitCode::SUCCESS
        }
        Some(name) => match commands.find(name) {
            Some(command)
                if args[1..]
                    .iter()
                    .any(|arg| matches!(arg.as_str(), "-h" | "--help")) =>
            {
                // Handle discovery before dispatch. A flag must never turn
                // into a source name, a situation, or a file to import.
                println!("rehearsal {name} · {}", command.about);
                if name == "intake" {
                    println!("One input per line. Start with description, mode, name. Then supply the mode's fields:
  person  exchange, situation, response, handle, source
  kind    possible event, dependencies, prediction, source
  thing   kind ID, possible event, dependencies, prediction, source
  number  kind ID, measure, low, high, best, confidence percent
  link    from ID, to ID, up/down, weak/medium/strong
Finish with keep for review. Use intake list --json, then intake confirm <draft-id> --json when approved.
Use the returned entity ID with recommend --about.");
                }
                ExitCode::SUCCESS
            }
            Some(command) => (command.run)(&context, &args[1..]),
            None => {
                eprintln!("rehearsal: there is no command `{name}`. `rehearsal help` lists them.");
                ExitCode::from(2)
            }
        },
    }
}

fn default_folder() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("REHEARSAL_HOME") {
        return Some(PathBuf::from(home));
    }
    let home = PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?);
    // On macOS `~/Rehearsal` is also a checkout cloned to `~/rehearsal`. Keep data out of
    // a checkout, as `./start` does.
    let folder = home.join("Rehearsal");
    Some(if folder.join(".git").exists() {
        home.join(".rehearsal")
    } else {
        folder
    })
}

fn help(commands: &Commands) -> String {
    let mut out = String::from(
        "usage: rehearsal [--data <folder>] <command> [arguments]\n\n\
         Prefix a command with / if you like, e.g. rehearsal /context maya.\n\
         The data folder is --data, else $REHEARSAL_HOME, else ~/Rehearsal\n(~/.rehearsal when that is a git checkout).\n\nCommands:\n",
    );
    let width = commands.listed().map(|c| c.name.len()).max().unwrap_or(0);
    for command in commands.listed() {
        out.push_str(&format!("  {:width$}  {}\n", command.name, command.about));
    }
    out
}
