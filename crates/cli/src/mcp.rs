//! The agent transport has no listening port and writes only JSON-RPC on stdout.
use server::{
    client,
    commands::{Command, CommandModule, Context},
};
use serde_json::Value;
use std::{
    collections::VecDeque,
    io::{self, BufRead, Write},
    process::{ExitCode, Stdio},
};

pub fn module() -> CommandModule {
    CommandModule {
        name: "mcp",
        commands: vec![Command {
            name: "mcp",
            about: "Serve Rehearsal tools over stdio",
            hidden: false,
            run,
        }],
    }
}
fn run(ctx: &Context, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        eprintln!("usage: rehearsal mcp");
        return ExitCode::from(2);
    }
    if let Err(e) = serve(ctx) {
        eprintln!("rehearsal mcp: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
fn serve(ctx: &Context) -> io::Result<()> {
    if client::running_server(&ctx.data).is_none() {
        let status = std::process::Command::new(std::env::current_exe()?)
            .arg("--data")
            .arg(&ctx.data)
            .arg("up")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(io::Error::other("server could not start"));
        }
    }
    let door = server::mcp::Door::new(&ctx.data, std::env::var("REHEARSAL_HANDOFF_SOURCE").ok())?
        .with_approvals(std::env::var_os("REHEARSAL_AGENT_APPROVALS").is_some());
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    // Requests that arrive while the person answers a question wait their turn.
    let mut waiting: VecDeque<Vec<u8>> = VecDeque::new();
    loop {
        let line = match waiting.pop_front() {
            Some(line) => line,
            None => match read_line(&mut input)? {
                Some(line) => line,
                None => break,
            },
        };
        let reply = {
            // A tool that needs the person's own answer asks the client, here, and reads
            // until the client answers that question.
            let mut ask = |question: &Value| -> Result<Value, String> {
                let failed = |e: io::Error| e.to_string();
                serde_json::to_writer(&mut output, question).map_err(|e| e.to_string())?;
                output.write_all(b"\n").map_err(failed)?;
                output.flush().map_err(failed)?;
                loop {
                    let Some(line) = read_line(&mut input).map_err(failed)? else {
                        return Err("The chat closed before you answered.".into());
                    };
                    let Ok(v) = serde_json::from_slice::<Value>(&line) else {
                        continue;
                    };
                    if v.get("method").is_none() && v["id"] == question["id"] {
                        return Ok(v);
                    }
                    if v["method"] == "notifications/cancelled" {
                        return Err("The question was cancelled.".into());
                    }
                    if v.get("method").is_some() && v.get("id").is_some() {
                        waiting.push_back(line);
                    }
                }
            };
            door.request(&line, &mut ask)
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// One line of at most 64 MiB, or `None` at the end of input.
fn read_line(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    const LIMIT: u64 = 64 << 20;
    let mut line = Vec::new();
    if std::io::Read::take(&mut *input, LIMIT).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.len() as u64 >= LIMIT {
        return Err(io::Error::other("request exceeds 64 MiB"));
    }
    Ok(Some(line))
}
