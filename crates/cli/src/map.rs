//! `rehearsal map` (issue 173): questions of the map, in the terminal. The server answers
//! them, as it answers the agent tools and the screen. This prints the answer.
use crate::intake::{finish, post};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use server::commands::{Command, CommandModule, Context};
use server::map::ask::{Ask, Question, SHAPES, Shape};

pub fn module() -> CommandModule {
    CommandModule {
        name: "map",
        commands: vec![Command {
            name: "map",
            about: "map find|about|links|path|top|quiet|leads|both-ways|passes-through … [--json]   Ask what is in World and how it is linked",
            hidden: false,
            run: |ctx, args| finish(map(ctx, args)),
        }],
    }
}

fn usage() -> String {
    let line = |s: &Shape| {
        let needs: String = s.needs.iter().map(|n| format!(" <{n}>")).collect();
        let takes: String = s.takes.iter().map(|n| format!(" [--{n} …]")).collect();
        format!(
            "  rehearsal map {}{needs}{takes} [--json]\n      {}",
            s.name.replace('_', "-"),
            s.about
        )
    };
    let lines: Vec<String> = SHAPES.iter().map(line).collect();
    format!("usage:\n{}", lines.join("\n"))
}

fn map(ctx: &Context, args: &[String]) -> Result<()> {
    let shape = args
        .first()
        .and_then(|name| Question::named(name))
        .map(Question::shape)
        .with_context(usage)?;
    let (ask, as_json) = read(shape, &args[1..])?;
    let answer = post(ctx, &format!("/map/{}", shape.name), json!(ask))?;
    if as_json {
        println!("{answer}");
    } else {
        print!("{}", words(&answer));
    }
    Ok(())
}

/// The words after the question are what it is about. `path` takes two names, so one of
/// more than a word is quoted. The others take all the words as one.
fn read(shape: &Shape, args: &[String]) -> Result<(Ask, bool)> {
    let (mut about, mut fields, mut as_json) = (vec![], vec![], false);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.strip_prefix("--") {
            Some("json") => as_json = true,
            Some(flag) => {
                ensure!(
                    shape.takes.contains(&flag),
                    "`map {}` has no --{flag}\n{}",
                    shape.name,
                    usage()
                );
                let value = args
                    .next()
                    .with_context(|| format!("--{flag} needs a value"))?;
                fields.push((flag.to_owned(), value.clone()));
            }
            None => about.push(arg.clone()),
        }
    }
    if shape.question != Question::Path && !about.is_empty() {
        about = vec![about.join(" ")];
    }
    ensure!(about.len() == shape.needs.len(), usage());
    let needs = shape.needs.iter().map(|n| (*n).to_owned());
    fields.extend(needs.zip(about));
    Ok((Ask::of(fields)?, as_json))
}

fn text<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or_default()
}

/// The day of a time, as UTC has it.
fn day<'a>(v: &'a Value, field: &str) -> &'a str {
    let at = text(v, field);
    at.get(..10).unwrap_or(at)
}

fn rows<'a>(v: &'a Value, field: &str) -> impl Iterator<Item = &'a Value> {
    v[field].as_array().into_iter().flatten()
}

fn records(v: &Value) -> String {
    let n = v["records"].as_u64().unwrap_or_default();
    format!("{n} record{}", if n == 1 { "" } else { "s" })
}

fn named(v: &Value) -> String {
    format!(
        "{} ({}, {})",
        text(v, "name"),
        text(v, "kind"),
        text(v, "id")
    )
}

fn found(v: &Value) -> String {
    let last = match day(v, "last") {
        "" => "no record".to_owned(),
        day => format!("last record {day}"),
    };
    let mut out = format!(
        "{} · {} · {last}\n    {}\n",
        named(v),
        text(v, "state"),
        text(v, "why")
    );
    let on: Vec<&str> = rows(v, "matched_on").filter_map(Value::as_str).collect();
    if !on.is_empty() {
        out.push_str(&format!("    Matches in its {}.\n", on.join(", ")));
    }
    out
}

/// How many records are behind a link: those with both ends, and those that hold what the
/// two have in common.
fn behind(v: &Value) -> String {
    let count = |v: &Value| v["records"].as_u64().unwrap_or_default();
    records(&json!({"records": count(v) + count(&v["common"])}))
}

fn tie(v: &Value) -> String {
    let arrow = match text(v, "known") {
        "confirmed" => "→",
        "assumed" => "⇢",
        _ => "–",
    };
    let label = text(v, "label");
    format!(
        "{} {arrow} {} · {label} · {} · {}\n",
        named(&v["from"]),
        named(&v["to"]),
        text(v, "known"),
        behind(v)
    )
}

fn words(a: &Value) -> String {
    // What it is about stays on this machine, and only its address is sent.
    if a.get("ask").is_none() {
        return format!("{}\n", text(a, "link"));
    }
    let mut out = format!("{}\n", text(a, "asked"));
    let (matched, withheld) = (
        a["matched"].as_u64().unwrap_or_default(),
        a["withheld"].as_u64().unwrap_or_default(),
    );
    if !a["entity"].is_null() {
        out.push_str(&found(&a["entity"]));
    }
    if !a["about"].is_null() {
        let about = &a["about"];
        for line in [text(&about["details"], "about"), text(about, "summary")] {
            if !line.is_empty() {
                out.push_str(&format!("    {line}\n"));
            }
        }
        for x in rows(&about["details"], "attributes") {
            if let Some(value) = x["value"].as_str() {
                let unit = x["unit"].as_str().map(|u| format!(" {u}"));
                out.push_str(&format!(
                    "  {} {value}{} · {}\n",
                    text(x, "name"),
                    unit.unwrap_or_default(),
                    text(x, "known")
                ));
            }
        }
        for x in rows(about, "statements") {
            let waits = if x["candidate"] == true {
                ", waits for evidence"
            } else {
                ""
            };
            out.push_str(&format!(
                "  {} · {}{waits} · {}\n",
                text(x, "text"),
                text(x, "known"),
                records(x)
            ));
        }
    }
    for x in rows(a, "entities") {
        out.push_str(&format!("  {}", found(x)));
    }
    for x in rows(a, "links") {
        out.push_str(&format!("  {}", tie(x)));
    }
    for (n, chain) in rows(a, "paths").enumerate() {
        out.push_str(&format!("  Path {}\n", n + 1));
        for x in chain.as_array().into_iter().flatten() {
            out.push_str(&format!("    {}", tie(x)));
        }
    }
    for x in rows(a, "leads") {
        let ends: Vec<String> = rows(x, "entities").map(named).collect();
        let name = x["name"].as_str().map_or(ends.join(" and "), str::to_owned);
        let said = match day(x, "said") {
            "" => String::new(),
            day => format!(" Its last statement is from {day}."),
        };
        out.push_str(&format!("  {name}\n    {}{said}\n", text(x, "why")));
    }
    for x in rows(a, "both_ways") {
        let last = match day(x, "last_exchange") {
            "" => "none recorded",
            day => day,
        };
        let mark = if x["one_way"] == true {
            " · One way"
        } else {
            ""
        };
        out.push_str(&format!(
            "  {} · You owe {} · They owe {} · Last exchange {last}{mark}\n",
            named(&x["entity"]),
            x["you_owe"],
            x["owed_to_you"]
        ));
    }
    for x in rows(a, "passes_through") {
        let count = &x["count"];
        let unit = if count == 1 { "pair" } else { "pairs" };
        out.push_str(&format!("  {} · {count} {unit}\n", named(&x["via"])));
        for pair in rows(x, "pairs") {
            out.push_str(&format!(
                "    {} and {} share no record.\n",
                named(&pair[0]["entity"]),
                named(&pair[1]["entity"])
            ));
            for side in pair.as_array().into_iter().flatten() {
                let n = &side["count"];
                let unit = if n == 1 { "record" } else { "records" };
                out.push_str(&format!(
                    "      With {} · {n} shared {unit}\n",
                    text(&side["entity"], "name")
                ));
                for e in rows(side, "records") {
                    out.push_str(&format!(
                        "        {} · {} · {} · {}\n",
                        day(e, "at"),
                        text(e, "kind"),
                        text(e, "source"),
                        text(e, "id")
                    ));
                }
            }
        }
    }
    for x in rows(a, "candidates") {
        out.push_str(&format!("  {}\n", named(x)));
    }
    if let Some(note) = a["note"].as_str() {
        out.push_str(&format!("{note}\n"));
    }
    let what = if a["about"].is_null() {
        "matched"
    } else {
        "links"
    };
    out.push_str(&format!("{matched} {what}.\n"));
    if withheld > 0 {
        out.push_str(&format!(
            "{withheld} kept on this machine, not shown here.\n"
        ));
    }
    out.push_str(&format!("{}\n", text(a, "address")));
    out
}
