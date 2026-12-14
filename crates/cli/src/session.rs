//! Read one selected transcript locally. Output is a preview in the existing
//! handoff format. Only a later scoped ingest can store the reviewed records.
use anyhow::{Context as _, Result, ensure};
use kernel::nouns::Time;
use serde_json::{Value, json};
use server::commands::{Command, CommandModule, Context};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "session <file.jsonl> | session --stdin";
const BYTES: u64 = 32 * 1024 * 1024;
const TURNS: usize = 12;

pub fn module() -> CommandModule {
    CommandModule {
        name: "session",
        commands: vec![Command {
            name: "session",
            about: "session <file.jsonl> | session --stdin: preview recent user statements without saving",
            hidden: false,
            run: session,
        }],
    }
}

fn session(_: &Context, args: &[String]) -> ExitCode {
    let [arg] = args else {
        eprintln!("usage: rehearsal {USAGE}");
        return ExitCode::from(2);
    };
    match preview(arg) {
        Ok(page) => {
            println!("{page}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rehearsal session: {e}");
            ExitCode::FAILURE
        }
    }
}

fn preview(arg: &str) -> Result<Value> {
    let stdin = arg == "--stdin";
    let input: Box<dyn Read> = if stdin {
        Box::new(io::stdin().lock())
    } else {
        let path = std::path::Path::new(arg);
        ensure!(
            path.is_file() && path.extension().is_some_and(|e| e == "jsonl"),
            "Select one JSONL session file"
        );
        Box::new(std::fs::File::open(path).context("Cannot open session file")?)
    };
    let mut data = String::new();
    input
        .take(BYTES + 1)
        .read_to_string(&mut data)
        .context("Cannot read session as UTF-8")?;
    ensure!(
        data.len() as u64 <= BYTES,
        "Session exceeds 32 MiB. Select a smaller excerpt"
    );
    let filed = Time(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64);
    let mut provider = None;
    let mut session_id = None;
    let mut records: VecDeque<Value> = VecDeque::new();
    for (i, line) in data.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: Value = serde_json::from_str(line)
            .with_context(|| format!("Invalid session JSON on line {}", i + 1))?;
        ensure!(row.is_object(), "Expected one session event per line");
        if row["type"] == "session_meta" {
            ensure!(
                session_id.is_none() && records.is_empty(),
                "Select just one session"
            );
            session_id = row["payload"]["id"].as_str().map(str::to_owned);
            provider = Some("Codex");
            continue;
        }
        let Some((agent, raw)) = user_text(&row, stdin) else {
            continue;
        };
        let raw = raw.trim();
        if raw.is_empty()
            || raw.starts_with('<')
            || raw.starts_with("/rehearsal")
            || raw.starts_with("$rehearsal")
        {
            continue;
        }
        ensure!(
            provider.get_or_insert(agent) == &agent,
            "Select just one session format"
        );
        if let Some(id) = row["sessionId"].as_str() {
            ensure!(
                session_id.get_or_insert_with(|| id.to_owned()) == id,
                "Select just one session"
            );
        }
        let (at, title) = match row.get("timestamp") {
            Some(ts) => (
                timestamp(ts).context("Invalid message time")?,
                format!("{agent} · user statement"),
            ),
            None if agent == "Current chat" => (
                filed,
                "Current chat · user statement · filing time".to_owned(),
            ),
            None => anyhow::bail!(
                "Missing message time. Select a dated transcript or a current chat excerpt"
            ),
        };
        let (text, _) = ingest::credentials::mask(raw);
        let key = store::sha256_hex(format!("{agent}\n{text}").as_bytes());
        // A repeated statement is one document. Keep the most recent occurrence.
        records.retain(|r| r["native_id"] != key);
        if records.len() == TURNS {
            records.pop_front();
        }
        records.push_back(json!({
            "type": "document",
            "title": title,
            "source_ts": at.to_string(),
            "native_id": key,
            "body_text": text
        }));
    }
    ensure!(
        !records.is_empty(),
        "No supported user messages. Choose a user-written excerpt"
    );
    ensure!(
        records
            .iter()
            .all(|r| r["body_text"].as_str().unwrap().len() <= 8192),
        "A message exceeds 8 KiB. Select a shorter excerpt"
    );
    let ids: Vec<_> = records.iter().map(|r| &r["native_id"]).collect();
    let hash = store::sha256_hex(&serde_json::to_vec(&(session_id, ids))?);
    Ok(json!({"source":format!("session-{}", &hash[..16]), "records":records}))
}

// Only explicit user events. Codex response items may duplicate a message
// or contain injected context. A Claude tool result also has the user role.
fn user_text(row: &Value, stdin: bool) -> Option<(&'static str, &str)> {
    match row["type"].as_str() {
        Some("event_msg") if row["payload"]["type"] == "user_message" => {
            Some(("Codex", row["payload"]["message"].as_str()?))
        }
        Some("user")
            if row["message"]["role"] == "user"
                && [
                    "isMeta",
                    "isSidechain",
                    "isCompactSummary",
                    "isVisibleInTranscriptOnly",
                ]
                .iter()
                .all(|k| row[k].is_null() || row[k] == false)
                && row["toolUseResult"].is_null() =>
        {
            let text = match &row["message"]["content"] {
                Value::String(text) => text.as_str(),
                Value::Array(parts) if parts.len() == 1 && parts[0]["type"] == "text" => {
                    parts[0]["text"].as_str()?
                }
                _ => return None,
            };
            Some(("Claude Code", text))
        }
        None if stdin && row.get("type").is_none() && row["role"] == "user" => {
            Some(("Current chat", row["text"].as_str()?))
        }
        _ => None,
    }
}

// Session logs typically include fractions. Handoff timestamps use whole UTC seconds.
fn timestamp(value: &Value) -> Option<Time> {
    let s = value.as_str()?.strip_suffix('Z')?;
    let mut seconds = s;
    if let Some((whole, digits)) = s.split_once('.') {
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        seconds = whole;
    }
    Time::parse(&format!("{seconds}Z")).ok()
}
