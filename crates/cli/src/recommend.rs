//! `rehearsal recommend`, `take` and `dismiss` (package 4.2, Builds 3, 13, 14 and 17):
//! the situations that need a decision, their choices, and your answer to them. Each
//! calls the running server's route, starting the server first if none runs.
//!
//! - `recommend ["<your words>"] [--about <entity>] [--wait <seconds>] [--json]`: syncs
//!   first when the last sync is over 30 minutes old, runs the triggers, opens a situation
//!   from your words if you give them, and shows every open situation: its choices, each
//!   with why it is there and its share of runs, the pick only when it is earned, and the
//!   line that says what would flip the lead. Under each, who else it touches: the
//!   confirmed links of its subject, each played by its run or not modelled (issue 256),
//!   leaving out what stays on this machine as `map links` does.
//! - `recommend "<your ask>" --candidate <entity> --candidate <entity> …`: whom to ask
//!   (issues #134 and #197). The ask is put to two to four candidates, each a person or
//!   a team, one choice each, compared
//!   on whether each replies inside the window, from their own record. One with no record
//!   is held back, with the reason.
//! - `take <situation> <choice>`: you are taking this choice (`other` for something not
//!   listed). Its forecasts are committed and the decision is recorded.
//! - `dismiss <situation>`: close it without a choice.
//!
//! Results are shares of runs, never chances. Nothing here sends anything to anyone.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::{Command as Process, ExitCode, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use server::ServerFile;
use server::client;
use server::commands::{Command, CommandModule, Context};

pub fn module() -> CommandModule {
    CommandModule {
        name: "situations",
        commands: vec![
            Command {
                name: "recommend",
                about: "recommend [\"<your words>\"] [--about <entity> [--project <project>] | --candidate <entity>...] [--json]: the situations that need a decision, and their choices",
                hidden: false,
                run: recommend,
            },
            Command {
                name: "take",
                about: "take <situation> <choice>|other: you are taking this choice",
                hidden: false,
                run: take,
            },
            Command {
                name: "dismiss",
                about: "dismiss <situation>: close a situation without a choice",
                hidden: false,
                run: dismiss,
            },
        ],
    }
}

const USAGE: &str =
    "rehearsal recommend [\"<your words>\"] [--about <entity> [--project <project>] | --candidate <entity>...] [--wait <seconds>] [--json]
       rehearsal take <situation> <choice>|other [--json]
       rehearsal dismiss <situation> [--json]";

/// How long `recommend` waits for new situations' choices to be played.
const WAIT_SECS: u64 = 10;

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

/// One request to the server with a JSON body. Returns the status and the reply's JSON.
fn call(
    file: &ServerFile,
    method: &str,
    path: &str,
    body: &Value,
    wait: Duration,
) -> io::Result<(u16, Value)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(wait))?;
    let body = body.to_string();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        port = file.port,
        token = file.token,
        len = body.len(),
    )?;
    stream.write_all(body.as_bytes())?;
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
fn route(
    ctx: &Context,
    command: &str,
    method: &str,
    path: &str,
    body: &Value,
    wait: Duration,
) -> Result<Value, ExitCode> {
    let file = server(ctx).map_err(|why| {
        eprintln!("rehearsal {command}: {why}");
        ExitCode::FAILURE
    })?;
    match call(&file, method, path, body, wait) {
        Ok((200, json)) => Ok(json),
        Ok((_, json)) => {
            let why = json["error"].as_str().unwrap_or("the server refused it");
            eprintln!("rehearsal {command}: {why}");
            Err(ExitCode::FAILURE)
        }
        Err(e) => {
            eprintln!("rehearsal {command}: the server did not answer: {e}");
            Err(ExitCode::FAILURE)
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

/// What `recommend` was asked.
#[derive(Debug, Default, PartialEq)]
struct Asked {
    text: Option<String>,
    about: Option<String>,
    project: Option<String>,
    candidates: Vec<String>,
    wait: u64,
    json: bool,
}

fn parse(args: &[String]) -> Result<Asked, String> {
    let mut asked = Asked {
        wait: WAIT_SECS,
        ..Asked::default()
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => asked.json = true,
            "--job" => {
                return Err(
                    "Check an existing job with rehearsal simulate --job <id> --json".into(),
                );
            }
            "--about" => {
                asked.about = Some(it.next().ok_or("--about needs an entity")?.clone());
            }
            "--project" => {
                asked.project = Some(it.next().ok_or("--project needs a project")?.clone());
            }
            "--candidate" => {
                let who = it.next().ok_or("--candidate needs an entity")?;
                asked.candidates.push(who.clone());
            }
            "--wait" => {
                asked.wait = it
                    .next()
                    .and_then(|w| w.parse().ok())
                    .ok_or("--wait needs a number of seconds")?;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            words if asked.text.is_none() => asked.text = Some(words.to_owned()),
            _ => return Err("describe the situation in one quoted argument".into()),
        }
    }
    if asked.project.is_some() && asked.about.is_none() {
        return Err("--project goes with --about and a decision".into());
    }
    if asked.about.is_some() && asked.text.is_none() {
        return Err("--about goes with the words that describe a situation".into());
    }
    if !asked.candidates.is_empty() && (asked.text.is_none() || asked.about.is_some()) {
        return Err("--candidate goes with the words of the ask, in place of --about".into());
    }
    Ok(asked)
}

fn recommend(ctx: &Context, args: &[String]) -> ExitCode {
    let asked = match parse(args) {
        Ok(a) => a,
        Err(why) => {
            eprintln!("rehearsal recommend: {why}");
            return usage();
        }
    };
    let mut body = json!({ "wait_ms": asked.wait * 1000 });
    if let Some(text) = &asked.text {
        body["text"] = json!(text);
    }
    if let Some(about) = &asked.about {
        body["about"] = json!(about);
    }
    if let Some(project) = &asked.project {
        body["project"] = json!(project);
    }
    if !asked.candidates.is_empty() {
        body["candidates"] = json!(asked.candidates);
    }
    // The server waits for the runs, and a sync may come first.
    let wait = Duration::from_secs(asked.wait + 120);
    let mut reply = match route(ctx, "recommend", "POST", "/recommend", &body, wait) {
        Ok(r) => r,
        Err(code) => return code,
    };
    // Who else each touches. It is information only: a server that cannot say leaves it out.
    if let Ok(file) = server(ctx) {
        for card in reply["situations"].as_array_mut().into_iter().flatten() {
            let path = format!("/situations/{}/touches", text(&card["situation"], "id"));
            if let Ok((200, touches)) = call(&file, "GET", &path, &Value::Null, wait) {
                card["touches"] = touches;
            }
        }
    }
    if asked.json {
        println!("{reply}");
        return ExitCode::SUCCESS;
    }
    if reply["synced"].is_object() {
        println!("Synced first: the last sync was over 30 minutes old.");
    }
    let cards = reply["situations"].as_array().cloned().unwrap_or_default();
    if cards.is_empty() {
        println!("Nothing needs a decision.");
    }
    for card in &cards {
        print_card(card);
    }
    ExitCode::SUCCESS
}

fn take(ctx: &Context, args: &[String]) -> ExitCode {
    let json = args.iter().any(|a| a == "--json");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--json").collect();
    let [situation, choice] = rest.as_slice() else {
        return usage();
    };
    let path = format!("/situations/{situation}/take");
    let body = json!({ "choice": choice });
    match route(ctx, "take", "POST", &path, &body, Duration::from_secs(60)) {
        Ok(card) if json => {
            println!("{card}");
            ExitCode::SUCCESS
        }
        Ok(card) => {
            let s = &card["situation"];
            let taken = s["taken"]["choice"]
                .as_str()
                .unwrap_or("something not listed");
            println!("Taken: {taken}, for {}.", text(s, "id"));
            let committed = s["committed"].as_array().map_or(0, Vec::len);
            println!(
                "Its forecasts committed: {committed}. The other choices' forecasts are void."
            );
            if let Some(note) = s["note"].as_str() {
                println!("{note}");
            }
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn dismiss(ctx: &Context, args: &[String]) -> ExitCode {
    let json = args.iter().any(|a| a == "--json");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--json").collect();
    let [situation] = rest.as_slice() else {
        return usage();
    };
    let path = format!("/situations/{situation}/dismiss");
    match route(
        ctx,
        "dismiss",
        "POST",
        &path,
        &json!({}),
        Duration::from_secs(60),
    ) {
        Ok(card) if json => {
            println!("{card}");
            ExitCode::SUCCESS
        }
        Ok(card) => {
            let s = &card["situation"];
            println!(
                "Dismissed {}. Until {} you may still take a choice; then \"do nothing\" is taken.",
                text(s, "id"),
                text(s, "deadline")
            );
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn percent(v: &Value) -> String {
    v.as_f64()
        .map_or_else(|| "?".to_owned(), |p| format!("{:.0}%", p * 100.0))
}

fn print_card(card: &Value) {
    let s = &card["situation"];
    println!();
    println!(
        "{}  {}: {}  (decide by {})",
        text(s, "id"),
        text(s, "subject"),
        text(s, "text"),
        text(s, "deadline")
    );
    let verdict = &s["verdict"];
    match verdict["shown"].as_str() {
        Some("recommended") => println!(
            "  Pick: {} ({})",
            text(verdict, "choice"),
            text(verdict, "why")
        ),
        Some("no_pick") => println!("  No pick: {}", text(verdict, "why")),
        Some("held_back") => println!("  Held back: {}", text(verdict, "why")),
        // Nothing is played, so nothing is ranked: the reason, until it is the verdict.
        _ if s["job"].is_null() && s["note"].is_string() => {
            println!("  No pick: {}", text(s, "note"))
        }
        _ => println!("  Its choices are being played."),
    }
    if let Some(withheld) = card["withheld"].as_str()
        && withheld != text(verdict, "why")
    {
        println!("  Not shown: {withheld}");
    }
    for c in card["choices"].as_array().into_iter().flatten() {
        let lead = &c["lead"];
        let share = if lead["stated"].is_object() {
            // One stated chance alone decides it: worked out, not counted (#267). It is the
            // subject's own once they have answered enough of your messages.
            let from = match lead["stated"]["counted"]["asks"].as_u64() {
                _ if c["role"] == "do_nothing" => "as nothing is sent".to_owned(),
                Some(n) => format!("from the {n} messages you sent only to them"),
                None => "your starting estimate".to_owned(),
            };
            format!(
                "{}, {from} (80% for a share of runs: {} to {})",
                percent(&lead["share"]),
                percent(&lead["low"]),
                percent(&lead["high"])
            )
        } else if lead.is_object() {
            format!(
                "{} of runs (80%: {} to {})",
                percent(&lead["share"]),
                percent(&lead["low"]),
                percent(&lead["high"])
            )
        } else {
            "no share shown".to_owned()
        };
        println!("  - {}: {}. {share}", text(c, "choice"), text(c, "about"));
        println!("    {}", text(c, "why"));
        let not: Vec<&str> = c["not_forecast"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !not.is_empty() {
            println!("    not forecast: {}", not.join(", "));
        }
    }
    for g in card["gaps"].as_array().into_iter().flatten() {
        if let Some(why) = g["why"].as_str() {
            println!("  Gap {} over {}: {why}", text(g, "lead"), text(g, "other"));
        }
    }
    if let Some(line) = card["sensitivity"].as_str() {
        println!("  What would flip the lead: {line}");
    }
    let untested: Vec<&str> = card["untested_beliefs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !untested.is_empty() {
        println!("  Untested beliefs: {}", untested.join(", "));
    }
    print!("{}", touches(&card["touches"]));
    if let Some(message) = card["ask_which"].as_str() {
        println!(
            "  Which choice did your message {message} carry out? rehearsal take {} <choice>",
            text(s, "id")
        );
    }
}

/// Who else a situation touches, as the map's rule lets the terminal say it.
fn touches(t: &Value) -> String {
    if t["kept"] == true {
        return "  Who else this touches: kept on this machine, not shown here.\n".into();
    }
    let count = |name: &str| t[name].as_u64().unwrap_or_default() as usize;
    let (matched, withheld) = (count("matched"), count("withheld"));
    if matched == 0 {
        return String::new();
    }
    let rows = t["links"].as_array().map_or(&[][..], Vec::as_slice);
    let mut out = "  Who else this touches:\n".to_owned();
    for l in rows {
        let played = if l["played"] == true {
            "played in this comparison"
        } else {
            "not modelled"
        };
        out.push_str(&format!(
            "    {} → {} · {} · {played}\n",
            text(&l["from"], "name"),
            text(&l["to"], "name"),
            text(l, "label")
        ));
    }
    let more = matched.saturating_sub(withheld + rows.len());
    if more > 0 {
        out.push_str(&format!("    {more} more on the map.\n"));
    }
    if withheld > 0 {
        out.push_str(&format!(
            "    {withheld} kept on this machine, not shown here.\n"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn words_and_flags_become_the_ask() {
        assert_eq!(
            parse(&args(&[
                "Tomas wants the rota swapped",
                "--about",
                "tomas",
                "--json"
            ])),
            Ok(Asked {
                text: Some("Tomas wants the rota swapped".into()),
                about: Some("tomas".into()),
                project: None,
                candidates: Vec::new(),
                wait: WAIT_SECS,
                json: true,
            })
        );
        assert_eq!(
            parse(&args(&[
                "Who reviews the budget?",
                "--candidate",
                "maya",
                "--candidate",
                "tomas"
            ]))
            .unwrap()
            .candidates,
            ["maya", "tomas"]
        );
        let linked = parse(&args(&[
            "Ask Maya?",
            "--about",
            "maya",
            "--project",
            "cedar",
        ]))
        .unwrap();
        assert_eq!(linked.about.as_deref(), Some("maya"));
        assert_eq!(linked.project.as_deref(), Some("cedar"));
        for bad in [
            &["--project", "cedar"][..],
            &["Ask Maya?", "--project", "cedar"],
            &["Ask Maya?", "--about", "maya", "--project"],
            &["--candidate", "maya"][..],
            &["Who?", "--about", "maya", "--candidate", "tomas"],
            &["Who?", "--candidate"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
        assert_eq!(parse(&args(&[])).unwrap().text, None);
        assert!(
            parse(&args(&["--about", "tomas"])).is_err(),
            "about needs words"
        );
        assert!(
            parse(&args(&["one", "two"])).is_err(),
            "words come quoted, once"
        );
    }
}
