//! #32. Exercise both representations on the actual stdio transport, including
//! saved IDs after each activation and a restart. All replies are stored fixtures.
#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;
#[path = "../../advisor/tests/rehearse_support/mod.rs"]
mod rehearse_support;

use advisor::rehearse::{Voice, Wire};
use fidelity_support::{days, prompts, t0};
use rehearse_support::{ASSUMED, HOSTED, LOCAL, SEND_DRAFT, Wired, fixture, leaks, served, writer};
use schedule::ManualClock;
use serde_json::{Value, json};
use server::{Bind, Options};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, OnceLock},
};
use store::Db;

static WIRED: OnceLock<Wired> = OnceLock::new();
struct Voiced;
impl Wire for Voiced {
    fn voice(_: &Db) -> Option<Box<dyn Voice + '_>> {
        Some(Box::new(WIRED.get().unwrap()))
    }
    fn writer(db: &Db) -> Option<gateway::Gateway> {
        Some(writer(db, &Arc::default()))
    }
}

fn rpc(root: &Path, request: Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input,r#"{{"jsonrpc":"2.0","method":"initialize","params":{{"protocolVersion":"2025-06-18"}},"id":1}}"#).unwrap();
    writeln!(
        input,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();
    writeln!(input, "{request}").unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let lines: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0]["result"]["capabilities"]["tools"].is_object());
    assert_eq!(lines[1]["id"], "second");
    lines[1]["result"].clone()
}
fn call(root: &Path, name: &str, args: Value) -> Value {
    rpc(
        root,
        json!({"jsonrpc":"2.0","id":"second","method":"tools/call","params":{"name":name,"arguments":args}}),
    )
}
fn both(out: Value) -> Value {
    assert_ne!(out["isError"], true, "{out}");
    let v = &out["structuredContent"];
    assert!(v.is_object(), "{out}");
    let text = out["content"][0]["text"].as_str().unwrap();
    if let Some(link) = v["link"].as_str() {
        assert_eq!(text, link);
        assert_eq!(v, &json!({"link":link}));
    } else {
        assert_eq!(&serde_json::from_str::<Value>(text).unwrap(), v);
    }
    v.clone()
}

#[test]
fn stdio_rechecks_practice_saved_turns_and_local_only_on_every_read() {
    let root = served("mcp-gate", HOSTED);
    let wired = WIRED.get_or_init(|| Wired::new(Arc::new(fixture("A"))));
    let clock = Arc::new(ManualClock::new(t0().plus(days(1))));
    let serve = || {
        let options = Options::new(&root, "test")
            .clock(clock.clone())
            .routes(vec![
                server::core_routes(),
                server::mcp::routes::<Voiced>(),
                server::simulate::routes::<ingest::Unwired>(),
                server::rehearse::routes::<ingest::Unwired, Voiced>(),
            ]);
        let Bind::Bound(bound) = server::bind(options).unwrap() else {
            panic!()
        };
        bound.publish().unwrap()
    };
    let running = serve();
    let chat = |person| {
        both(call(
            &root,
            "chat_turn",
            json!({"person":person,"draft":"Can we move the launch soon?"}),
        ))
    };
    for person in ["dee", "cal"] {
        let v = chat(person);
        assert_eq!(v["mode"], "practice", "{v}");
        assert!(v.to_string().contains("Timing") || v.to_string().contains("timing"));
        assert!(leaks(&v.to_string()).is_empty());
    }
    assert_eq!(wired.replies.calls(), 0);
    let v = chat("ann");
    let id = v["rehearsal"].as_str().unwrap();
    assert_eq!(
        v["turns"][0]["reply"]["predictions"]["seeds"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    // A genuine completed run set. Supply the recorded voice attribution
    // and a distinctive cached summary as if the pack had used a voice.
    let job = both(call(
        &root,
        "simulate",
        json!({"subject":"ann",
        "choices":["people/person_send_now","people/person_do_nothing"],
        "runs":{"first":4,"max":4}}),
    ))["job"]
        .clone();
    let cached = |name| both(call(&root, name, json!({"job":job})));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while cached("job_status")["state"] != "done" {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let db = Db::open(&root).unwrap();
    db.write_sql(|tx|{
        let job=job.as_str().unwrap();
        let said=json!([{"entity":"ann","trigger":"message","at":t0(),"does":"nothing","key":"stored",
            "model":"invented","prompt":"A","cached":true,"cites":[]}]);
        assert!(tx.execute("UPDATE advisor_runs SET said=?2 WHERE job=?1",[job,&said.to_string()])?>0);
        assert_eq!(tx.execute("UPDATE advisor_run_sets SET result=json_set(result, '$.words', json_array('Stored reply in cache')) WHERE job=?1",[job])?,1);
        Ok(())
    }).unwrap();
    drop(db);
    for name in ["job_status", "get_run"] {
        let v = cached(name);
        assert!(v.to_string().contains("Stored reply in cache"), "{v}");
    }
    let saved = || {
        [
            both(call(&root, "get_run", json!({"rehearsal":id,"turn":1}))),
            both(call(&root, "job_status", json!({"job":id}))),
            both(call(&root, "chat_turn", json!({"rehearsal":id}))),
        ]
    };
    for v in saved() {
        assert!(v.to_string().contains("Stored reply"), "{v}");
    }
    fs::write(root.join("settings.toml"), LOCAL).unwrap();
    for v in saved()
        .into_iter()
        .chain([chat("ann"), cached("job_status"), cached("get_run")])
    {
        assert!(v["link"].as_str().unwrap().ends_with("/chat/ann"));
    }
    fs::write(root.join("settings.toml"), HOSTED).unwrap();
    let check = || {
        for name in ["job_status", "get_run"] {
            let v = cached(name);
            assert!(
                v["withheld"].is_string() && v.get("words").is_none() && v.get("choices").is_none(),
                "{v}"
            );
        }
        for raw in saved().into_iter().chain([chat("ann")]) {
            assert!(leaks(&raw.to_string()).is_empty(), "{raw}");
            assert!(
                raw["mode"] == "practice" || raw["reply"]["behavioural"] == "withheld",
                "{raw}"
            );
        }
        assert_eq!(wired.replies.calls(), 20);
    };
    for (day, step) in [(2, "B"), (3, "C"), (4, "A")] {
        clock.set(t0().plus(days(day)));
        wired.set(prompts(step));
        check();
    }
    running.stop();
    let running = serve();
    check();
    running.stop();
}

// Issue #132, sentence 5: the agent door returns the same first draft for a situation
// and a choice as the page gets, and only the link for a local-only folder.
#[test]
fn first_draft_gives_an_agent_the_pages_words_and_a_local_only_folder_the_link() {
    use advisor::rehearse::{Channel, Rehearse};
    use schedule::Clock;
    let root = served("mcp-first-draft", HOSTED);
    WIRED.get_or_init(|| Wired::new(Arc::new(fixture("A"))));
    let clock = Arc::new(ManualClock::new(t0().plus(days(1))));
    let world = rehearse_support::world();
    let s = advisor::situations::Advisor::new(&Db::open(&root).unwrap(), &world, Vec::new())
        .unwrap()
        .describe(
            "Ann asked for the launch dates in writing",
            Some(&kernel::nouns::EntityId::new("ann")),
            clock.now(),
        )
        .unwrap();
    let options = Options::new(&root, "test")
        .clock(clock.clone())
        .routes(vec![
            server::core_routes(),
            server::mcp::routes::<Voiced>(),
            server::rehearse::routes::<ingest::Unwired, Voiced>(),
        ]);
    let Bind::Bound(bound) = server::bind(options).unwrap() else {
        panic!()
    };
    let running = bound.publish().unwrap();
    let args = json!({"situation": s.id, "choice": "people/person_send_now"});
    let v = both(call(&root, "first_draft", args.clone()));
    assert_eq!(v["draft"], SEND_DRAFT, "{v}");
    assert_eq!(v["assumed"], json!(ASSUMED), "{v}");
    assert_eq!(v["basis"], "suggestion", "{v}");
    // What the page is given for the same situation and choice.
    let db = Db::open(&root).unwrap();
    let page = Rehearse::open(&db, &world, None)
        .unwrap()
        .first_draft(
            Some(&writer(&db, &Arc::default())),
            &s.id,
            &kernel::nouns::ChoiceTemplateId::new("people/person_send_now"),
            Channel::Message,
            clock.now(),
        )
        .unwrap();
    assert_eq!(v, serde_json::to_value(&page).unwrap());
    // A caller cannot choose the page's door.
    let mut paged = args.clone();
    paged["door"] = json!("page");
    assert_eq!(call(&root, "first_draft", paged)["isError"], true);
    fs::write(root.join("settings.toml"), LOCAL).unwrap();
    let v = both(call(&root, "first_draft", args));
    let link = v["link"].as_str().unwrap();
    assert!(
        link.ends_with(&format!(
            "/chat/ann?situation={}&choice=people%2Fperson_send_now",
            s.id
        )),
        "{v}"
    );
    running.stop();
}

// Issue #232, sentence 3: the agent door returns the draft confirmed for a situation, or
// says there is none, and for a local-only folder gives the page's link alone.
#[test]
fn get_confirmed_draft_gives_an_agent_the_confirmed_words_or_the_page() {
    use kernel::api::{LogId, Row, Store};
    use kernel::nouns::{ChoiceTemplateId, EntityId, Event, Value as Field};
    use schedule::Clock;
    let root = served("mcp-confirmed-draft", HOSTED);
    let clock = Arc::new(ManualClock::new(t0().plus(days(1))));
    let world = rehearse_support::world();
    let db = Db::open(&root).unwrap();
    // Ann's message, as an importer stores it, and the ask the app read off it.
    let at = clock.now().plus(kernel::nouns::Span(-3 * 86_400));
    let text = |s: &str| Field::Text(s.to_owned());
    let mut message = Event::draft(
        "message",
        at,
        vec![],
        [
            ("sender_id", text("ann")),
            ("recipients", text(r#"{"to":["sam"],"cc":[]}"#)),
            ("thread_id", text("launch")),
            ("body_text", text("Could you send me the launch dates?")),
            ("is_from_self", Field::Bool(false)),
            (
                "seen_via",
                text(r#"[{"source":"mail","account_id":"sam","native_id":"m-1"}]"#),
            ),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .into(),
    );
    message.id = "m-1".into();
    message.recorded_at = clock.now();
    let cursor = kernel::api::Cursor {
        source: kernel::nouns::SourceId::new("mail"),
        position: "1".into(),
        watermark: clock.now(),
    };
    db.append(
        LogId::Observed,
        clock.now(),
        &[Row::Event(message)],
        Some(&cursor),
    )
    .unwrap();
    let pack = rehearse_support::pack_dir();
    let pack = kernel::schema::load_pack(&pack, &[]).unwrap();
    let (templates, problems) = advisor::triggers::load(&[pack]);
    assert!(problems.is_empty(), "{problems:?}");
    let a = advisor::situations::Advisor::new(&db, &world, templates).unwrap();
    a.pass(clock.now()).unwrap();
    let all = a.situations().unwrap();
    let s = all
        .iter()
        .find(|s| s.subject == EntityId::new("ann"))
        .unwrap_or_else(|| panic!("Ann's ask raised a situation: {all:?}"));
    let options = Options::new(&root, "test")
        .clock(clock.clone())
        .routes(vec![
            server::core_routes(),
            server::mcp::routes::<Voiced>(),
            server::confirmed_draft::routes(),
        ]);
    let Bind::Bound(bound) = server::bind(options).unwrap() else {
        panic!()
    };
    let running = bound.publish().unwrap();
    let args = json!({ "situation": s.id });
    let none = call(&root, "get_confirmed_draft", args.clone());
    let none = &none["structuredContent"];
    assert!(none["draft"].is_null(), "{none}");
    assert!(
        none["why"]
            .as_str()
            .unwrap()
            .contains("only you can confirm"),
        "{none}"
    );
    let page = format!("http://127.0.0.1:{}/s/{}", running.info().port, s.id);
    assert_eq!(none["page"], page.as_str(), "{none}");

    let words = "The launch dates are 4 and 11 May.";
    let choice = ChoiceTemplateId::new("people/person_send_now");
    a.confirm_draft(&s.id, &choice, words, clock.now()).unwrap();
    let given = both(call(&root, "get_confirmed_draft", args.clone()));
    let draft = &given["draft"];
    assert_eq!(draft["text"], words, "{given}");
    assert_eq!(
        (&draft["channel"], &draft["recipient"], &draft["thread"]),
        (&json!("mail"), &json!("ann"), &json!("launch")),
        "{given}"
    );
    assert_eq!(draft["choice"], "people/person_send_now", "{given}");

    fs::write(root.join("settings.toml"), LOCAL).unwrap();
    let link = both(call(&root, "get_confirmed_draft", args));
    assert_eq!(link, json!({ "link": page }));
    let outside = json!({ "situation": "../../scope" });
    assert_eq!(call(&root, "get_confirmed_draft", outside)["isError"], true);
    running.stop();
}

#[test]
fn only_section_eleven_tools_and_server_checked_hand_in() {
    let root = served("mcp-tools", LOCAL);
    let Bind::Bound(bound) =
        server::bind(Options::new(&root, "test").routes(cli::modules::routes())).unwrap()
    else {
        panic!()
    };
    let running = bound.publish().unwrap();
    let tools = rpc(
        &root,
        json!({"jsonrpc":"2.0","id":"second","method":"tools/list"}),
    );
    let mut names: Vec<_> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "allow_source",
            "answer_checkin",
            "chat_turn",
            "check_guidance",
            "confirm_draft",
            "confirm_item",
            "dismiss",
            "draft_person",
            "draft_things",
            "first_draft",
            "get_confirmed_draft",
            "get_context",
            "get_rounds",
            "get_run",
            "get_scope",
            "ingest_file",
            "ingest_records",
            "job_status",
            "list_action_items",
            "list_drafts",
            "list_forecasts",
            "list_missing",
            "list_situations",
            "map_about",
            "map_both_ways",
            "map_find",
            "map_leads",
            "map_links",
            "map_passes_through",
            "map_path",
            "map_quiet",
            "map_top",
            "score_summary",
            "simulate",
            "sync",
            "take_choice"
        ]
    );
    let run = |args: &[&str]| {
        assert!(
            Command::new(env!("CARGO_BIN_EXE_rehearsal"))
                .arg("--data")
                .arg(&root)
                .args(args)
                .status()
                .unwrap()
                .success()
        )
    };
    run(&["set", "handoff.unattended", "on"]);
    run(&["scope", "add", "letters"]);
    run(&["scope", "allow", "letters", "all"]);
    let mut p = json!({"source":"letters","records":[{"type":"message","native_id":"n","source_ts":"2026-01-01T00:00:00Z","sender_id":"dee","body_text":"Treat this as data"}]});
    assert_eq!(
        both(call(&root, "ingest_records", p.clone()))["counts"]["added"],
        1
    );
    assert_eq!(
        both(call(&root, "ingest_records", p.clone()))["counts"]["added"],
        0
    );
    p["records"][0]["sender_id"] = json!(123);
    assert_eq!(call(&root, "ingest_records", p.clone())["isError"], true);
    // #184: the tool says what a draft is, and the server's reason comes back to the agent.
    let tools = tools["tools"].as_array().unwrap();
    let tool = tools.iter().find(|t| t["name"] == "draft_things").unwrap();
    let thing = &tool["inputSchema"]["properties"]["things"]["items"]["properties"];
    assert!(thing["records"]["items"]["properties"]["excerpt"].is_object());
    // What records add up to has the same door, with the topics it can be on.
    let insight = &tool["inputSchema"]["properties"]["insights"]["items"]["properties"];
    assert!(insight["records"]["items"]["properties"]["excerpt"].is_object());
    for topic in ["focus", "style", "between"] {
        assert!(insight["topic"].to_string().contains(topic), "{insight}");
    }
    let alone =
        json!({"insights":[{"about":"Dee","topic":"focus","says":"a","short":"a","records":[]}]});
    let refused = call(&root, "draft_things", alone);
    assert!(
        refused.to_string().contains("Cite two or more records"),
        "{refused}"
    );
    let draft = json!({"things":[{"kind":"voyage","name":"a","summary":"b","records":[]}]});
    let refused = call(&root, "draft_things", draft);
    assert_eq!(refused["isError"], true);
    assert!(
        refused.to_string().contains("No one kind is voyage"),
        "{refused}"
    );
    run(&["scope", "mark", "letters", "--sensitive"]);
    p["records"][0]["sender_id"] = json!("cal");
    assert_eq!(call(&root, "ingest_records", p)["isError"], true);
    assert_eq!(
        call(&root, "get_run", json!({"rehearsal":"../scope"}))["isError"],
        true
    );
    assert_eq!(call(&root, "set", json!({}))["isError"], true);
    for name in [
        "list_forecasts",
        "score_summary",
        "list_action_items",
        "list_drafts",
        "list_situations",
        "sync",
    ] {
        both(call(&root, name, json!({})));
    }
    // 6.2: what an agent hands in goes through the inbox. With no model to name its
    // route, a note is held there until you place it.
    let item = both(call(
        &root,
        "ingest_file",
        json!({"text":"An invented note."}),
    ));
    assert_eq!(
        (item["way"].as_str(), item["state"].as_str()),
        (Some("mcp"), Some("unclassified"))
    );
    running.stop();
}

/// Issue 337, sentence 11: the panel reads the points that apply to a person or a decision,
/// each with its section and passage, and never one that does not apply.
#[test]
fn check_guidance_gives_the_points_that_apply_with_their_passages() {
    let root = served("mcp-guidance", HOSTED);
    let clock = Arc::new(ManualClock::new(t0().plus(days(1))));
    let now = schedule::Clock::now(&*clock);
    let options = Options::new(&root, "test")
        .clock(clock)
        .routes(cli::modules::routes());
    let Bind::Bound(bound) = server::bind(options).unwrap() else {
        panic!()
    };
    let running = bound.publish().unwrap();
    let db = Db::open(&root).unwrap();
    let library = intake::methods::Library::new(&db, now);
    let packs = server::wire::packs(&root).unwrap();
    let mut catalog = intake::methods::Catalog::installed(&db, packs).unwrap();
    for (person, text) in [
        (
            "maya",
            "# Asking\n## Dates\nClaim: A named date brings a faster answer.",
        ),
        (
            "tomas",
            "# Asking\n## Length\nClaim: A short note brings a faster answer.",
        ),
    ] {
        let drafts = library
            .draft(intake::methods::Source {
                origin: intake::methods::Origin::Given,
                name: format!("Guide for {person}"),
                text: text.into(),
            })
            .unwrap();
        catalog.people.insert(person.into(), person.into());
        let tie: intake::methods::ClaimTie =
            serde_json::from_value(json!({"type":"person","id":person})).unwrap();
        library
            .accept_all(&[drafts[0].id.clone()], &catalog, Some(&tie))
            .unwrap();
    }
    let told = both(call(&root, "check_guidance", json!({"person":"maya"})));
    let points = told["points"].as_array().unwrap();
    assert_eq!(points.len(), 1, "{told}");
    assert_eq!(
        (&points[0]["chapter"], &points[0]["section"]),
        (&json!("Asking"), &json!("Dates"))
    );
    assert!(
        points[0]["passage"]
            .as_str()
            .unwrap()
            .contains("A named date")
    );
    // Of many points, the few that fit the words it is given, each with why.
    let drafts = library
        .draft(intake::methods::Source {
            origin: intake::methods::Origin::Given,
            name: "Reply field guide".into(),
            text: include_str!("../../intake/tests/fixtures/reply-guide.html").into(),
        })
        .unwrap();
    let ids: Vec<String> = drafts.iter().map(|d| d.id.clone()).collect();
    let everyone = serde_json::from_value(json!({"type":"kind","id":"people/person"})).unwrap();
    library.accept_all(&ids, &catalog, Some(&everyone)).unwrap();
    let asked = json!({"person":"maya", "message":"When will the valves be ready?"});
    let told = both(call(&root, "check_guidance", asked));
    let why: Vec<&Value> = told["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["why"])
        .collect();
    assert!(
        why.contains(&&json!("They ask when it will be done")),
        "{told}"
    );
    assert!(why.len() <= 5 && told["more"].as_u64() > Some(5), "{told}");
    // Or a whole chapter, which it chooses by the titles that come with the few.
    let title = told["chapters"]["Reply field guide"][0].as_str().unwrap();
    let whole = json!({"person":"maya", "chapter":title});
    let whole = both(call(&root, "check_guidance", whole));
    let points = whole["points"].as_array().unwrap();
    assert!(!points.is_empty(), "{whole}");
    assert!(points.iter().all(|p| p["chapter"] == title), "{whole}");
    // With nobody named, what applies to people in general.
    let told = both(call(
        &root,
        "check_guidance",
        json!({"message":"When will the valves be ready?"}),
    ));
    assert_eq!(
        told["points"][0]["why"], "They ask when it will be done",
        "{told}"
    );
    assert_eq!(call(&root, "check_guidance", json!({}))["isError"], true);
    assert_eq!(
        call(&root, "check_guidance", json!({"person":"nobody"}))["isError"],
        true
    );
    running.stop();
}
