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
                about: "intake [list [--json] | confirm <draft-id> [--entity <id>] [--json] | ignore <draft-id> | import <world.json> [--apply] [--json]]   Describe a kind, entity, record identifier or link",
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

fn interview(ctx: &Context, args: &[String]) -> Result<()> {
    let call = |v| post(ctx, "/intake", v);
    let as_json = args.last().is_some_and(|a| a == "--json");
    let args = if as_json {
        &args[..args.len() - 1]
    } else {
        args
    };
    match args {
        [cmd, file, rest @ ..] if cmd == "import" && (rest.is_empty() || rest == ["--apply"]) => {
            const LIMIT: u64 = 1024 * 1024;
            let mut bytes = Vec::new();
            std::fs::File::open(file)?
                .take(LIMIT + 1)
                .read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 <= LIMIT, "Keep a world file under 1 MiB");
            let world: intake::world_import::WorldImport = serde_json::from_slice(&bytes)?;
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
                    for field in row["identifiers"].as_array().into_iter().flatten() {
                        println!(
                            "  {}  {}  ({})",
                            field["key"].as_str().unwrap_or_default(),
                            field["value"].as_str().unwrap_or_default(),
                            field["source"].as_str().unwrap_or_default()
                        );
                    }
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
            }
            return Ok(());
        }
        [cmd] if cmd == "list" => {
            let drafts = call(json!({"action":"list"}))?;
            let drafts = drafts.as_array().context("Missing drafts")?;
            if as_json {
                // Match the terminal's disclosure. Never serialize interview answers here.
                let rows:Vec<_>= drafts.iter().map(|d|json!({"id":d["id"],"name":d["input"]["name"],"sentence":d["input"]["sentence"]})).collect();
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
            }
            return Ok(());
        }
        [cmd, id, rest @ ..] if matches!(cmd.as_str(), "confirm" | "ignore") => {
            let mut choice = json!({"action":cmd,"id":id});
            match rest {
                [] => {}
                [flag, entity] if cmd == "confirm" && flag == "--entity" => {
                    choice["entity"] = json!(entity)
                }
                _ => anyhow::bail!("Choose an entity with intake confirm <draft-id> --entity <id>"),
            }
            let result = call(choice)?;
            if as_json {
                println!("{result}");
            } else if let Some(entity) = result["entity"].as_str() {
                println!("Confirmed entity {entity}. Use --about {entity} for a comparison.");
            }
            return Ok(());
        }
        [] if !as_json => {}
        _ => anyhow::bail!(
            "usage: rehearsal intake [list [--json] | confirm <draft-id> [--entity <id>] [--json] | ignore <draft-id> | import <world.json> [--apply] [--json]]"
        ),
    }
    let sentence = ask("Describe it in one sentence.")?;
    let mode: Mode = serde_json::from_value(
        ask("What are you adding? (thing, kind, number, person, link or identifier)")?
            .to_lowercase()
            .into(),
    )?;
    ensure!(mode != Mode::Record, "Choose an interview type");
    let name = ask(if mode == Mode::Identifier {
        "Entity id?"
    } else {
        "Name?"
    })?;
    let kind = match mode {
        Mode::Person => "person".into(),
        Mode::Kind => name.clone(),
        Mode::Link | Mode::Identifier => String::new(),
        _ => ask("What kind is it?")?,
    };
    let (from, to) = if mode == Mode::Link {
        (ask("From entity id?")?, ask("To entity id?")?)
    } else if mode == Mode::Identifier {
        println!(
            "Record fields: {}",
            intake::IDENTIFIER_FIELDS
                .iter()
                .map(|&(k, _)| k)
                .collect::<Vec<_>>()
                .join(", ")
        );
        (String::new(), name.clone())
    } else {
        Default::default()
    };
    let answers = questions(mode)
        .iter()
        .map(|q| ask(q))
        .collect::<Result<Vec<_>>>()?;
    let input = json!({"sentence":sentence,"mode":mode,"name":name,"kind":kind,"answers":answers,"from":from,"to":to});
    let d = call(json!({"action":"draft","input":input}))?;
    let label = if mode == Mode::Identifier {
        "record identifier"
    } else {
        &kind
    };
    println!("Draft · {name} · {label} · assumed\n{sentence}");
    for (q, a) in questions(mode).iter().zip(answers) {
        println!("{q}  {a}");
    }
    if mode == Mode::Number {
        println!("The stated range will be stored a little wider.")
    }
    match ask("Confirm? (yes, ignore or keep as draft)")?
        .to_lowercase()
        .as_str()
    {
        "yes" | "y" => {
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
