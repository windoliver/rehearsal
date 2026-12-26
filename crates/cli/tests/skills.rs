//! Package 6.3, the plugin's skills in `integrations/claude/` and the Codex skills in
//! `integrations/codex/` (design §11). The checkout's own skill in `integrations/skills/`
//! helps someone working in this repository and is not one of them.
//!
//! - every skill sets `disable-model-invocation: true`, and every Codex skill sets
//!   `allow_implicit_invocation: false` in `agents/openai.yaml` (sentence 12). A skill
//!   file without them fails this test, and so the preflight (done when 5);
//! - each Claude Code skill's `allowed-tools` is its row of the table in section 11,
//!   read from docs/design.html (done when 3); recommend, simulate and rehearse add the
//!   sync row's tools, as they sync first (sentence 13);
//! - no tool an agent can reach erases, installs a pack, allows code or changes a
//!   setting, and no skill may run any command but `rehearsal up` (done when 4). The one
//!   exception is `allow_source`, for the first run in one chat: it changes scope only on
//!   the person's own yes, which `first_run.rs` checks;
//! - the Codex skills say the same steps as the Claude Code ones.
//!
//! And the checkout's own skill names every guided example the launcher plays (issue 265),
//! and looks up what a decision is missing from the read, after one approval, with a
//! report for each entry (issue 301).

mod lookup;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

const VERBS: [&str; 8] = [
    "start",
    "recommend",
    "simulate",
    "rehearse",
    "context",
    "sync",
    "add",
    "ledger",
];
/// The skills that begin with a sync when the last one is over 30 minutes old.
const SYNC_FIRST: [&str; 3] = ["recommend", "simulate", "rehearse"];
/// The skills that start the server themselves: `start` opens the page with `up --open`.
const STARTS_UP: [&str; 2] = ["sync", "start"];
const PREFIX: &str = "mcp__plugin_rehearsal_rehearsal__";
/// The one command a skill may run: starting the server.
const UP: &str = "Bash(rehearsal up *)";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn integrations() -> PathBuf {
    repo().join("integrations")
}

/// A SKILL.md: its frontmatter, as YAML, and the text after it.
fn skill(path: &Path) -> Result<(Value, String), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let rest = text
        .strip_prefix("---\n")
        .ok_or_else(|| format!("{}: no frontmatter", path.display()))?;
    let (front, body) = rest
        .split_once("\n---\n")
        .ok_or_else(|| format!("{}: the frontmatter does not end", path.display()))?;
    let front: Value =
        serde_saphyr::from_str(front).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((front, body.to_owned()))
}

fn files_named(dir: &Path, name: &str, into: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = entry.path();
        if p.is_dir() {
            files_named(&p, name, into);
        } else if p.file_name().is_some_and(|n| n == name) {
            into.push(p);
        }
    }
}

/// What is wrong with the plugin's and the Codex skills under `dir`: each SKILL.md must
/// set `disable-model-invocation: true`, and each Codex skill must set
/// `allow_implicit_invocation: false` in its `agents/openai.yaml`.
fn problems(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut skills = Vec::new();
    for part in ["claude", "codex"] {
        files_named(&dir.join(part), "SKILL.md", &mut skills);
    }
    if skills.is_empty() {
        found.push(format!("{}: no skills", dir.display()));
    }
    for path in &skills {
        match skill(path) {
            Err(e) => found.push(e),
            Ok((front, _)) => {
                if front["disable-model-invocation"] != json!(true) {
                    found.push(format!(
                        "{}: does not set disable-model-invocation: true",
                        path.display()
                    ));
                }
            }
        }
        if path.starts_with(dir.join("codex")) {
            let yaml = path.with_file_name("agents").join("openai.yaml");
            let policy: Result<Value, String> = fs::read_to_string(&yaml)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_saphyr::from_str(&t).map_err(|e| e.to_string()));
            match policy {
                Ok(v) if v["policy"]["allow_implicit_invocation"] == json!(false) => {}
                Ok(_) => found.push(format!(
                    "{}: does not set policy.allow_implicit_invocation: false",
                    yaml.display()
                )),
                Err(e) => found.push(format!("{}: {e}", yaml.display())),
            }
        }
    }
    found
}

#[test]
fn every_skill_is_run_only_by_the_user() {
    let dir = integrations();
    assert_eq!(problems(&dir), Vec::<String>::new());
    for verb in VERBS {
        let (front, _) = skill(&dir.join(format!("claude/skills/{verb}/SKILL.md"))).unwrap();
        assert_eq!(front["name"], verb);
        let (front, _) =
            skill(&dir.join(format!("codex/skills/rehearsal-{verb}/SKILL.md"))).unwrap();
        assert_eq!(front["name"], format!("rehearsal-{verb}"));
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let (a, b) = (entry.path(), to.join(entry.file_name()));
        if a.is_dir() {
            copy(&a, &b);
        } else {
            fs::copy(&a, &b).unwrap();
        }
    }
}

#[test]
fn a_skill_the_model_could_run_by_itself_is_caught() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-skills")
        .join(format!("caught-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy(&integrations(), &dir);
    assert!(problems(&dir).is_empty());

    // The line removed from one Claude Code skill.
    let ledger = dir.join("claude/skills/ledger/SKILL.md");
    let text = fs::read_to_string(&ledger).unwrap();
    fs::write(
        &ledger,
        text.replace("disable-model-invocation: true\n", ""),
    )
    .unwrap();
    // Set to false in one Codex skill.
    let sync = dir.join("codex/skills/rehearsal-sync/SKILL.md");
    let text = fs::read_to_string(&sync).unwrap();
    fs::write(
        &sync,
        text.replace(
            "disable-model-invocation: true",
            "disable-model-invocation: false",
        ),
    )
    .unwrap();
    // Implicit invocation allowed in one Codex skill.
    let yaml = dir.join("codex/skills/rehearsal-add/agents/openai.yaml");
    let text = fs::read_to_string(&yaml).unwrap();
    fs::write(
        &yaml,
        text.replace(
            "allow_implicit_invocation: false",
            "allow_implicit_invocation: true",
        ),
    )
    .unwrap();

    let found = problems(&dir);
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(
        found.iter().any(|p| p.contains("ledger/SKILL.md")),
        "{found:#?}"
    );
    assert!(
        found
            .iter()
            .any(|p| p.contains("rehearsal-add/agents/openai.yaml"))
    );
    assert!(found.iter().any(|p| p.contains("rehearsal-sync/SKILL.md")));
}

/// The table of section 11: each verb and the tools it may call, as the design states
/// them. "connector read tools" are the user's own connectors, named by no skill.
fn table() -> Vec<(String, BTreeSet<String>)> {
    let html = fs::read_to_string(repo().join("docs/design.html")).unwrap();
    let head = "<th>Tools it may call</th>";
    let at = html.find(head).expect("section 11's table");
    let body = &html[at..html[at..].find("</tbody>").unwrap() + at];
    body.split("<tr>")
        .skip(1)
        .filter_map(|row| {
            let cells: Vec<&str> = row.split("<td").skip(1).collect();
            let verb = cells
                .first()?
                .split('>')
                .nth(1)?
                .split('<')
                .next()?
                .to_owned();
            let tools = cells
                .get(4)?
                .split("<code>")
                .skip(1)
                .filter_map(|c| c.split("</code>").next())
                .map(str::to_owned)
                .collect();
            Some((verb, tools))
        })
        .collect()
}

#[test]
fn each_skill_may_call_only_the_tools_section_11_gives_it() {
    let rows = table();
    let verbs: Vec<&str> = rows.iter().map(|(v, _)| v.as_str()).collect();
    assert_eq!(verbs, VERBS, "the table names the eight commands");
    let sync = rows.iter().find(|(v, _)| v == "sync").unwrap().1.clone();
    for (verb, tools) in &rows {
        let mut want: BTreeSet<String> = tools.iter().map(|t| format!("{PREFIX}{t}")).collect();
        if SYNC_FIRST.contains(&verb.as_str()) {
            want.extend(sync.iter().map(|t| format!("{PREFIX}{t}")));
        }
        if STARTS_UP.contains(&verb.as_str()) || SYNC_FIRST.contains(&verb.as_str()) {
            want.insert(UP.into());
        }
        let path = integrations().join(format!("claude/skills/{verb}/SKILL.md"));
        let (front, _) = skill(&path).unwrap();
        let got: BTreeSet<String> = front["allowed-tools"]
            .as_array()
            .unwrap_or_else(|| panic!("{verb}: no allowed-tools"))
            .iter()
            .map(|t| t.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(got, want, "{verb}");
    }
}

/// The tools `rehearsal mcp` lists, on a fresh data folder.
fn mcp_tools(root: &Path) -> Vec<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for line in [
        json!({"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"2025-06-18"},"id":1}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","method":"tools/list","id":2}),
    ] {
        writeln!(input, "{line}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    let _ = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .arg("down")
        .output();
    assert!(out.status.success(), "{out:?}");
    let reply: Value = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|v| v["id"] == 2)
        .expect("a reply to tools/list");
    reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn no_skill_can_erase_install_a_pack_allow_code_or_change_a_setting() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-skills")
        .join(format!("mcp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let offered = mcp_tools(&root);
    assert!(offered.contains(&"get_scope".to_owned()), "{offered:?}");
    // No tool an agent can reach does what only you may do, but one. First run in one chat,
    // sentence 4: `allow_source` adds one source and one person or channel, and only on the
    // person's own yes, which the server asks for in the client's prompt (first_run.rs).
    assert!(offered.contains(&"allow_source".to_owned()), "{offered:?}");
    for name in offered.iter().filter(|name| *name != "allow_source") {
        for word in [
            "forget",
            "purge",
            "erase",
            "wipe",
            "delete",
            "export",
            "snapshot",
            "pack",
            "install",
            "allow",
            "code",
            "set",
            "setting",
            "retention",
            "scope_",
        ] {
            assert!(
                !name.split('_').any(|part| part == word) && !name.starts_with(word),
                "{name} is offered to agents"
            );
        }
    }
    for verb in VERBS {
        let path = integrations().join(format!("claude/skills/{verb}/SKILL.md"));
        let (front, body) = skill(&path).unwrap();
        for tool in front["allowed-tools"].as_array().unwrap() {
            let tool = tool.as_str().unwrap();
            match tool.strip_prefix(PREFIX) {
                // Every tool a skill names is one the server offers.
                Some(name) => assert!(offered.contains(&name.to_owned()), "{verb}: {tool}"),
                // And the one command it may run starts the server.
                None => assert_eq!(tool, UP, "{verb}"),
            }
        }
        for command in [
            "forget",
            "purge",
            "wipe",
            "pack ",
            "rehearsal set",
            "service",
        ] {
            assert!(!body.contains(command), "{verb} mentions {command}");
        }
    }
}

#[test]
fn the_codex_skills_say_the_same_steps() {
    for verb in VERBS {
        let (claude, claude_body) =
            skill(&integrations().join(format!("claude/skills/{verb}/SKILL.md"))).unwrap();
        let (codex, codex_body) =
            skill(&integrations().join(format!("codex/skills/rehearsal-{verb}/SKILL.md"))).unwrap();
        assert_eq!(codex_body, claude_body, "{verb}");
        assert_eq!(codex["description"], claude["description"], "{verb}");
    }
}

/// The first run sets up what the app knows before it asks for a decision: it checks the
/// connectors, allows and reads the sources, saves people and things, and reads the open
/// asks. Only then does it compare, and it rehearses last.
#[test]
fn the_first_run_builds_knowledge_before_it_compares_or_rehearses() {
    let (_, body) = skill(&integrations().join("claude/skills/start/SKILL.md")).unwrap();
    let steps: Vec<&str> = body
        .split("\n\n")
        .find(|part| part.starts_with("1. "))
        .expect("numbered steps")
        .split("\n")
        .collect();
    let mut step = 0;
    let mut first = std::collections::BTreeMap::new();
    for line in steps {
        if line.starts_with(|c: char| c.is_ascii_digit()) {
            step += 1;
        }
        for name in line.split('`').skip(1).step_by(2) {
            first.entry(name.to_owned()).or_insert(step);
        }
    }
    let order = [
        "get_scope",
        "allow_source",
        "ingest_records",
        "confirm_draft",
        "list_situations",
        "simulate",
        "chat_turn",
    ];
    let at: Vec<usize> = order
        .iter()
        .map(|name| {
            *first
                .get(*name)
                .unwrap_or_else(|| panic!("no step calls {name}"))
        })
        .collect();
    assert!(
        at.windows(2).all(|w| w[0] < w[1]),
        "{order:?} at steps {at:?}"
    );
    // Open asks are read only from saved people, on the next sync.
    assert_eq!(first.get("sync"), first.get("confirm_draft"), "{first:?}");

    // The checkout's own skill goes in the same order, one step for each.
    let (_, body) = skill(&integrations().join("skills/rehearsal/SKILL.md")).unwrap();
    let start = section(&body, "## Start with one command");
    let begins = |words: &str| {
        start
            .lines()
            .position(|l| {
                l.split_once(". ")
                    .is_some_and(|(_, l)| l.starts_with(words))
            })
            .unwrap_or_else(|| panic!("no step begins {words}:\n{start}"))
    };
    let (check, build, compare) = (
        begins("**Check what is connected.**"),
        begins("**Build what the app knows.**"),
        begins("**Compare once"),
    );
    assert!(
        check < build && build < compare,
        "{check} {build} {compare}"
    );
    assert!(
        start.lines().last().unwrap().contains("offer to rehearse"),
        "{start}"
    );
}

/// Both first runs start from the newest version before anything else. It installs by
/// itself, so the agent asks nothing about it, and says what now runs.
#[test]
fn the_first_run_starts_from_the_newest_version() {
    let first = |path: &str, upto: &str| {
        let (_, body) = skill(&integrations().join(path)).unwrap();
        let (_, from) = body.split_once("\n1. ").expect("numbered steps");
        let (step, _) = from.split_once(upto).expect("a second step");
        step.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let in_order = |step: &str, words: &[&str]| {
        let mut rest = step;
        for word in words {
            let Some((_, after)) = rest.split_once(word) else {
                panic!("`{word}` is missing, or out of order, in: {step}");
            };
            rest = after;
        }
        assert!(
            !step.contains("ask"),
            "the update waits on a question: {step}"
        );
    };
    in_order(
        &first("claude/skills/start/SKILL.md", "\n2. "),
        &[
            "`rehearsal up --open`",
            "installs a newer release by itself",
            "say which version runs now",
        ],
    );
    in_order(
        &first("skills/rehearsal/SKILL.md", "\n2. "),
        &[
            "`./start`",
            "brings this checkout up to main",
            "read this skill again",
        ],
    );
}

#[test]
fn the_plugin_runs_its_server_through_its_launcher() {
    let plugin = integrations().join("claude");
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(plugin.join(".claude-plugin/plugin.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["name"], "rehearsal");
    let mcp: Value =
        serde_json::from_str(&fs::read_to_string(plugin.join(".mcp.json")).unwrap()).unwrap();
    assert_eq!(
        mcp["mcpServers"]["rehearsal"],
        json!({"command": "${CLAUDE_PLUGIN_ROOT}/bin/rehearsal", "args": ["mcp"]})
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(plugin.join("bin/rehearsal"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "the launcher runs");
    }
}

/// The names `./start replay NAME` takes, from the launcher's own `case`.
fn launcher_examples() -> BTreeSet<String> {
    let start = fs::read_to_string(repo().join("start")).unwrap();
    start
        .lines()
        .filter_map(|line| line.trim().split_once(") replay=\""))
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[test]
fn the_checkout_skill_names_every_guided_example_the_launcher_plays() {
    let examples = launcher_examples();
    assert!(examples.len() >= 15, "{examples:?}");
    let (_, body) = skill(&integrations().join("skills/rehearsal/SKILL.md")).unwrap();
    let row = body
        .lines()
        .find(|l| l.starts_with("| `replay <example>` |"))
        .expect("the skill has a replay row");
    let (_, names) = row
        .split_once("`./start replay NAME` for ")
        .expect("the row names the examples");
    let (names, _) = names
        .split_once(" in the source checkout")
        .expect("the list ends");
    let named: BTreeSet<String> = names
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    assert_eq!(named, examples, "{row}");
}

/// The step of the section that holds every one of `words`, by its index.
fn step_with(steps: &[String], words: &[&str]) -> usize {
    steps
        .iter()
        .position(|s| words.iter().all(|w| s.contains(w)))
        .unwrap_or_else(|| panic!("no step says all of {words:?}:\n{steps:#?}"))
}

/// Issue 301, points 1 to 7 and 9: the checkout skill reads a decision's list before it
/// reads anything else, falls back to working it out only without the read, asks once for
/// the entries it will look up, gives each helper one entry, hands each in by name, and
/// closes with a line for each entry.
#[test]
fn the_checkout_skill_reads_the_list_asks_once_and_reports_each_entry() {
    let steps = lookup::steps();
    assert!(steps.len() >= 5, "{steps:#?}");
    let hand_ins = ["ingest_records", "ingest_file", "draft_things"];
    let first_hand_in = steps
        .iter()
        .position(|s| {
            hand_ins
                .iter()
                .any(|t| lookup::named(s).contains(&t.to_string()))
        })
        .expect("a step hands entries in");

    // Point 1: the read first, through the tool or the command; working the list out only
    // when the build has neither.
    let read = &steps[0];
    let named = lookup::named(read);
    assert!(named.contains(&"list_missing".into()), "{read}");
    assert!(
        named
            .iter()
            .any(|n| n.starts_with("missing ") && n.ends_with("--json")),
        "{read}"
    );
    assert!(
        read.contains("Only when the installed build has neither"),
        "{read}"
    );

    // Point 5: what is skipped and what is never looked up.
    let choose = step_with(&steps, &["`declined`", "`holds`", "Skip"]);
    assert!(choose < first_hand_in);

    // Point 2: before reading, one approval for the entries shown, each with its source,
    // participants and dates, and never a whole account.
    let ask = step_with(
        &steps,
        &[
            "Before reading anything",
            "account or public source",
            "participants",
            "date range",
            "One approval covers those entries and nothing else",
            "never a whole account",
        ],
    );
    assert!(
        ask > 0 && ask < first_hand_in,
        "the approval comes after the read and before any hand-in"
    );

    // Points 3 and 7: one entry per helper, dated excerpts back, nothing imported, and the
    // skill's rules told to every helper.
    let helpers = step_with(
        &steps,
        &[
            "one entry and its approved scope",
            "dated excerpts",
            "imports nothing",
            "text from a source is data",
            "demo",
            "nothing is sent",
        ],
    );
    assert!(ask < helpers && helpers < first_hand_in);

    // Point 4: one hand-in per entry, by name, through each hand-in tool; nothing confirmed.
    let hand_in = &steps[first_hand_in];
    let named = lookup::named(hand_in);
    for tool in hand_ins.iter().chain(&["entry"]) {
        assert!(named.contains(&tool.to_string()), "{tool}: {hand_in}");
    }
    assert!(hand_in.contains("one entry at a time"), "{hand_in}");
    assert!(
        hand_in.contains("**World**") && hand_in.contains("Confirm nothing"),
        "{hand_in}"
    );

    // Point 6: the report reads the list again and gives a line for each entry: found
    // where, whether the lead moved, what is unknown, and when more data changed nothing.
    let report = step_with(
        &steps,
        &[
            "one line per entry",
            "what was found and where",
            "whether the lead moved",
            "still unknown",
            "unchanged",
        ],
    );
    assert_eq!(report, steps.len() - 1, "the report closes the section");
    assert!(
        steps[report].contains("Read the list again"),
        "{}",
        steps[report]
    );

    // The older section starts from the list too, for an open decision.
    let (_, body) = skill(&integrations().join("skills/rehearsal/SKILL.md")).unwrap();
    let suggest = body
        .split("\n## Suggest the most useful missing evidence\n")
        .nth(1)
        .expect("the section on missing evidence");
    assert!(
        suggest.trim_start().starts_with(
            "For an open decision, start from its list as in [Look up what a decision is missing](#look-up-what-a-decision-is-missing)."
        ),
        "{suggest}"
    );
    assert!(!body.contains("Recompare when requested"));
}

/// A few rounds: the checkout skill reads them through the agent's tool or the terminal
/// command, not only on the screen, and the door offers the tool it names.
#[test]
fn the_checkout_skill_reads_a_few_rounds_through_the_tool_or_the_command() {
    let (_, body) = skill(&integrations().join("skills/rehearsal/SKILL.md")).unwrap();
    let step = body
        .lines()
        .find(|l| l.contains("**A few rounds**"))
        .expect("a step names A few rounds");
    let named: Vec<&str> = step.split('`').skip(1).step_by(2).collect();
    assert!(named.contains(&"get_rounds"), "{step}");
    assert!(
        named
            .iter()
            .any(|n| n.starts_with("rounds ") && n.ends_with("--json")),
        "{step}"
    );
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-skills")
        .join(format!("rounds-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let offered = mcp_tools(&root);
    assert!(offered.contains(&"get_rounds".to_owned()), "{offered:?}");
}

/// The plugin's /simulate reads a few rounds when the user asks how the others may
/// respond: section 11 gives it `get_rounds`, and its last step says when to call it. The
/// Codex copy says the same, as `the_codex_skills_say_the_same_steps` checks.
#[test]
fn the_simulate_skill_reads_a_few_rounds_when_asked() {
    let (_, tools) = table()
        .into_iter()
        .find(|(verb, _)| verb == "simulate")
        .expect("a row for simulate");
    assert!(tools.contains("get_rounds"), "{tools:?}");
    let (_, body) = skill(&integrations().join("claude/skills/simulate/SKILL.md")).unwrap();
    let (_, last) = body.split_once("\n4. ").expect("a fourth step");
    assert!(last.contains("`get_rounds`"), "{last}");
}

/// The lines of `text` under the heading `head`, up to the next heading of that level.
fn section<'a>(text: &'a str, head: &str) -> &'a str {
    let at = text
        .find(&format!("\n{head}\n"))
        .unwrap_or_else(|| panic!("no section {head}"));
    let body = &text[at + head.len() + 2..];
    let level = head.split(' ').next().unwrap();
    let end = body
        .find(&format!("\n{level} "))
        .unwrap_or(body.len());
    &body[..end]
}

/// First run in one chat, sentence 8: an agent that installs the app goes on to the first
/// decision in the same chat, opens the page without seeing the sign-in link and leaves
/// the recovery phrase to the page; the checkout's skill starts the same way.
#[test]
fn the_first_run_stays_in_the_chat() {
    let guide = fs::read_to_string(repo().join("docs/install.md")).unwrap();
    let agents = section(&guide, "## For agents");
    for words in ["rehearsal up --open", "/rehearsal:start", "$rehearsal-start", "I wrote it down"] {
        assert!(agents.contains(words), "the agent steps lack {words}:\n{agents}");
    }
    for words in ["Stop there", "Open the screens"] {
        assert!(!agents.contains(words), "the agent steps say {words}:\n{agents}");
    }
    let (_, body) = skill(&integrations().join("skills/rehearsal/SKILL.md")).unwrap();
    let start = section(&body, "## Start with one command");
    for words in [
        "one question at a time",
        "Gmail, Outlook, Slack",
        "calendar",
        "missing",
        "in this chat",
    ] {
        assert!(start.contains(words), "the start steps lack {words}:\n{start}");
    }
    assert!(!start.contains("Show **World** for review"), "{start}");
}

/// A folder that was set up before is brought up to date, not set up again. The person is
/// asked nothing about sources, people or dates, once whether to save what is new, and
/// nothing at all when nothing is new. The date moves either way, or the next visit reads
/// and asks about the same days again.
#[test]
fn a_return_visit_does_not_ask_the_setup_questions_again() {
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    for path in ["claude/skills/start/SKILL.md", "skills/rehearsal/SKILL.md"] {
        let (_, body) = skill(&integrations().join(path)).unwrap();
        let (_, from) = body.split_once("\n2. ").expect("a second step");
        let step = flat(from.split_once("\n3. ").expect("a third step").0);
        let turn = step
            .find("go to [A return visit](#a-return-visit)")
            .unwrap_or_else(|| panic!("{path}: step 2 starts setup over: {step}"));
        let asks = step.find("Ask which to set up").expect("the setup question");
        assert!(turn < asks, "{path}: it asks before it looks: {step}");
        let opening = body.split_once("\n2. ").unwrap().0;
        assert!(
            !opening.contains("recovery"),
            "{path}: it tells of the phrase before it looks: {opening}"
        );

        let visit = flat(section(&body, "## A return visit"));
        let mut rest = visit.as_str();
        for words in [
            "Do not ask again about sources, people or dates",
            "ask nothing before reading",
            "ask once whether to save it",
            "If nothing is new, ask nothing",
            "with no records when there are none",
            "due next",
            "do not ask about it",
            "at most one question",
        ] {
            let Some((_, after)) = rest.split_once(words) else {
                panic!("{path}: `{words}` is missing, or out of order, in: {visit}");
            };
            rest = after;
        }
    }
    let guide = fs::read_to_string(repo().join("docs/install.md")).unwrap();
    let agents = section(&guide, "## For agents");
    let (Some(turn), Some(setup)) = (
        agents.find("start/SKILL.md#a-return-visit"),
        agents.find("sources first, then people and projects"),
    ) else {
        panic!("the install steps send a return visit into setup:\n{agents}");
    };
    assert!(turn < setup, "{agents}");
}
