//! `rehearsal note` (issue 137): a draft status note of the week, for someone else. It
//! calls the running server's route, starting the server first if none runs.
//!
//! - `note [--lines N] [--json]`: from the week's records, what landed, what is waiting
//!   and on whom since when, what you decided and what is next, at most N lines (12
//!   unless set), grouped by project, each line citing its record as `[Source N]`, as the
//!   screen does (issue 265).
//!
//! The note goes to standard output, to edit and copy; its sources, the rule that orders
//! its lines, how many were left out, and how many are kept on this machine with the
//! address that shows them, go to standard error beside it. Nothing is sent.

use std::process::{Command as Process, ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kernel::nouns::Time;
use serde_json::Value;
use server::ServerFile;
use server::client;
use server::commands::{Command, CommandModule, Context};
use server::views::format;

pub fn module() -> CommandModule {
    CommandModule {
        name: "status note",
        commands: vec![Command {
            name: "note",
            about: "note [--lines N] [--json]: a draft status note of the week for someone else, grouped by project; nothing is sent",
            hidden: false,
            run: note,
        }],
    }
}

const USAGE: &str = "rehearsal note [--lines N] [--json]";

/// How long the draft may take.
const WAIT: Duration = Duration::from_secs(60);

/// The running server, started if none runs.
pub(crate) fn server(ctx: &Context) -> Result<ServerFile, String> {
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

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

fn note(ctx: &Context, args: &[String]) -> ExitCode {
    let mut json = false;
    let mut lines: Option<usize> = None;
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--json" => json = true,
            "--lines" => match rest.next().map(|n| n.parse()) {
                Some(Ok(n)) => lines = Some(n),
                _ => return usage(),
            },
            _ => return usage(),
        }
    }
    let file = match server(ctx) {
        Ok(f) => f,
        Err(why) => {
            eprintln!("rehearsal note: {why}");
            return ExitCode::FAILURE;
        }
    };
    let path = match lines {
        Some(n) => format!("/status-note?citations=numbered&lines={n}"),
        None => "/status-note?citations=numbered".to_owned(),
    };
    let reply = match client::request(&file, "GET", &path, WAIT) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rehearsal note: the server did not answer: {e}");
            return ExitCode::FAILURE;
        }
    };
    let body: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    if reply.status != 200 {
        let why = body["error"].as_str().unwrap_or("the server refused it");
        eprintln!("rehearsal note: {why}");
        return ExitCode::FAILURE;
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&body).unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }
    print!("{}", body["text"].as_str().unwrap_or_default());
    eprintln!();
    for (n, source) in body["sources"].as_array().into_iter().flatten().enumerate() {
        eprintln!("Source {} · {}", n + 1, cited(source));
    }
    eprintln!("{}", body["order"].as_str().unwrap_or_default());
    match body["left_out"].as_u64().unwrap_or(0) {
        0 => {}
        1 => eprintln!("1 more line is left out, past the limit."),
        n => eprintln!("{n} more lines are left out, past the limit."),
    }
    let lines = match body["withheld"].as_u64().unwrap_or(0) {
        0 => None,
        1 => Some("1 line".to_owned()),
        n => Some(format!("{n} lines")),
    };
    if let Some(lines) = lines {
        let address = body["address"].as_str().unwrap_or_default();
        eprintln!("{lines} kept on this machine, not shown here. Open the note at {address}");
    }
    eprintln!("A draft: edit it and copy it. Nothing is sent.");
    ExitCode::SUCCESS
}

/// A source as the screen lists it: who, where and the day; a decision also by its words.
fn cited(source: &Value) -> String {
    if source.is_null() {
        return "Record unavailable".into();
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = Time(now.map_or(0, |d| d.as_secs() as i64));
    let words = source["words"]
        .as_str()
        .map(|w| format!("\u{201c}{w}\u{201d}"));
    let day = source["at"].as_str().and_then(|at| Time::parse(at).ok());
    let day = day.map(|t| format::day(t, now));
    [
        source["from"].as_str(),
        source["source"].as_str(),
        words.as_deref(),
        day.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}
