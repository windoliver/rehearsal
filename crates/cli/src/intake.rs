//! #23, builds 2 and 10. The server alone reads the card or decides access.
use anyhow::{Context as _, Result, ensure};
use intake::{Mode, questions};
use serde_json::{Value, json};
use server::{
    client,
    commands::{Command, CommandModule, Context},
};
use std::{
    io::{self, Read, Write},
    process::{Command as Process, ExitCode, Stdio},
    time::Duration,
};

pub fn module() -> CommandModule {
    CommandModule {
        name: "intake",
        commands: vec![
            Command {
                name: "intake",
                about: "intake [list [--json] | confirm <draft-id> [--json] | ignore <draft-id> | draft <things.json> [--json] | same <pair-id> | part-of <pair-id> | different <pair-id> | import <world.json> [--apply] [--json] | reviewed [--json]]   Describe a kind, entity or link",
                hidden: false,
                run: |ctx, args| finish(interview(ctx, args)),
            },
            Command {
                name: "context",
                about: "context <entity>   Read an Entity card or open its local link",
                hidden: false,
                run: |ctx, args| finish(context(ctx, args)),
            },
        ],
    }
}

pub(crate) fn finish(r: Result<()>) -> ExitCode {
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rehearsal: {e}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn post(ctx: &Context, path: &str, body: Value) -> Result<Value> {
    if client::running_server(&ctx.data).is_none() {
        let up = Process::new(std::env::current_exe()?)
            .arg("--data")
            .arg(&ctx.data)
            .arg("up")
            .stdin(Stdio::null())
            .output()?;
        ensure!(
            up.status.success(),
            "{}",
            String::from_utf8_lossy(&up.stderr)
        );
    }
    let file = client::running_server(&ctx.data).context("The server did not answer")?;
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()?
        .post(format!("http://127.0.0.1:{}{path}", file.port))
        .bearer_auth(file.token)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()?;
    let ok = response.status().is_success();
    let data: Value = serde_json::from_slice(&response.bytes()?)?;
    ensure!(
        ok,
        "{}",
        data["error"].as_str().unwrap_or("Request refused")
    );
    Ok(data)
}

fn context(ctx: &Context, args: &[String]) -> Result<()> {
    ensure!(!args.is_empty(), "usage: rehearsal context <entity>");
    let text = post(ctx, "/context", json!({"entity":args.join(" ")}))?;
    println!("{}", text.as_str().context("Missing card")?);
    Ok(())
}

fn ask(question: &str) -> Result<String> {
    print!("{question} ");
    io::stdout().flush()?;
    let mut line = String::new();
    ensure!(
        io::stdin().read_line(&mut line)? > 0,
        "Input ended before confirmation"
    );
    Ok(line.trim().into())
}

fn show_identifiers(row: &Value) {
    for key in row["identifiers"].as_array().into_iter().flatten() {
        println!(
            "  {}  {}  {}{}",
            key["field"].as_str().unwrap_or_default(),
            key["value"].as_str().unwrap_or_default(),
            key["source"].as_str().unwrap_or_default(),
            key["account_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| format!(" / {s}"))
                .unwrap_or_default()
        );
    }
}

fn read(file: &str) -> Result<Vec<u8>> {
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(file)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "Keep {file} under 1 MiB");
    Ok(bytes)
}

/// A pair of names with each choice as the file takes it, or the choice it has.
fn show_duplicate(row: &Value) {
    let text = |key: &str| row[key].as_str().unwrap_or_default();
    if let Some(choice) = row["choice"].as_str() {
        return println!("{choice}  {}  {}", text("name"), text("other_name"));
    }
    println!(
        "{} may be {}\n  {}",
        text("name"),
        text("other_name"),
        text("detail")
    );
    for (label, entry) in row["choices"].as_object().into_iter().flatten() {
        println!("  {label}: {entry}");
    }
    println!("  Add one of these to \"duplicates\" in the file before using --apply.");
}

/// The words for a choice, as you type them and as the server takes them.
fn chosen(words: &str) -> Option<&'static str> {
    match words.to_lowercase().replace(['-', '_'], " ").trim() {
        "same" | "same thing" => Some("same"),
        "part of" => Some("part_of"),
        "different" => Some("different"),
        _ => None,
    }
}

fn interview(ctx: &Context, args: &[String]) -> Result<()> {
    let call = |v| post(ctx, "/intake", v);
    let as_json = args.last().is_some_and(|a| a == "--json");
    let args = if as_json {
        &args[..args.len() - 1]
    } else {
        args
    };
    match args {
        [cmd, file] if cmd == "draft" => {
            let drafting: intake::things::HandIn = serde_json::from_slice(&read(file)?)?;
            let mut body = json!(drafting);
            body["action"] = json!("things");
            let receipt = call(body)?;
            if as_json {
                println!("{receipt}");
                return Ok(());
            }
            for (key, label) in [
                ("drafted", "Draft"),
                ("statuses", "Statement"),
                ("skipped", "Skipped"),
            ] {
                for row in receipt[key].as_array().context("Invalid receipt")? {
                    println!("{label}  {}", row.as_str().unwrap_or_default());
                }
            }
            // Left out of the receipt when there is none.
            let concluded = receipt["insights"].as_array();
            for row in concluded.into_iter().flatten() {
                println!("Conclusion  {}", row.as_str().unwrap_or_default());
            }
            if concluded.is_some() {
                println!("Conclusions are on the cards now, each with its records.");
            } else {
                println!("Review them in World → Found in your records. Nothing has been added.");
            }
            return Ok(());
        }
        [cmd, file, rest @ ..] if cmd == "import" && (rest.is_empty() || rest == ["--apply"]) => {
            let world: intake::world_import::WorldImport = serde_json::from_slice(&read(file)?)?;
            let apply = !rest.is_empty();
            let plan = call(json!({"action":"import","world":world,"apply":apply}))?;
            if as_json {
                println!("{plan}");
            } else {
                println!(
                    "{}",
                    if apply {
                        "Imported into World"
                    } else {
                        "Preview only. Review before using --apply."
                    }
                );
                for row in plan["kinds"].as_array().context("Missing kinds")? {
                    println!(
                        "Kind  {}  {}",
                        row["id"].as_str().context("Invalid import response")?,
                        row["name"].as_str().context("Invalid import response")?
                    );
                }
                for row in plan["entities"].as_array().context("Missing entities")? {
                    println!(
                        "Entity  {}  {}  ({})",
                        row["id"].as_str().context("Invalid import response")?,
                        row["name"].as_str().context("Invalid import response")?,
                        row["kind"].as_str().context("Invalid import response")?
                    );
                    show_identifiers(row);
                    if !row["range"].is_null() {
                        let range = &row["range"];
                        println!(
                            "  {}  {} to {} · best {}",
                            range["param"].as_str().unwrap_or_default(),
                            range["low"],
                            range["high"],
                            range["best"]
                        );
                    }
                }
                for row in plan["identifiers"].as_array().into_iter().flatten() {
                    println!(
                        "{} {} for {}  {} / {}  {}",
                        if row["remove"] == true {
                            "Remove"
                        } else {
                            "Attach"
                        },
                        if row["field"] == "thread_id" {
                            "thread"
                        } else {
                            "channel"
                        },
                        row["entity"].as_str().context("Missing entity")?,
                        row["source"].as_str().context("Missing source")?,
                        row["account_id"].as_str().context("Missing account")?,
                        row["value"].as_str().context("Missing identifier")?
                    );
                }
                for row in plan["links"].as_array().context("Missing links")? {
                    println!(
                        "{} → {}  {}  ({}, {})",
                        row["from"].as_str().context("Invalid import response")?,
                        row["to"].as_str().context("Invalid import response")?,
                        row["label"].as_str().context("Invalid import response")?,
                        row["direction"]
                            .as_str()
                            .context("Invalid import response")?,
                        row["strength"]
                            .as_str()
                            .context("Invalid import response")?
                    );
                }
                for row in plan["duplicates"].as_array().into_iter().flatten() {
                    show_duplicate(row);
                }
            }
            return Ok(());
        }
        [cmd] if cmd == "list" => {
            let drafts = call(json!({"action":"list"}))?;
            let drafts = drafts.as_array().context("Missing drafts")?;
            if as_json {
                // Match the terminal's disclosure. Never serialize interview answers here.
                let rows: Vec<_> = drafts
                    .iter()
                    .map(|d| {
                        let mut row = json!({"id":d["id"],"name":d["input"]["name"],"sentence":d["input"]["sentence"]});
                        if d["alike"].is_array() {
                            row["alike"] = d["alike"].clone();
                        }
                        row
                    })
                    .collect();
                println!("{}", serde_json::to_string(&rows)?);
                return Ok(());
            }
            for d in drafts {
                println!(
                    "{}  {}  {}",
                    d["id"].as_str().unwrap_or_default(),
                    d["input"]["name"].as_str().unwrap_or_default(),
                    d["input"]["sentence"].as_str().unwrap_or_default()
                );
                for pair in d["alike"].as_array().into_iter().flatten() {
                    println!(
                        "  May be {}. {}\n  Choose: rehearsal intake same|part-of|different {}",
                        pair["other_name"].as_str().unwrap_or_default(),
                        pair["detail"].as_str().unwrap_or_default(),
                        pair["id"].as_str().unwrap_or_default()
                    );
                }
            }
            return Ok(());
        }
        [cmd] if cmd == "reviewed" => {
            let result = call(json!({"action":"reviewed"}))?;
            if as_json {
                println!("{result}");
            } else {
                let n = result["reviewed"].as_u64().context("Invalid response")?;
                let changes = if n == 1 { "change" } else { "changes" };
                println!("Marked {n} model {changes} reviewed. Today lists only later ones.");
            }
            return Ok(());
        }
        [cmd, id] if chosen(cmd).is_some() => {
            let result = call(json!({"action":"settle","id":id,"choice":chosen(cmd)}))?;
            if as_json {
                println!("{result}");
            } else {
                println!("{}", result["message"].as_str().unwrap_or_default());
            }
            return Ok(());
        }
        [cmd, id] if matches!(cmd.as_str(), "confirm" | "ignore") => {
            let result = call(json!({"action":cmd,"id":id}))?;
            if as_json {
                println!("{result}");
            } else if let Some(entity) = result["entity"].as_str() {
                println!("Confirmed entity {entity}. Use --about {entity} for a comparison.");
            }
            return Ok(());
        }
        [] if !as_json => {}
        _ => anyhow::bail!(
            "usage: rehearsal intake [list [--json] | confirm <draft-id> [--json] | ignore <draft-id> | draft <things.json> [--json] | same <pair-id> | part-of <pair-id> | different <pair-id> | import <world.json> [--apply] [--json] | reviewed [--json]]"
        ),
    }
    let sentence = ask("Describe it in one sentence.")?;
    let mode: Mode = serde_json::from_value(
        ask("What are you adding? (thing, kind, number, person or link)")?
            .to_lowercase()
            .into(),
    )?;
    ensure!(mode != Mode::Record, "Choose an interview type");
    let name = ask("Name?")?;
    let kind = match mode {
        Mode::Person => "person".into(),
        Mode::Kind => name.clone(),
        Mode::Link => String::new(),
        _ => ask("What kind is it?")?,
    };
    let (from, to) = if mode == Mode::Link {
        (ask("From entity id?")?, ask("To entity id?")?)
    } else {
        Default::default()
    };
    let answers = questions(mode)
        .iter()
        .map(|q| ask(q))
        .collect::<Result<Vec<_>>>()?;
    let input = json!({"sentence":sentence,"mode":mode,"name":name,"kind":kind,"answers":answers,"from":from,"to":to});
    let mut d = call(json!({"action":"draft","input":input}))?;
    println!("Draft · {name} · {kind} · assumed\n{sentence}");
    for (q, a) in questions(mode).iter().zip(answers) {
        println!("{q}  {a}");
    }
    if mode == Mode::Number {
        println!("The stated range will be stored a little wider.")
    }
    let fields = d["identifierFields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let choice = loop {
        let prompt = if fields.is_empty() {
            "Confirm? (yes, ignore or keep as draft)"
        } else {
            "Confirm? (yes, identifier to add a record identifier, ignore or keep as draft)"
        };
        let answer = ask(prompt)?.to_lowercase();
        if fields.is_empty() || answer != "identifier" {
            break answer;
        }
        let field = ask(&format!("Which field? ({fields})"))?;
        let value = ask("Exact value in the records?")?;
        let source = ask("Source of this identifier?")?;
        let account_id = ask("Source account ID? (leave blank for records without an account)")?;
        let mut input = d["input"].clone();
        let mut keys = input["identifiers"].as_array().cloned().unwrap_or_default();
        keys.push(json!({"field":field,"value":value,"source":source,"account_id":account_id}));
        input["identifiers"] = Value::Array(keys);
        d = call(json!({"action":"draft","input":input,"replace":d["id"]}))?;
        show_identifiers(&d["input"]);
    };
    match choice.as_str() {
        "yes" | "y" => {
            let mut confirmed = false;
            for pair in d["alike"].as_array().into_iter().flatten() {
                println!(
                    "{name} may be {}. {}",
                    pair["other_name"].as_str().unwrap_or_default(),
                    pair["detail"].as_str().unwrap_or_default()
                );
                let choice = loop {
                    if let Some(c) = chosen(&ask("Same thing, part of or different?")?) {
                        break c;
                    }
                };
                let result = call(json!({"action":"settle","id":pair["id"],"choice":choice}))?;
                println!("{}", result["message"].as_str().unwrap_or_default());
                confirmed |= choice != "different";
                if choice == "same" {
                    break;
                }
            }
            if confirmed {
                return Ok(());
            }
            let result = call(json!({"action":"confirm","id":d["id"]}))?;
            println!("Confirmed {name}.");
            if let Some(entity) = result["entity"].as_str() {
                println!("Entity id: {entity}");
            }
        }
        "ignore" => {
            call(json!({"action":"ignore","id":d["id"]}))?;
        }
        _ => println!("Draft kept. Use rehearsal intake list to review it."),
    }
    Ok(())
}
