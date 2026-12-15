//! `rehearsal ledger` (package 2.4, sentence 7): the Ledger's rows in the terminal. It
//! reads the full JSON export in the screen's order, including every correction.
//! The server is started first if none runs.

use std::process::{Command as Process, ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use advisor::rehearse::range_words;
use kernel::nouns::Time;
use serde_json::Value;
use server::ServerFile;
use server::client;
use server::commands::{Command, CommandModule, Context};
use server::views::format;

pub fn module() -> CommandModule {
    CommandModule {
        name: "screens",
        commands: vec![Command {
            name: "ledger",
            about: "ledger [--json]: the forecasts, newest first, with what happened and their scores",
            hidden: false,
            run: ledger,
        }],
    }
}

const WAIT: Duration = Duration::from_secs(120);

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

fn view(ctx: &Context) -> Result<Value, String> {
    let file = server(ctx)?;
    let reply = client::request(&file, "GET", "/export/ledger.json", WAIT)
        .map_err(|e| format!("the server did not answer: {e}"))?;
    let json: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    if reply.status != 200 {
        return Err(json["error"]
            .as_str()
            .unwrap_or("the server refused it")
            .to_owned());
    }
    Ok(json)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

/// A time the export gives, in the machine's zone.
fn moment(at: &Value) -> String {
    let at = at.as_str().unwrap_or("");
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = Time(now.map_or(0, |d| d.as_secs() as i64));
    Time::parse(at).map_or_else(|_| at.to_owned(), |t| format::moment(t, now))
}

/// Words, with each time in them written out.
fn words(v: &Value) -> String {
    let part = |p: &Value| p.as_str().map_or_else(|| moment(&p["at"]), str::to_owned);
    v.as_array()
        .map_or_else(|| part(v), |parts| parts.iter().map(part).collect())
}

/// What a row said: `62%`, `900–1200 USD`, or a time as the screen writes it, such as
/// `21 minutes to 17 hours 13 minutes`.
fn said(row: &Value) -> String {
    let s = &row["said"];
    match text(s, "shape") {
        "outcomes" => format!("{}%", s["p"].as_f64().unwrap_or(0.0)),
        "decimal" => format!("{}–{} {}", text(s, "lo"), text(s, "hi"), text(s, "unit")),
        _ => {
            let (lo, hi, unit) = (
                s["lo"].as_f64().unwrap_or(0.0),
                s["hi"].as_f64().unwrap_or(0.0),
                text(s, "unit"),
            );
            range_words(lo, hi, unit).unwrap_or_else(|| format!("{lo}–{hi} {unit}"))
        }
    }
}

/// What happened: the outcome, a void's reason, or `open`.
fn happened(row: &Value) -> String {
    match text(row, "result") {
        "open" => "open".into(),
        "void" => format!("void: {}", text(row, "reason")),
        _ => text(row, "outcome").to_owned(),
    }
}

/// The score beside the best baseline's.
fn score(row: &Value) -> String {
    match (row["score"].as_str(), row["baseline"].as_str()) {
        (Some(s), Some(b)) => format!("{s} · {b}"),
        (Some(s), None) => s.to_owned(),
        _ => "—".into(),
    }
}

fn mark(row: &Value) -> &'static str {
    if row["correction"].as_bool() == Some(true) {
        "correction"
    } else if row["superseded"].as_bool() == Some(true) {
        "superseded"
    } else {
        ""
    }
}

/// The rows as a table, columns padded to their widest cell.
pub fn table(view: &Value) -> String {
    let mut out = String::new();
    let tiles = view["panels"]["tiles"]["data"]["tiles"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let widest = |key: &str| {
        tiles
            .iter()
            .map(|t| text(t, key).chars().count())
            .max()
            .unwrap_or(0)
    };
    let (label, value) = (widest("label"), widest("value"));
    for t in &tiles {
        out.push_str(&format!(
            "{:<label$}  {:<value$}  {}\n",
            text(t, "label"),
            text(t, "value"),
            words(&t["note"])
        ));
    }
    let rows = view["panels"]["forecasts"]["data"]["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if rows.is_empty() {
        out.push_str("No forecasts yet. They open as messages you send are read.\n");
        return out;
    }
    if !tiles.is_empty() {
        out.push('\n');
    }
    let head = ["Forecast", "Said", "Due", "What happened", "Score", ""];
    let cells: Vec<[String; 6]> = rows
        .iter()
        .map(|r| {
            [
                text(r, "text").to_owned(),
                said(r),
                moment(&r["due"]),
                happened(r),
                score(r),
                mark(r).to_owned(),
            ]
        })
        .collect();
    let mut widths = head.map(|h| h.chars().count());
    for row in &cells {
        for (w, c) in widths.iter_mut().zip(row) {
            *w = (*w).max(c.chars().count());
        }
    }
    let line = |cells: &[&str]| {
        let mut l = cells
            .iter()
            .zip(widths)
            .map(|(c, w)| format!("{c:<w$}"))
            .collect::<Vec<_>>()
            .join("  ");
        l.truncate(l.trim_end().len());
        l.push('\n');
        l
    };
    out.push_str(&line(&head));
    for row in &cells {
        out.push_str(&line(&row.each_ref().map(String::as_str)));
    }
    if let Some(caveat) = view["panels"]["forecasts"]["caveat"]["text"].as_str() {
        out.push_str(&format!("\n{caveat}\n"));
    }
    out
}

/// `rehearsal ledger [--json]`.
fn ledger(ctx: &Context, args: &[String]) -> ExitCode {
    let json = match args {
        [] => false,
        [flag] if flag == "--json" => true,
        _ => {
            eprintln!("usage: rehearsal ledger [--json]");
            return ExitCode::from(2);
        }
    };
    match view(ctx) {
        Ok(view) if json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&view["panels"]["forecasts"]["data"]["rows"])
                    .expect("JSON prints")
            );
            ExitCode::SUCCESS
        }
        Ok(view) => {
            print!("{}", table(&view));
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("rehearsal ledger: {why}");
            ExitCode::FAILURE
        }
    }
}
