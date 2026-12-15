//! The commands of package 2.1, records in (design §11, "Every command and tool"):
//! `sync`, `add <file>`, `ingest --stdin` and `scope`. Each calls the running server's
//! route, starting the server first if none runs, so a sync is a job on the server's job
//! table whoever asks for it.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command as Process, ExitCode, Stdio};
use std::time::Duration;

use server::ServerFile;
use server::client;
use server::commands::{Command, CommandModule, Context};

pub fn module() -> CommandModule {
    CommandModule {
        name: "ingest",
        commands: vec![
            Command {
                name: "sync",
                about: "Read enabled sources, settle forecasts and check for asks and situations",
                hidden: false,
                run: sync,
            },
            Command {
                name: "add",
                about: "add <file> [--as <importer>] [--source <name>] [--me <you>]…: store a file's records",
                hidden: false,
                run: add,
            },
            Command {
                name: "ingest",
                about: "ingest --stdin: hand in pages of records an agent read; prints the ids stored",
                hidden: false,
                run: ingest,
            },
            Command {
                name: "scope",
                about: "scope [--json] | scope add <source> | scope allow|block <source> person <handle> | channel <id> | all | remove|mark|enable|disable",
                hidden: false,
                run: scope,
            },
        ],
    }
}

/// How long a command waits for its route: a sync or a large file can take a while.
const WAIT: Duration = Duration::from_secs(60 * 60);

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
    body: Option<&serde_json::Value>,
) -> io::Result<(u16, serde_json::Value)> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(WAIT))?;
    let body = body.map(ToString::to_string).unwrap_or_default();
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
    let json = serde_json::from_slice(&raw[split + 4..]).unwrap_or(serde_json::Value::Null);
    Ok((status, json))
}

/// Call a route and print its error if it refused. `Ok` carries the reply.
pub(crate) fn route(
    ctx: &Context,
    command: &str,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, ExitCode> {
    let file = server(ctx).map_err(|why| {
        eprintln!("rehearsal {command}: {why}");
        ExitCode::FAILURE
    })?;
    match call(&file, method, path, body) {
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

fn usage(text: &str) -> ExitCode {
    eprintln!("usage: {text}");
    ExitCode::from(2)
}

fn print_json(json: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(json).expect("JSON prints")
    );
}

fn counts_line(source: &str, c: &serde_json::Value) -> String {
    let n = |k: &str| c[k].as_u64().unwrap_or(0);
    format!(
        "{source}: {} added, {} linked, {} versions, {} tombstones, {} unchanged, {} out of scope, {} blocked",
        n("added"),
        n("linked"),
        n("versions"),
        n("tombstones"),
        n("unchanged"),
        n("out_of_scope"),
        n("blocked")
    )
}

/// `rehearsal sync [--json]`.
fn sync(ctx: &Context, args: &[String]) -> ExitCode {
    let json = match args {
        [] => false,
        [flag] if flag == "--json" => true,
        _ => return usage("rehearsal sync [--json]"),
    };
    let report = match route(ctx, "sync", "POST", "/sync", Some(&serde_json::json!({}))) {
        Ok(r) => r,
        Err(code) => return code,
    };
    // Match Today's Sync now, including on a folder fed entirely by hand-off.
    // Wait for the pass to finish, but not for the choices it starts playing.
    let pass = route(
        ctx,
        "sync",
        "POST",
        "/recommend",
        Some(&serde_json::json!({"wait_ms": 0})),
    );
    if json {
        print_json(&report);
    } else {
        let list = |k: &str| report[k].as_array().cloned().unwrap_or_default();
        for s in list("sources") {
            println!(
                "{}",
                counts_line(s["source"].as_str().unwrap_or("?"), &s["counts"])
            );
        }
        for s in list("busy") {
            println!("{}: a sync is already running", s.as_str().unwrap_or("?"));
        }
        for s in list("off") {
            println!("{}: off, not read", s.as_str().unwrap_or("?"));
        }
        for f in list("failed") {
            println!(
                "{}: failed: {}",
                f[0].as_str().unwrap_or("?"),
                f[1].as_str().unwrap_or("")
            );
        }
        if list("sources").is_empty() && list("failed").is_empty() {
            println!("No source to read by itself. Forecasts settled.");
        }
    }
    if let Err(code) = pass {
        eprintln!("rehearsal sync: could not complete the check for asks and situations");
        return code;
    }
    if !json {
        println!("Checked for asks and situations.");
    }
    if report["failed"].as_array().is_some_and(|f| !f.is_empty()) {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// The importer a file's name says, when it says one plainly.
fn importer_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mbox" => "mbox",
        "pst" => "pst",
        "ics" => "calendar",
        "ofx" => "ofx",
        "qfx" => "qfx",
        "beancount" => "beancount",
        "journal" | "hledger" | "ledger" => "hledger",
        "pdf" => "pdf",
        _ => return None,
    })
}

const ADD_USAGE: &str = "rehearsal add <file> [--as <importer>] [--source <name>] [--me <address or name>]… \
     [--zone <IANA zone>] [--account <id>] [--day-first | --month-first] [--json]\n\
     importers: mbox, takeout, pst, whatsapp, telegram, calendar, ofx, qfx, beancount, hledger, pdf, \
     agent-session\n\
     rehearsal add <link | \"text\" | -> [--json]   through the inbox, which takes a file no importer is named for too";

/// `rehearsal add <file> …`.
fn add(ctx: &Context, args: &[String]) -> ExitCode {
    let mut file = None;
    let mut importer = None;
    let mut source = None;
    let mut me = Vec::new();
    let mut zone = None;
    let mut account = None;
    let mut day_first = None;
    let mut json = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned();
        match arg.as_str() {
            "--as" => importer = value(),
            "--source" => source = value(),
            "--me" => match value() {
                Some(v) => me.push(v),
                None => return usage(ADD_USAGE),
            },
            "--zone" => zone = value(),
            "--account" => account = value(),
            "--day-first" => day_first = Some(true),
            "--month-first" => day_first = Some(false),
            "--json" => json = true,
            flag if flag.starts_with("--") => return usage(ADD_USAGE),
            path if file.is_none() => file = Some(path.to_owned()),
            _ => return usage(ADD_USAGE),
        }
    }
    let Some(file) = file else {
        return usage(ADD_USAGE);
    };
    // 6.2: a link, pasted text, or a file no importer is named for goes to the inbox,
    // which recognises it by its content and keeps a receipt.
    let plain = importer.is_none() && source.is_none() && me.is_empty() && zone.is_none();
    let plain = plain && account.is_none() && day_first.is_none();
    if plain && (file.starts_with("https://") || file.starts_with("http://")) {
        return crate::inbox::add(ctx, serde_json::json!({ "link": file }), json);
    }
    if plain && file == "-" {
        return crate::inbox::add_stdin(ctx, json);
    }
    let path = std::path::absolute(&file).unwrap_or_else(|_| file.clone().into());
    if plain && !path.exists() && file.contains(char::is_whitespace) {
        return crate::inbox::add(ctx, serde_json::json!({ "text": file }), json);
    }
    if plain && path.is_file() && importer_of(&path).is_none() {
        return crate::inbox::add_file(ctx, &path, json);
    }
    if !path.is_file() {
        eprintln!("rehearsal add: there is no file {}", path.display());
        return ExitCode::FAILURE;
    }
    let Some(importer) = importer.or_else(|| importer_of(&path).map(str::to_owned)) else {
        eprintln!(
            "rehearsal add: say which importer reads {} with --as <importer>",
            path.display()
        );
        return usage(ADD_USAGE);
    };
    let source = source.unwrap_or_else(|| importer.clone());
    let body = serde_json::json!({
        "path": path, "format": importer, "source": source, "me": me,
        "zone": zone, "account": account, "day_first": day_first,
    });
    let added = match route(ctx, "add", "POST", "/add", Some(&body)) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if json {
        print_json(&added);
    } else {
        println!("{}", added["receipt"].as_str().unwrap_or_default());
        println!("{}", counts_line(&source, &added["counts"]));
        if added["source_added"] == true {
            println!(
                "Added source {source}, reading everyone in the file. Narrow it with rehearsal scope."
            );
        }
    }
    ExitCode::SUCCESS
}

/// `rehearsal ingest --stdin`: one page, or a list of pages, as JSON on standard input.
/// Prints, for each page, what became of each record and its id.
fn ingest(ctx: &Context, args: &[String]) -> ExitCode {
    if args != ["--stdin"] {
        return usage("rehearsal ingest --stdin   (one page, or a list of pages, as JSON)");
    }
    let mut text = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut text) {
        eprintln!("rehearsal ingest: standard input could not be read: {e}");
        return ExitCode::FAILURE;
    }
    let input: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("rehearsal ingest: standard input is not JSON: {e}");
            return ExitCode::from(2);
        }
    };
    let (pages, many) = match input {
        serde_json::Value::Array(pages) => (pages, true),
        page => (vec![page], false),
    };
    let mut out = Vec::new();
    for page in &pages {
        match route(ctx, "ingest", "POST", "/ingest", Some(page)) {
            Ok(done) => out.push(done),
            Err(code) => {
                if !out.is_empty() {
                    print_json(&serde_json::Value::Array(out));
                }
                return code;
            }
        }
    }
    if many {
        print_json(&serde_json::Value::Array(out));
    } else {
        print_json(&out[0]);
    }
    ExitCode::SUCCESS
}

const SCOPE_USAGE: &str = "rehearsal scope [--json]\n\
     rehearsal scope add <source> [--work] [--sensitive]\n\
     rehearsal scope allow|block <source> all | person <handle> | channel <id>\n\
     rehearsal scope remove <source> allow|block all | person <handle> | channel <id>\n\
     rehearsal scope mark <source> [--work] [--sensitive]\n\
     rehearsal scope enable|disable <source>";

/// The rule at the end of a `scope` command: `all`, `person <handle>`, `channel <id>`.
fn rule(words: &[String]) -> Option<(String, String)> {
    match words {
        [on] if on == "all" => Some(("all".into(), String::new())),
        [on, value] if on == "person" || on == "channel" => Some((on.clone(), value.clone())),
        _ => None,
    }
}

fn marks(words: &[String]) -> Option<(bool, bool)> {
    let mut work = false;
    let mut sensitive = false;
    for w in words {
        match w.as_str() {
            "--work" => work = true,
            "--sensitive" => sensitive = true,
            _ => return None,
        }
    }
    Some((work, sensitive))
}

/// `rehearsal scope …`.
fn scope(ctx: &Context, args: &[String]) -> ExitCode {
    let change = match args {
        [] => None,
        [flag] if flag == "--json" => None,
        [action, source, rest @ ..] => {
            let change = match action.as_str() {
                "add" | "mark" => marks(rest).map(|(work, sensitive)| {
                    serde_json::json!({"action": action, "source": source,
                                       "work": work, "sensitive": sensitive})
                }),
                "allow" | "block" => rule(rest).map(|(on, value)| {
                    serde_json::json!({"action": action, "source": source, "on": on, "value": value})
                }),
                "remove" => match rest {
                    [effect, words @ ..] if effect == "allow" || effect == "block" => {
                        rule(words).map(|(on, value)| {
                            serde_json::json!({"action": "remove", "source": source,
                                               "effect": effect, "on": on, "value": value})
                        })
                    }
                    _ => None,
                },
                "enable" | "disable" if rest.is_empty() => {
                    Some(serde_json::json!({"action": action, "source": source}))
                }
                _ => None,
            };
            match change {
                Some(c) => Some(c),
                None => return usage(SCOPE_USAGE),
            }
        }
        _ => return usage(SCOPE_USAGE),
    };
    let json = args.first().is_some_and(|a| a == "--json");
    let shown = match &change {
        Some(c) => route(ctx, "scope", "POST", "/scope", Some(c))
            .map(|s| serde_json::json!({ "sources": [s] })),
        None => route(ctx, "scope", "GET", "/scope", None),
    };
    let shown = match shown {
        Ok(s) => s,
        Err(code) => return code,
    };
    if json {
        print_json(&shown);
        return ExitCode::SUCCESS;
    }
    let sources = shown["sources"].as_array().cloned().unwrap_or_default();
    if sources.is_empty() {
        println!(
            "No sources yet. Add one with rehearsal add <file> or rehearsal scope add <source>."
        );
    }
    for s in sources {
        let words = |k: &str| {
            let list: Vec<String> = s[k]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            if list.is_empty() {
                "nothing".to_owned()
            } else {
                list.join(", ")
            }
        };
        let mut marks = Vec::new();
        if s["marks"]["work"] == true {
            marks.push("work");
        }
        if s["marks"]["sensitive"] == true {
            marks.push("sensitive");
        }
        println!(
            "{}{}: {}",
            s["source"].as_str().unwrap_or("?"),
            if marks.is_empty() {
                String::new()
            } else {
                format!(" ({})", marks.join(", "))
            },
            if s["enabled"] == true { "on" } else { "off" }
        );
        println!("  allow: {}", words("allow"));
        println!("  never read: {}", words("block"));
        match s["watermark"].as_str() {
            Some(w) => println!("  read to {w}"),
            None => println!("  not read yet"),
        }
    }
    ExitCode::SUCCESS
}
