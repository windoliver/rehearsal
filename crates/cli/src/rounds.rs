//! `rehearsal rounds`: a decision's comparison over a few rounds, as Compare's
//! "A few rounds" shows it. It calls the running server's route, starting the server first
//! if none runs, and only reads.
//!
//! - `rounds <situation> [--json]`: who did what in the runs, then for each move what came
//!   back by the next round and the share of runs that reaches the goal if you wait or
//!   make each next move from there, on the same runs. `--json` prints the route's answer
//!   unchanged, the same one your agent's `get_rounds` gets.
//!
//! Held back where Compare holds back its numbers, and where a person in the runs speaks
//! through a model that only this machine may use: then it prints the decision's address.
//! Each figure is a share of runs as played, never a chance, and no one is given a payoff.

use std::process::ExitCode;
use std::time::Duration;

use serde_json::Value;
use server::client;
use server::commands::{Command, CommandModule, Context};

pub fn module() -> CommandModule {
    CommandModule {
        name: "rounds",
        commands: vec![Command {
            name: "rounds",
            about: "rounds <situation> [--json]: a decision's comparison over a few rounds: who acts, what comes back, each next move",
            hidden: false,
            run: rounds,
        }],
    }
}

const USAGE: &str = "rehearsal rounds <situation> [--json]";

/// How long a read may take: it plays each next move on the comparison's runs.
const WAIT: Duration = Duration::from_secs(120);

fn usage() -> ExitCode {
    eprintln!("usage: {USAGE}");
    ExitCode::from(2)
}

fn rounds(ctx: &Context, args: &[String]) -> ExitCode {
    let mut json = false;
    let mut situation: Option<&str> = None;
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            s if !s.starts_with('-')
                && situation.is_none()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b)) =>
            {
                situation = Some(s)
            }
            _ => return usage(),
        }
    }
    let Some(id) = situation else {
        return usage();
    };
    let file = match crate::note::server(ctx) {
        Ok(f) => f,
        Err(why) => {
            eprintln!("rehearsal rounds: {why}");
            return ExitCode::FAILURE;
        }
    };
    let reply = match client::request(&file, "GET", &format!("/situations/{id}/rounds"), WAIT) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rehearsal rounds: the server did not answer: {e}");
            return ExitCode::FAILURE;
        }
    };
    let body: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
    if reply.status != 200 {
        let why = body["error"].as_str().unwrap_or("the server refused it");
        eprintln!("rehearsal rounds: {why}");
        return ExitCode::FAILURE;
    }
    if json {
        println!("{body}");
    } else {
        print!("{}", shown(&body));
    }
    ExitCode::SUCCESS
}

/// A share as Compare gives it: a percent to one decimal.
fn percent(v: &Value) -> String {
    format!("{}%", (v.as_f64().unwrap_or(0.0) * 1000.0).round() / 10.0)
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

/// The answer as lines: why it is held back, or the goal, who is involved, and each move
/// with what came back and each next move.
fn shown(body: &Value) -> String {
    if let Some(link) = body["link"].as_str() {
        return format!(
            "A person in these runs speaks through a model that only this machine may use. \
             Open the decision at {link}\n"
        );
    }
    if let Some(why) = body["withheld"].as_str().or(body["waiting"].as_str()) {
        return format!("{why}\n");
    }
    let r = &body["rounds"];
    let moves = r["moves"].as_array().cloned().unwrap_or_default();
    let total: u64 = moves.iter().filter_map(|m| m["runs"].as_u64()).sum();
    let mut out = format!(
        "Goal: {} · {}\nWho is involved:\n",
        text(&r["lead"]["question"]),
        text(&r["lead"]["outcome"])
    );
    for p in r["players"].as_array().into_iter().flatten() {
        let did: Vec<String> = p["did"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| format!("{} in {} of {total} runs", text(&d["event"]), d["runs"]))
            .collect();
        let did = if did.is_empty() {
            "did nothing in any run".to_owned()
        } else {
            did.join(" · ")
        };
        out.push_str(&format!("  {} · {did}\n", text(&p["entity"])));
    }
    if let Some(why) = r["unplayed"].as_str() {
        out.push_str(&format!("{why}\n"));
    }
    for m in &moves {
        let day = text(&m["next_at"]).get(..10).unwrap_or_default();
        out.push_str(&format!("{} · by {day}:\n", text(&m["choice"])));
        let runs = m["runs"].as_u64().unwrap_or(0);
        for x in m["responses"].as_array().into_iter().flatten() {
            let what = x["step"].as_str().unwrap_or("Nothing back yet");
            let k = (x["share"].as_f64().unwrap_or(0.0) * runs as f64).round();
            let next = x["next"].as_array().cloned().unwrap_or_default();
            if next.is_empty() {
                out.push_str(&format!(
                    "  {what} · {k} of {runs} runs · {} reach the goal\n",
                    percent(&x["wait"])
                ));
                continue;
            }
            out.push_str(&format!("  {what} · {k} of {runs} runs\n"));
            // As Compare marks it: the one way from here that most runs reach the goal by.
            let shares: Vec<f64> = std::iter::once(&x["wait"])
                .chain(next.iter().map(|n| &n["reached"]))
                .map(|v| v.as_f64().unwrap_or(0.0))
                .collect();
            let best = shares.iter().copied().fold(f64::MIN, f64::max);
            let alone = shares.iter().filter(|s| **s == best).count() == 1;
            let tag = |share: f64| {
                if alone && share == best {
                    " · most runs reach the goal"
                } else {
                    ""
                }
            };
            out.push_str(&format!(
                "    Wait · {} reach the goal{}\n",
                percent(&x["wait"]),
                tag(shares[0])
            ));
            for (n, share) in next.iter().zip(&shares[1..]) {
                let failed = n["failed"].as_u64().unwrap_or(0);
                let failed = if failed > 0 {
                    format!(" · {failed} runs failed")
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "    {} on {day} · {} reach the goal{failed}{}\n",
                    text(&n["choice"]),
                    percent(&n["reached"]),
                    tag(*share)
                ));
            }
        }
        let other = m["other"].as_u64().unwrap_or(0);
        if other > 0 {
            out.push_str(&format!("  Something else · {other} runs\n"));
        }
    }
    out.push_str(
        "Each figure is a share of these runs as played, not a chance. It gives no one a \
         payoff and changes no share or recommendation.\n",
    );
    out
}
