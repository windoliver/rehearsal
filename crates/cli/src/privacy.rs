//! Package 6.3's commands (design §11): `forget <person>` and `purge <source>`, which
//! ask twice and print what will go; `export`, `restore`, `snapshot` and `wipe`.
//!
//! `restore` opens an export on another computer. It runs with no server, as `wipe` does,
//! and only in a terminal: the recovery phrase is typed by the person, never handed in.
//!
//! `forget`, `purge`, `export` and `snapshot` go through the server's privacy routes, so
//! the Entity card and the Sources screen do exactly what these do. `wipe` stops the
//! server and deletes the folder itself, holding its lock.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};
use server::commands::{Command, CommandModule, Context};
use server::folder::{FolderLock, LOCK_FILE};

pub fn module() -> CommandModule {
    CommandModule {
        name: "privacy",
        commands: vec![
            Command {
                name: "forget",
                about: "forget <person>   Erase a person from every copy. Asks twice and prints what will go",
                hidden: false,
                run: forget,
            },
            Command {
                name: "purge",
                about: "purge <source>   Erase what only that source brought in, and turn it off. Asks twice",
                hidden: false,
                run: purge,
            },
            Command {
                name: "export",
                about: "export [file]   Write an encrypted archive of everything; the recovery phrase opens it",
                hidden: false,
                run: export,
            },
            Command {
                name: "restore",
                about: "restore <file>   Open an export on this computer with its recovery phrase, into an empty folder, and start it",
                hidden: false,
                run: restore,
            },
            Command {
                name: "snapshot",
                about: "Take a snapshot of the database now",
                hidden: false,
                run: snapshot,
            },
            Command {
                name: "wipe",
                about: "Delete everything in the data folder, and its key. Asks twice",
                hidden: false,
                run: wipe,
            },
        ],
    }
}

/// Read one answer. Asking is the point: with no line to read, the answer is no.
fn ask(question: &str) -> Option<String> {
    print!("{question}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_owned()),
    }
}

/// The two asks: `yes`, then the name of what goes.
fn asked_twice(name: &str) -> bool {
    if ask("Type yes to go on: ").as_deref() != Some("yes") {
        return false;
    }
    let again = ask(&format!("This cannot be undone. Type {name} to erase it: "));
    again.is_some_and(|a| a.eq_ignore_ascii_case(name.trim()))
}

fn lines(v: &Value) {
    for line in v["lines"].as_array().into_iter().flatten() {
        if let Some(line) = line.as_str() {
            println!("  {line}");
        }
    }
}

/// Plan, ask twice, erase: `forget` and `purge`.
fn erase(ctx: &Context, verb: &str, field: &str, name: &str) -> ExitCode {
    let plan = match crate::intake::post(
        ctx,
        &format!("/privacy/{verb}/plan"),
        json!({ field: name }),
    ) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("rehearsal {verb}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let what = plan["what"].as_str().unwrap_or(name).to_owned();
    if plan["empty"].as_bool() == Some(true) {
        println!("Nothing is held from {what}. Nothing was erased.");
        return ExitCode::SUCCESS;
    }
    println!("This erases, from the database, its indexes, blobs, snapshots and the cache:");
    lines(&plan);
    if !asked_twice(&what) {
        println!("Nothing was erased.");
        return ExitCode::FAILURE;
    }
    let token = plan["token"].clone();
    match crate::intake::post(
        ctx,
        &format!("/privacy/{verb}"),
        json!({ field: name, "token": token }),
    ) {
        Ok(done) => {
            lines(&done);
            if done["left"].as_array().is_some_and(|l| !l.is_empty()) {
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal {verb}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn forget(ctx: &Context, args: &[String]) -> ExitCode {
    if args.is_empty() {
        eprintln!("usage: rehearsal forget <person>");
        return ExitCode::from(2);
    }
    erase(ctx, "forget", "person", &args.join(" "))
}

fn purge(ctx: &Context, args: &[String]) -> ExitCode {
    let [source] = args else {
        eprintln!("usage: rehearsal purge <source>");
        return ExitCode::from(2);
    };
    erase(ctx, "purge", "source", source)
}

fn export(ctx: &Context, args: &[String]) -> ExitCode {
    let body = match args {
        [] => json!({}),
        [file] => match std::path::absolute(file) {
            Ok(path) => json!({ "path": path }),
            Err(e) => {
                eprintln!("rehearsal export: {e}");
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprintln!("usage: rehearsal export [file]");
            return ExitCode::from(2);
        }
    };
    match crate::intake::post(ctx, "/privacy/export", body) {
        Ok(made) => {
            println!("{}", made["line"].as_str().unwrap_or("Exported."));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal export: {e}");
            ExitCode::FAILURE
        }
    }
}

fn restore(ctx: &Context, args: &[String]) -> ExitCode {
    let [file] = args else {
        eprintln!("usage: rehearsal restore <file>");
        return ExitCode::from(2);
    };
    let root = &ctx.data;
    let archive = Path::new(file);
    if !archive.is_file() {
        eprintln!("rehearsal restore: {file}: there is no such file");
        return ExitCode::FAILURE;
    }
    if let Err(e) = privacy::exports::restorable_into(root) {
        eprintln!("rehearsal restore: {e}");
        return ExitCode::FAILURE;
    }
    if !io::stdin().is_terminal() {
        eprintln!(
            "rehearsal restore: run it yourself in a terminal. It asks for the recovery phrase, \
             which only you type."
        );
        return ExitCode::FAILURE;
    }
    print!("Type the recovery phrase of the folder this export was made from, 24 words: ");
    let _ = io::stdout().flush();
    let mut line = zeroize::Zeroizing::new(String::new());
    if io::stdin().lock().read_line(&mut line).is_err() {
        eprintln!("rehearsal restore: no phrase was typed. Nothing was restored.");
        return ExitCode::FAILURE;
    }
    match privacy::exports::restore(archive, root, &line) {
        Ok(done) => println!(
            "Restored {} files into {}. Its key is in {}.",
            done.files,
            root.display(),
            privacy::keys::kept_in()
        ),
        Err(e) => {
            eprintln!("rehearsal restore: {e}. Nothing was restored.");
            return ExitCode::FAILURE;
        }
    }
    // Start it as `rehearsal up` in this terminal would.
    let up = std::env::current_exe().and_then(|me| {
        std::process::Command::new(me)
            .arg("--data")
            .arg(root)
            .arg("up")
            .status()
    });
    match up {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("rehearsal restore: the server did not start ({e}). Run `rehearsal up`.");
            ExitCode::FAILURE
        }
    }
}

fn snapshot(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal snapshot");
        return ExitCode::from(2);
    }
    match crate::intake::post(ctx, "/privacy/snapshot", json!({})) {
        Ok(made) => {
            println!("{}", made["line"].as_str().unwrap_or("Snapshot taken."));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal snapshot: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `rehearsal wipe`: stop the server, show what goes, ask twice, delete.
fn wipe(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal wipe");
        return ExitCode::from(2);
    }
    let root = &ctx.data;
    if !root.join(store::folder::DB_FILE).exists() && !root.join(store::key::ID_FILE).exists() {
        println!(
            "There is no data in {}. Nothing was deleted.",
            root.display()
        );
        return ExitCode::SUCCESS;
    }
    if let Err(e) = server::down(root) {
        eprintln!("rehearsal wipe: the server did not stop: {e}. Nothing was deleted.");
        return ExitCode::FAILURE;
    }
    let lock = match FolderLock::try_take(root) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            eprintln!("rehearsal wipe: a server is starting for this folder. Nothing was deleted.");
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("rehearsal wipe: {e}");
            return ExitCode::FAILURE;
        }
    };
    let made = store::Db::open(root)
        .ok()
        .and_then(|db| privacy::exports::list(&db).ok())
        .unwrap_or_default();
    let plan = match privacy::wipe::plan(root, made) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("rehearsal wipe: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("This deletes, with no way back:");
    for line in plan.lines() {
        println!("  {line}");
    }
    let name = folder_name(root);
    if !asked_twice(&name) {
        println!("Nothing was deleted.");
        return ExitCode::FAILURE;
    }
    match privacy::wipe::wipe(root, &[LOCK_FILE]) {
        Ok(()) => {
            drop(lock);
            println!("Deleted everything in {} and its key.", root.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal wipe: {e}");
            ExitCode::FAILURE
        }
    }
}

fn folder_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string())
}
