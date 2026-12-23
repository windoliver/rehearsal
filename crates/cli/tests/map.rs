//! Issue 173: questions of the map. One invented world, and one test for each question.
//! Each question is asked through the CLI, the agent tool and the route, and the three
//! answers must be the same. The address of each answer is then opened as the screen
//! opens it, and its count must be the same too.

use commitments::{Commitments, NoPeople, records::Record};
use intake::Intake;
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, Relation, Time, Value as Field};
use schedule::ManualClock;
use serde_json::{Value, json};
use server::{Bind, Options, Running, client, wire};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::Duration;
use store::Db;

/// The same answer with each time in UTC: your agent gets them by the local clock.
fn in_utc(v: &Value) -> Value {
    match v {
        Value::String(s) if s.len() == "2026-12-04T19:10:00-08:00".len() => {
            let at = s.parse::<jiff::Timestamp>();
            at.map_or_else(|_| v.clone(), |t| json!(t.to_string()))
        }
        Value::Array(all) => all.iter().map(in_utc).collect(),
        Value::Object(all) => {
            let all = all.iter().map(|(k, v)| (k.clone(), in_utc(v)));
            Value::Object(all.collect())
        }
        _ => v.clone(),
    }
}

const NOW: &str = "2026-12-01T09:00:00Z";
const BODY: &str = "The words of an invented message.";

fn t(s: &str) -> Time {
    Time::parse(s).unwrap()
}

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let (path, to) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            copy_dir(&path, &to);
        } else {
            fs::copy(&path, to).unwrap();
        }
    }
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    running: Option<Running>,
    next: Cell<usize>,
}

impl Drop for World {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            running.stop();
        }
    }
}

fn link(to: &str, label: &str, direction: &str, strength: &str, since: &str) -> Value {
    json!({"to":to,"label":label,"direction":direction,"strength":strength,"since":format!("{since}T00:00:00Z")})
}

impl World {
    /// People who buy from suppliers, one of whom is kept on this machine.
    fn new() -> World {
        Self::with_people(&[])
    }

    fn with_people(extra: &[(&str, &str)]) -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        let db = Db::create(&root).unwrap();
        for pack in ["people", "delivery"] {
            copy_dir(&repo("packs").join(pack), &root.join("packs").join(pack));
        }
        fs::write(
            root.join("settings.toml"),
            "[endpoints]\ndefault = \"hosted\"\nwork = \"hosted\"\nmail = \"hosted\"\nprivate = \"local\"\n",
        )
        .unwrap();
        let schema = wire::schema(&wire::packs(&root).unwrap()).unwrap();
        let mut i = Intake::open(&db, schema, t("2026-11-01T09:00:00Z")).unwrap();
        let mut put = |id: &str, name: &str, links: Value, when: Option<(&str, &str)>| {
            let supplier = ["kestrel", "mill", "dock", "press"].contains(&id);
            let keys = if supplier {
                json!({"supplier_id": format!("S-{id}")})
            } else {
                json!({"email": format!("{id}@example.invalid")})
            };
            let kind = if supplier {
                "delivery/supplier"
            } else {
                "people/person"
            };
            let said: Vec<Value> = when
                .iter()
                .map(|(when, then)| json!({"when":when,"then":then}))
                .collect();
            let p = json!({"name":name,"entity":{"id":id,"kind":kind,"keys":keys},"links":links,"statements":said});
            i.save_profile(serde_json::from_value(p).unwrap()).unwrap();
        };
        put("mill", "Harbour Mill", json!([]), None);
        put("press", "Old Press", json!([]), None);
        let fed = link("mill", "fed by", "up", "strong", "2026-03-01");
        put("kestrel", "Kestrel Paper", json!([fed]), None);
        let ships = link("mill", "ships for", "down", "medium", "2026-03-01");
        put("dock", "North Dock", json!([ships]), None);
        let buys = |strength, since| link("kestrel", "buys from", "up", strength, since);
        put(
            "dan",
            "Dan Ortiz",
            json!([buys("weak", "2026-09-01")]),
            None,
        );
        put(
            "maya",
            "Maya Lin",
            json!([
                buys("strong", "2026-06-01"),
                link("dock", "books", "up", "medium", "2026-10-01"),
                link("dan", "works with", "up", "medium", "2026-06-01"),
            ]),
            Some(("asked for a date in writing", "replies within one day")),
        );
        put(
            "noor",
            "Noor Aziz",
            json!([buys("medium", "2026-06-01")]),
            Some(("asked about the lighthouse", "replies within two days")),
        );
        put("pia", "Pia Holm", json!([]), None);
        put("rowan-1", "Rowan Vale", json!([]), None);
        put("rowan-2", "Rowan Vale", json!([]), None);
        for (id, name) in extra {
            put(id, name, json!([]), None);
        }
        drop(i);
        let w = World {
            _dir: dir,
            root,
            running: None,
            next: Cell::new(0),
        };
        // Dan and Pia are on three records together, and nobody linked them.
        for day in ["20", "21", "22"] {
            w.message(
                &db,
                &format!("2026-11-{day}"),
                "sam",
                &["dan", "pia"],
                "Project Lantern",
                "mail",
                false,
            );
        }
        // A machine put Maya and Pia on three more. That is no tie.
        for day in ["20", "21", "22"] {
            w.message(
                &db,
                &format!("2026-11-{day}"),
                "robot",
                &["maya", "pia"],
                "Nightly digest",
                "mail",
                true,
            );
        }
        w.message(
            &db,
            "2026-11-25",
            "maya",
            &["sam"],
            "Paper order",
            "mail",
            false,
        );
        w.message(
            &db,
            "2026-11-25",
            "noor",
            &["sam"],
            "Lighthouse keys",
            "private",
            false,
        );
        for day in ["10", "12"] {
            w.message(
                &db,
                &format!("2026-11-{day}"),
                "bo",
                &["sam"],
                "",
                "private",
                false,
            );
        }
        w.saw(&db, "delivery/received", "2026-11-15", &["kestrel"], &[]);
        w.saw(&db, "delivery/received", "2026-08-01", &["press"], &[]);
        drop(db);
        w.serve()
    }

    fn serve(mut self) -> World {
        let options = Options::new(&self.root, "test")
            .clock(Arc::new(ManualClock::new(t(NOW))))
            .routes(cli::modules::routes());
        let Bind::Bound(bound) = server::bind(options).unwrap() else {
            panic!("the folder is held")
        };
        self.running = Some(bound.publish().unwrap());
        self
    }

    fn saw(
        &self,
        db: &Db,
        kind: &str,
        on: &str,
        names: &[&str],
        fields: &[(&str, Field)],
    ) -> Event {
        let n = self.next.get();
        self.next.set(n + 1);
        let mut e = Event::draft(
            kind,
            t(&format!("{on}T10:00:00Z")),
            names.iter().map(|id| (*id).into()).collect(),
            fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        );
        e.id = format!("rec-{n:03}").as_str().into();
        e.recorded_at = t(NOW);
        e.content_key = Some(e.id.to_string());
        db.append(LogId::Observed, t(NOW), &[Row::Event(e.clone())], None)
            .unwrap();
        e
    }

    #[allow(clippy::too_many_arguments)]
    fn message(
        &self,
        db: &Db,
        on: &str,
        from: &str,
        to: &[&str],
        subject: &str,
        source: &str,
        automated: bool,
    ) -> Event {
        let address = |who: &str| format!("{who}@example.invalid");
        let to: Vec<String> = to.iter().map(|who| address(who)).collect();
        let text = |s: &str| Field::Text(s.to_owned());
        self.saw(
            db,
            "message",
            on,
            &[],
            &[
                ("sender_id", text(&address(from))),
                ("recipients", text(&json!({"to": to, "cc": []}).to_string())),
                ("is_from_self", Field::Bool(from == "sam")),
                ("automated", Field::Bool(automated)),
                ("subject", text(subject)),
                ("body_text", text(BODY)),
                ("source", text(source)),
            ],
        )
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap()
    }

    fn tool(&self, name: &str, args: &Value) -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(&self.root)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        for line in [
            json!({"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"2025-06-18"},"id":1}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name,"arguments":args}}),
        ] {
            writeln!(input, "{line}").unwrap();
        }
        drop(input);
        let out = child.wait_with_output().unwrap();
        let last = String::from_utf8(out.stdout).unwrap();
        serde_json::from_str::<Value>(last.lines().last().unwrap()).unwrap()["result"].clone()
    }

    fn http(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        let file = client::running_server(&self.root).unwrap();
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(60))
            .no_proxy()
            .build()
            .unwrap();
        let url = format!("http://127.0.0.1:{}{path}", file.port);
        let mut request = client
            .request(method.parse().unwrap(), url)
            .bearer_auth(file.token);
        if let Some(body) = body {
            request = request
                .header("Content-Type", "application/json")
                .body(body.to_string());
        }
        let response = request.send().unwrap();
        let code = response.status().as_u16();
        (
            code,
            serde_json::from_slice(&response.bytes().unwrap()).unwrap(),
        )
    }

    /// The same question at all three doors. `line` is what you type after `map`.
    fn ask(&self, line: &[&str], fields: Value) -> Value {
        let question = line[0];
        let typed = [&["map"], line, &["--json"]].concat();
        let out = self.cli(&typed);
        assert!(out.status.success(), "{out:?}");
        let said: Value = serde_json::from_slice(&out.stdout).unwrap();
        let tool = self.tool(&format!("map_{}", question.replace('-', "_")), &fields);
        assert_ne!(tool["isError"], true, "{tool}");
        let (code, route) = self.http("POST", &format!("/map/{question}"), Some(&fields));
        assert_eq!(code, 200, "{route}");
        assert_eq!(said, route, "the CLI and the route differ");
        let told = in_utc(&tool["structuredContent"]);
        assert_eq!(told, route, "the tool and the route differ");
        for private in [BODY, "Lighthouse keys", "bo@example.invalid"] {
            assert!(!route.to_string().contains(private), "{private}: {route}");
        }
        if route.get("link").is_none() {
            fits(&json!({"status":"ready","data":route}));
            let screen = self.open(route["address"].as_str().unwrap());
            assert_eq!(screen["matched"], route["matched"], "{line:?}");
            if route["withheld"] == 0 && route["note"].is_null() {
                assert_eq!(screen, route, "the screen shows another answer");
            }
        }
        route
    }

    /// What the screen shows at an address.
    fn open(&self, address: &str) -> Value {
        let port = client::running_server(&self.root).unwrap().port;
        let here = format!("http://127.0.0.1:{port}/world?");
        let query = address.strip_prefix(&here).expect("an address on the map");
        // The screen's selection is the entity asked about.
        let query = query.replace("focus=", "entity=");
        let (code, view) = self.http("GET", &format!("/view/map?{query}"), None);
        assert_eq!(code, 200, "{view}");
        fits(&view);
        view["data"].clone()
    }

    fn refused(&self, question: &str, fields: Value) -> String {
        let (code, v) = self.http("POST", &format!("/map/{question}"), Some(&fields));
        assert_eq!(code, 400, "{v}");
        v["error"].as_str().unwrap().to_owned()
    }
}

fn fits(view: &Value) {
    let text = fs::read_to_string(repo("web/schema/map.schema.json")).unwrap();
    let schema: Value = serde_json::from_str(&text).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    if let Some(e) = validator.iter_errors(view).next() {
        panic!("{e} at {} in {view}", e.instance_path())
    }
}

fn ids(rows: &Value) -> Vec<&str> {
    let rows = rows.as_array().unwrap().iter();
    rows.map(|r| r["id"].as_str().unwrap()).collect()
}

/// A chain or a list of links as `from>to`.
fn ties(rows: &Value) -> Vec<String> {
    let rows = rows.as_array().unwrap().iter();
    rows.map(|l| {
        format!(
            "{}>{}",
            l["from"]["id"].as_str().unwrap(),
            l["to"]["id"].as_str().unwrap()
        )
    })
    .collect()
}

#[test]
fn find_matches_names_kinds_topics_and_statements() {
    let w = World::new();
    let found = |words: &str| w.ask(&["find", words], json!({"words":words}));
    let a = found("KESTREL");
    assert_eq!(ids(&a["entities"]), ["kestrel"]);
    assert_eq!(a["entities"][0]["matched_on"], json!(["name"]));
    let a = found("supplier");
    assert_eq!(a["matched"], 4);
    assert_eq!(
        a["entities"][0]["id"], "kestrel",
        "the most important first"
    );
    assert_eq!(a["entities"][0]["matched_on"], json!(["kind"]));
    let a = found("paper order");
    assert_eq!(ids(&a["entities"]), ["maya"]);
    assert_eq!(a["entities"][0]["matched_on"], json!(["topic"]));
    let a = found("writing date");
    assert_eq!(ids(&a["entities"]), ["maya"]);
    assert_eq!(a["entities"][0]["matched_on"], json!(["statement"]));
    // Message text is not searched.
    assert_eq!(found("invented message")["matched"], 0);
    let a = w.ask(
        &["find", "a", "--kind", "person", "--limit", "2"],
        json!({"words":"a","kind":"person","limit":2}),
    );
    assert_eq!(a["entities"].as_array().unwrap().len(), 2);
    assert_eq!(
        a["matched"], 6,
        "the number matched, and not the number listed"
    );
}

#[test]
fn about_gives_the_state_the_reason_the_statements_and_the_links() {
    let w = World::new();
    let a = w.ask(&["about", "Maya", "Lin"], json!({"entity":"Maya Lin"}));
    let maya = &a["entity"];
    assert_eq!(
        (&maya["id"], &maya["state"]),
        (&json!("maya"), &json!("active"))
    );
    assert_eq!(maya["last"], "2026-11-25T10:00:00Z");
    assert_eq!(maya["totals"]["received"], 1);
    assert_eq!(maya["totals"]["links"], 4);
    let said = &a["about"]["statements"][0];
    assert_eq!(
        said["text"],
        "When asked for a date in writing, then replies within one day"
    );
    assert_eq!(
        (&said["known"], &said["records"]),
        (&json!("stated"), &json!(0))
    );
    assert_eq!(
        ties(&a["links"]),
        ["maya>kestrel", "maya>dan", "maya>dock", "maya>pia"]
    );
    assert_eq!(a["links"][3]["known"], "observed");
    assert_eq!(a["links"][3]["records"], 3);
    assert_eq!(a["links"][3]["label"], "1 shared topic");
    let a = w.ask(&["about", "kestrel"], json!({"entity":"kestrel"}));
    assert_eq!(a["entity"]["place"], 1);
    let why = a["entity"]["why"].as_str().unwrap();
    assert_eq!(
        why,
        "1 of 10. 3 links point here. 1 outgoing link. 1 record in 30 days."
    );
    assert_eq!((&a["matched"], &a["withheld"]), (&json!(4), &json!(1)));
    let text = String::from_utf8(w.cli(&["map", "about", "kestrel"]).stdout).unwrap();
    for line in [
        "Kestrel Paper",
        why,
        "fed by",
        "1 kept on this machine",
        "/world?ask=about&focus=kestrel",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}

#[test]
fn links_are_filtered_by_kind_direction_strength_and_how_they_are_known() {
    let w = World::new();
    let links = |flag: &str, value: &str| {
        let mut fields = json!({"entity":"kestrel"});
        fields[flag] = json!(value);
        let flag = format!("--{flag}");
        w.ask(&["links", "kestrel", &flag, value], fields)
    };
    assert_eq!(
        ties(&links("relation", "fed by")["links"]),
        ["kestrel>mill"]
    );
    assert_eq!(ties(&links("direction", "out")["links"]), ["kestrel>mill"]);
    assert_eq!(
        ties(&links("direction", "in")["links"]),
        ["maya>kestrel", "dan>kestrel"],
        "a link counts for both its ends, and maya has three to dan's two"
    );
    assert_eq!(links("strength", "medium")["matched"], 3, "dan's is weak");
    assert_eq!(links("strength", "strong")["matched"], 2);
    assert_eq!(
        ties(&links("since", "2026-07-01")["links"]),
        ["dan>kestrel"]
    );
    assert_eq!(ties(&links("kind", "supplier")["links"]), ["kestrel>mill"]);
    let seen = w.ask(
        &["links", "pia", "--known", "observed"],
        json!({"entity":"pia","known":"observed"}),
    );
    assert_eq!(
        ties(&seen["links"]),
        ["pia>maya", "pia>dan"],
        "three records each, so the more important first"
    );
    let sure = w.ask(
        &["links", "pia", "--known", "confirmed"],
        json!({"entity":"pia","known":"confirmed"}),
    );
    assert_eq!(sure["matched"], 0);
}

/// Issue 168: the filters have the same names and meanings at every door and on the map, so
/// the count the map draws is the count a question gives.
#[test]
fn a_drafted_link_is_listed_as_assumed_and_the_map_draws_what_the_filters_match() {
    let w = World::new();
    let draft = json!({"action":"draft","input":{"mode":"link","name":"plans with","from":"dan",
        "to":"pia","sentence":"An invented tie.","answers":["up","medium"]}});
    let (code, draft) = w.http("POST", "/intake", Some(&draft));
    assert_eq!(code, 200, "{draft}");
    let links = |known: &str, strength: &str| {
        let mut line = vec!["links", "dan"];
        let mut fields = json!({"entity":"dan"});
        for (name, flag, value) in [
            ("known", "--known", known),
            ("strength", "--strength", strength),
        ] {
            if !value.is_empty() {
                line.extend([flag, value]);
                fields[name] = json!(value);
            }
        }
        let a = w.ask(&line, fields.clone());
        let query = fields.as_object().unwrap().iter();
        let query: Vec<String> = query
            .filter(|(name, _)| *name != "entity")
            .map(|(name, value)| format!("{name}={}", value.as_str().unwrap()))
            .collect();
        let query = query.join("&");
        let drawn = |path: &str, at: &str| {
            let (code, v) = w.http("GET", path, None);
            assert_eq!(code, 200, "{path}: {v}");
            let links = v.pointer(at).unwrap().as_array().unwrap().iter();
            links.filter(|l| l["drawn"] == true).count()
        };
        let matched = a["matched"].as_u64().unwrap() as usize;
        let card = format!("/view/entity/dan?{query}");
        assert_eq!(drawn(&card, "/overview/links"), matched, "{query}");
        let map = format!("/view/world?touches=dan&{query}");
        assert_eq!(drawn(&map, "/panels/graph/data/links"), matched, "{query}");
        a
    };
    let all = links("", "");
    let known = all["links"].as_array().unwrap().iter();
    let known: Vec<_> = known.map(|l| l["known"].as_str().unwrap()).collect();
    assert_eq!(known, ["confirmed", "confirmed", "assumed", "observed"]);
    assert_eq!(ties(&all["links"])[2..], ["dan>pia", "dan>pia"]);
    assert_eq!(
        all["links"][2]["about"],
        "Pushes Pia Holm up. Strength: medium."
    );
    let assumed = links("assumed", "");
    assert_eq!(ties(&assumed["links"]), ["dan>pia"]);
    assert_eq!(links("confirmed,assumed", "")["matched"], 3);
    assert_eq!(links("", "medium")["matched"], 2);
    assert_eq!(links("observed", "weak")["matched"], 0);
    let text = String::from_utf8(w.cli(&["map", "links", "dan"]).stdout).unwrap();
    assert!(
        text.contains("Dan Ortiz (person, dan) ⇢ Pia Holm (person, pia)"),
        "a draft is not drawn as a confirmed link: {text}"
    );
    // A chain is of confirmed links only.
    let path = w.ask(&["path", "dan", "pia"], json!({"entity":"dan","to":"pia"}));
    assert_eq!(path["matched"], 0);
    let why = w.refused("links", json!({"entity":"dan","known":"sure"}));
    assert!(why.contains("confirmed, observed or assumed"), "{why}");
}

/// Issue 168: a filter, or a link you only drafted, changes the picture and nothing else.
#[test]
fn a_simulation_reads_the_same_confirmed_relations_with_any_filter_set() {
    let w = World::new();
    let db = Db::open(&w.root).unwrap();
    db.put_relation(
        &Relation {
            kind: "people/reports_to".into(),
            from: "dan".into(),
            to: "maya".into(),
            since: t("2026-06-01T00:00:00Z"),
            until: None,
        },
        t(NOW),
    )
    .unwrap();
    // What a run is given, then what it gives.
    let simulate = || {
        let given = wire::world(&db).unwrap().relations;
        let ask = json!({"subject":"maya","situation":"the paper order","seed":7,"wait_ms":60_000,
            "choices":["people/person_send_now","people/person_do_nothing"],
            "runs":{"first":8,"max":8}});
        let (code, v) = w.http("POST", "/simulate", Some(&ask));
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["state"], "done", "{v}");
        (given, v["shown"]["choices"].clone())
    };
    let before = simulate();
    assert_eq!(before.0.len(), 1, "{:?}", before.0);

    let draft = json!({"action":"draft","input":{"mode":"link","name":"plans with","from":"maya",
        "to":"pia","sentence":"An invented tie.","answers":["up","strong"]}});
    let (code, v) = w.http("POST", "/intake", Some(&draft));
    assert_eq!(code, 200, "{v}");
    for filter in [
        "known=observed",
        "known=assumed",
        "strength=strong",
        "relation=buys%20from",
        "touches=pia",
        "known=confirmed&strength=medium&touches=maya",
    ] {
        let (code, v) = w.http("GET", &format!("/view/world?{filter}"), None);
        assert_eq!(code, 200, "{v}");
        let hidden = v["panels"]["graph"]["data"]["hidden"].as_u64().unwrap();
        assert!(hidden > 0, "{filter} hides something");
        assert_eq!(simulate(), before, "after looking with {filter}");
    }
}

#[test]
fn path_gives_the_shortest_chains_of_confirmed_links_or_says_there_is_none() {
    let w = World::new();
    let path = |a: &str, b: &str| w.ask(&["path", a, b], json!({"entity":a,"to":b}));
    let a = path("Maya Lin", "Harbour Mill");
    let chains: Vec<_> = a["paths"].as_array().unwrap().iter().map(ties).collect();
    // The chain through Dan is longer.
    assert_eq!(
        chains,
        [["maya>dock", "dock>mill"], ["maya>kestrel", "kestrel>mill"]]
    );
    assert_eq!(a["paths"][0][0]["known"], "confirmed");
    assert_eq!(a["paths"][0][0]["relation"], "books");
    // A link is walked from either end, and keeps the way it points.
    let back = path("mill", "maya");
    assert_eq!(ties(&back["paths"][0]), ["dock>mill", "maya>dock"]);
    // Pia is on records with Dan. That is no path.
    let none = path("maya", "pia");
    assert_eq!((&none["matched"], &none["paths"]), (&json!(0), &json!([])));
    assert!(none["note"].as_str().unwrap().starts_with("No path."));
}

#[test]
fn top_lists_the_most_important_with_why_and_its_filters_count_as_the_screen_does() {
    let w = World::new();
    let a = w.ask(&["top"], json!({}));
    assert_eq!((&a["matched"], &a["withheld"]), (&json!(10), &json!(1)));
    let rows = a["entities"].as_array().unwrap();
    assert_eq!(rows[0]["id"], "kestrel");
    let scores: Vec<_> = rows.iter().map(|r| r["score"].as_u64().unwrap()).collect();
    assert!(scores.is_sorted_by(|a, b| a >= b), "{scores:?}");
    assert!(rows.iter().all(|r| !r["why"].as_str().unwrap().is_empty()));
    let (_, world) = w.http("GET", "/view/world", None);
    let map = &world["panels"]["graph"]["data"];
    for group in map["groups"].as_array().unwrap() {
        let id = group["id"].as_str().unwrap();
        let of = |state: &str| {
            let asked = w.ask(
                &["top", "--group", id, "--state", state],
                json!({"group":id,"state":state}),
            );
            asked["matched"].clone()
        };
        assert_eq!(of("active"), group["active"], "{id}");
        assert_eq!(of("quiet"), group["quiet"], "{id}");
        let kind = group["kinds"][0].as_str().unwrap();
        let asked = w.ask(&["top", "--kind", kind], json!({"kind":kind}));
        assert_eq!(asked["matched"], group["entities"], "{kind}");
    }
    let a = w.ask(
        &["top", "--since", "2026-11-22"],
        json!({"since":"2026-11-22"}),
    );
    assert_eq!(a["matched"], 4, "maya, dan, pia and noor");
}

#[test]
fn quiet_lists_what_has_nothing_open_and_no_record_in_the_days_asked() {
    let w = World::new();
    let a = w.ask(&["quiet", "--kind", "supplier"], json!({"kind":"supplier"}));
    assert_eq!(
        ids(&a["entities"]),
        ["press"],
        "a supplier with no record was added 30 days ago"
    );
    let a = w.ask(
        &["quiet", "--kind", "supplier", "--days", "10"],
        json!({"kind":"supplier","days":10}),
    );
    assert_eq!(a["matched"], 4, "kestrel's last record is 16 days old");
    // The days are part of the question, so they are not listed again as a filter.
    let asked = a["asked"].as_str().unwrap();
    assert_eq!(asked.matches("10").count(), 1, "{asked}");
    let a = w.ask(
        &["quiet", "--kind", "supplier", "--days", "200"],
        json!({"kind":"supplier","days":200}),
    );
    assert!(!ids(&a["entities"]).contains(&"press"));
}

#[test]
fn leads_are_counts_with_the_records_behind_them() {
    let w = World::new();
    let leads = |kind: &str| w.ask(&["leads", "--lead", kind], json!({"lead":kind}));
    let a = leads("missing_link");
    let found = a["leads"].as_array().unwrap();
    assert_eq!(found.len(), 1, "a machine's messages are no tie: {a}");
    assert_eq!(ids(&found[0]["entities"]), ["dan", "pia"]);
    assert_eq!(found[0]["count"], 3);
    let behind = found[0]["records"].as_array().unwrap();
    let days: Vec<_> = behind.iter().map(|r| r["at"].as_str().unwrap()).collect();
    assert_eq!(
        days,
        [
            "2026-11-22T10:00:00Z",
            "2026-11-21T10:00:00Z",
            "2026-11-20T10:00:00Z"
        ]
    );
    let a = leads("not_in_world");
    let names: Vec<_> = a["leads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| &l["name"])
        .collect();
    assert_eq!(names, ["Project Lantern"]);
    assert_eq!(a["withheld"], 1, "bo is only in a source kept here: {a}");
    let a = leads("much_depends");
    assert_eq!(a["matched"], 1);
    assert_eq!(ids(&a["leads"][0]["entities"]), ["kestrel"]);

    // Confirm the link, and the lead is gone.
    let body = json!({"action":"draft","input":{"mode":"link","name":"works with","sentence":"works with","kind":"","answers":["up","medium"],"from":"dan","to":"pia"}});
    let (code, draft) = w.http("POST", "/intake", Some(&body));
    assert_eq!(code, 200, "{draft}");
    let (code, v) = w.http(
        "POST",
        "/intake",
        Some(&json!({"action":"confirm","id":draft["id"]})),
    );
    assert_eq!(code, 200, "{v}");
    assert_eq!(leads("missing_link")["matched"], 0);

    // Ignore one in World, and no door gives it (issue 170).
    let (_, world) = w.http("GET", "/view/world", None);
    let rests = &world["panels"]["found"]["data"]["leads"]["much_depends"];
    assert_eq!(rests["items"][0]["why"], a["leads"][0]["why"]);
    let ignore = json!({"action":"ignore","id":rests["items"][0]["id"]});
    let (code, v) = w.http("POST", "/intake", Some(&ignore));
    assert_eq!(code, 200, "{v}");
    assert_eq!(leads("much_depends")["matched"], 0);
}

/// #189. Count open items once, in the same direction as `items`.
#[test]
fn both_ways_marks_only_the_people_you_are_waiting_on_alone() {
    let w = World::new();
    let db = w.running.as_ref().unwrap().shared().db();
    let items = Commitments::open(db).unwrap();
    let ask = |from, to, what: &str, confidence| {
        let e = w.message(db, "2026-11-26", from, &[to], what, "mail", false);
        let record = Record::of(w.next.get() as i64, e);
        items
            .asked(
                &record,
                BODY,
                what,
                None,
                confidence,
                "rule",
                &NoPeople,
                t(NOW),
            )
            .unwrap()
    };
    ask("maya", "sam", "check the map", 1.);
    ask("maya", "sam", "check the dates", 1.);
    let dan = ask("sam", "dan", "check the cost", 1.);
    ask("dan", "sam", "tentative", 0.6);
    // A later copy names Dan without an exchange. Maya writes again.
    w.message(
        db,
        "2026-11-27",
        "maya",
        &["sam", "dan"],
        "A copy",
        "mail",
        false,
    );
    let both = || w.ask(&["both-ways"], json!({}));
    let a = both();
    assert_eq!(a["matched"], 2);
    let rows = &a["both_ways"];
    assert_eq!(rows.as_array().unwrap().len(), 2);
    for (n, id, mine, theirs, day, one_way) in [
        (0, "maya", 2, 0, "2026-11-27T10:00:00Z", false),
        (1, "dan", 0, 1, "2026-11-26T10:00:00Z", true),
    ] {
        assert_eq!(rows[n]["entity"]["id"], id);
        assert_eq!(rows[n]["you_owe"], mine);
        assert_eq!(rows[n]["owed_to_you"], theirs);
        assert_eq!(rows[n]["last_exchange"], day);
        assert_eq!(rows[n]["one_way"], one_way);
    }
    let limited = w.ask(&["both-ways", "--limit", "1"], json!({"limit":1}));
    assert_eq!(limited["matched"], 2);
    assert_eq!(limited["both_ways"], json!([rows[0]]));
    let words = String::from_utf8(w.cli(&["map", "both-ways"]).stdout).unwrap();
    assert!(
        words.contains("You owe 2") && words.contains("They owe 1") && words.contains("One way"),
        "{words}"
    );
    assert!(words.contains("Last exchange 2026-11-27\n"), "{words}");

    ask("dan", "sam", "send the price list", 1.);
    assert!(
        both()["both_ways"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["one_way"] == false)
    );
    items.dismiss(&dan, &NoPeople, t(NOW)).unwrap();
    ask("noor", "sam", "private request", 1.);
    let a = both();
    assert_eq!(a["withheld"], 1);
    assert!(!a.to_string().contains("noor"));
    let local = w.open(a["address"].as_str().unwrap());
    assert!(local.to_string().contains("Noor Aziz"));
    assert!(
        local["both_ways"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["owed_to_you"] == 0)
    );
}

/// #263. One rule at every door. Noor's records come by a source kept on this machine and
/// Maya's do not. At the terminal and the agent door, `items`, `note`, `map both-ways` and
/// `context` show Maya, and count Noor without naming her or quoting what she asked. The
/// screen shows both in all four.
#[test]
fn items_note_both_ways_and_context_hold_back_the_same_at_each_door() {
    let w = World::new();
    let db = w.running.as_ref().unwrap().shared().db();
    let items = Commitments::open(db).unwrap();
    for (from, what, source) in [
        ("maya", "check the map", "mail"),
        ("noor", "return the boathouse key", "private"),
    ] {
        let e = w.message(db, "2026-11-26", from, &["sam"], what, source, false);
        let record = Record::of(w.next.get() as i64, e);
        let asked = items.asked(&record, BODY, what, None, 1., "rule", &NoPeople, t(NOW));
        asked.unwrap();
    }
    let port = client::running_server(&w.root).unwrap().port;
    let today = format!("http://127.0.0.1:{port}/today");
    let has = |v: &Value, words: &str| v.to_string().contains(words);
    let typed = |args: &[&str]| {
        let out = w.cli(args);
        assert!(out.status.success(), "{out:?}");
        let words = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (words(out.stdout), words(out.stderr))
    };

    // The terminal and the agent door.
    let (code, listed) = w.http("GET", "/items", None);
    assert_eq!(code, 200, "{listed}");
    let (out, _) = typed(&["items", "--json"]);
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), listed);
    let tool = w.tool("list_action_items", &json!({}));
    let tool = &tool["structuredContent"];
    assert_eq!(tool["withheld"], listed["withheld"]);
    assert!(has(tool, "check the map"), "{tool}");
    assert!(!has(tool, "boathouse") && !has(tool, "noor"), "{tool}");
    // How many were ever found there reads as what is open.
    assert!(
        listed["sources"].is_array() && tool.get("sources").is_none(),
        "{tool}"
    );
    assert!(has(&listed, "check the map"), "{listed}");
    assert!(
        !has(&listed, "boathouse") && !has(&listed, "noor"),
        "{listed}"
    );
    assert_eq!(
        listed["withheld"],
        json!({"you_owe":1,"owed_to_you":0,"maybe":0})
    );
    assert_eq!(listed["address"], today);
    let (out, _) = typed(&["items"]);
    assert!(out.contains("check the map"), "{out}");
    assert!(
        out.contains("1 more kept on this machine, not shown here."),
        "{out}"
    );
    assert!(out.contains(&today) && !out.contains("boathouse"), "{out}");

    let (out, _) = typed(&["note", "--json"]);
    let note: Value = serde_json::from_str(&out).unwrap();
    assert!(has(&note, "check the map"), "{note}");
    assert!(!has(&note, "boathouse") && !has(&note, "noor"), "{note}");
    assert_eq!(
        (&note["withheld"], &note["address"]),
        (&json!(1), &json!(today))
    );
    let (out, err) = typed(&["note"]);
    assert!(
        out.contains("check the map") && !out.contains("boathouse"),
        "{out}"
    );
    assert!(
        err.contains("1 line kept on this machine, not shown here."),
        "{err}"
    );
    assert!(err.contains(&today), "{err}");

    let both = w.ask(&["both-ways"], json!({}));
    let rows = both["both_ways"].as_array().unwrap();
    let named: Vec<&Value> = rows.iter().map(|r| &r["entity"]["id"]).collect();
    assert_eq!(
        (named, &both["withheld"]),
        (vec![&json!("maya")], &json!(1))
    );

    let (maya, _) = typed(&["context", "maya"]);
    assert!(maya.contains("Maya Lin"), "{maya}");
    let link = format!("http://127.0.0.1:{port}/world/person/noor");
    let (noor, _) = typed(&["context", "noor"]);
    assert_eq!(noor.trim(), link);
    let tool = w.tool("get_context", &json!({"entity":"noor"}));
    assert_eq!(tool["structuredContent"], json!({"result":link}));

    // The screen, on this machine, shows both in all four.
    let (_, view) = w.http("GET", "/view/today", None);
    let owed = &view["items"]["you_owe"];
    assert!(
        has(owed, "check the map") && has(owed, "boathouse"),
        "{owed}"
    );
    let (code, note) = w.http("GET", "/view/today/status-note", None);
    assert_eq!(code, 200, "{note}");
    assert!(
        has(&note, "check the map") && has(&note, "boathouse"),
        "{note}"
    );
    assert_eq!(note["withheld"], 0);
    let screen = w.open(both["address"].as_str().unwrap());
    assert!(
        has(&screen, "Maya Lin") && has(&screen, "Noor Aziz"),
        "{screen}"
    );
    let (code, card) = w.http("GET", "/view/entity/noor", None);
    assert_eq!(code, 200, "{card}");
    assert!(has(&card, "Noor Aziz"), "{card}");
}

/// #189. Repeated exchanges supply evidence for one pair. A direct record closes it.
#[test]
fn passes_through_is_a_lead_with_records_on_both_sides() {
    let w = World::with_people(&[("ann", "Ann"), ("cal", "Cal"), ("tomas", "Tomas")]);
    let db = w.running.as_ref().unwrap().shared().db();
    let write = |from, to, day| w.message(db, day, from, &[to], "Survey", "mail", false);
    let first = write("ann", "tomas", "2026-11-21");
    let second = write("tomas", "ann", "2026-11-25");
    let other = write("cal", "tomas", "2026-11-24");
    w.saw(
        db,
        "delivery/received",
        "2026-11-26",
        &["kestrel", "tomas"],
        &[],
    );
    let through = || w.ask(&["passes-through"], json!({}));
    let a = through();
    assert_eq!(a["matched"], 1, "{a}");
    assert!(a["note"].as_str().unwrap().contains("lead"));
    let lead = &a["passes_through"][0];
    assert_eq!(lead["via"]["id"], "tomas");
    assert_eq!(lead["count"], 1);
    let pair = &lead["pairs"][0];
    assert_eq!(pair[0]["entity"]["id"], "ann");
    assert_eq!(pair[0]["count"], 2);
    assert_eq!(
        ids(&pair[0]["records"]),
        [second.id.as_str(), first.id.as_str()]
    );
    assert_eq!(pair[1]["entity"]["id"], "cal");
    assert_eq!(ids(&pair[1]["records"]), [other.id.as_str()]);
    let words = String::from_utf8(w.cli(&["map", "passes-through"]).stdout).unwrap();
    for part in ["Tomas", "Ann", "Cal", "1 pair", "lead", other.id.as_str()] {
        assert!(words.contains(part), "{words}");
    }
    write("ann", "cal", "2026-11-27");
    assert_eq!(through()["matched"], 0);

    // Even a local-only end of the pair keeps the lead and its evidence here.
    let hidden = write("noor", "tomas", "2026-11-28");
    let a = through();
    assert_eq!(a["withheld"], 1);
    assert_eq!(a["passes_through"], json!([]));
    assert!(!a.to_string().contains(hidden.id.as_str()));
    let local = w.open(a["address"].as_str().unwrap());
    assert_eq!(local["passes_through"][0]["count"], 2);
    assert!(local.to_string().contains("Noor Aziz"));
}

/// Issue 187. Two people write about one document in two channels and never to each other.
#[test]
fn what_two_people_share_is_a_link_and_a_lead_until_one_writes_to_the_other() {
    let w = World::with_people(&[("ann", "Ann"), ("cal", "Cal")]);
    let db = w.running.as_ref().unwrap().shared().db();
    let posts = |who: &str, on: &str, channel: &str, doc: &str, source: &str| {
        let text = |s: &str| Field::Text(s.to_owned());
        let said = format!("{BODY} https://docs.example.invalid/{doc}");
        w.saw(
            db,
            "message",
            on,
            &[],
            &[
                ("sender_id", text(&format!("{who}@example.invalid"))),
                ("recipients", text(r#"{"to":[],"cc":[]}"#)),
                ("body_text", text(&said)),
                ("channel_id", text(channel)),
                ("source", text(source)),
            ],
        )
    };
    let first = posts("ann", "2026-11-20", "C-tide", "tide-plan", "work");
    let second = posts("cal", "2026-11-23", "C-mill", "tide-plan", "work");

    let links = || w.ask(&["links", "ann"], json!({"entity":"ann"}));
    let a = links();
    assert_eq!(ties(&a["links"]), ["ann>cal"], "{a}");
    let link = &a["links"][0];
    assert_eq!(link["known"], "observed");
    assert_eq!(link["label"], "Same link in 2 records");
    let words = String::from_utf8(w.cli(&["map", "links", "ann"]).stdout).unwrap();
    assert!(
        words.contains("Same link in 2 records · observed · 2 records\n"),
        "{words}"
    );

    let leads = || {
        let line = ["leads", "--lead", "should_talk"];
        w.ask(&line, json!({"lead":"should_talk"}))
    };
    let a = leads();
    assert_eq!(a["matched"], 1, "{a}");
    assert_eq!(ids(&a["leads"][0]["entities"]), ["ann", "cal"]);
    assert_eq!(
        ids(&a["leads"][0]["records"]),
        [second.id.as_str(), first.id.as_str()]
    );
    let words = String::from_utf8(w.cli(&["map", "leads"]).stdout).unwrap();
    assert!(
        words.contains("They share the link https://docs.example.invalid/tide-plan in 2 records. No record between them in 60 days."),
        "{words}"
    );

    // What they share is in a source kept here, so the lead and its address are too.
    w.message(db, "2026-11-24", "ann", &["cal"], "Hello", "mail", false);
    assert_eq!(leads()["matched"], 0, "one message between them");
    posts("ann", "2026-11-25", "C-tide", "key-list", "work");
    posts("maya", "2026-11-26", "C-mill", "key-list", "private");
    let a = leads();
    assert_eq!((&a["matched"], &a["withheld"]), (&json!(1), &json!(1)));
    assert!(!a.to_string().contains("key-list"), "{a}");
    let local = w.open(a["address"].as_str().unwrap());
    assert!(local.to_string().contains("key-list"));
}

/// A name is never guessed.
#[test]
fn a_near_name_or_a_shared_one_gives_the_candidates() {
    let w = World::new();
    let about = |name: &str| w.ask(&["about", name], json!({"entity":name}));
    let a = about("Rowan Vale");
    assert_eq!(ids(&a["candidates"]), ["rowan-1", "rowan-2"]);
    assert!(a["entity"].is_null());
    let a = about("Kestral");
    assert_eq!(ids(&a["candidates"]), ["kestrel"]);
    assert!(a["entity"].is_null(), "one near name is still a guess");
    let a = about("Zzyzx");
    assert_eq!(a["candidates"], json!([]));
    let a = w.ask(
        &["path", "maya", "Rowan Vale"],
        json!({"entity":"maya","to":"Rowan Vale"}),
    );
    assert_eq!(ids(&a["candidates"]), ["rowan-1", "rowan-2"]);
    assert_eq!(about("rowan-2")["entity"]["id"], "rowan-2");
}

/// The rule of `get_context`: an entity kept on this machine is counted, and not named.
#[test]
fn what_stays_on_this_machine_is_counted_and_not_named() {
    let w = World::new();
    let hidden = |v: &Value| {
        let text = v.to_string().to_lowercase();
        // The caller's own words come back in the question and the address.
        assert!(!text.contains("noor aziz"), "{v}");
    };
    for name in ["noor", "Noor Aziz"] {
        for (line, fields) in [
            (vec!["about", name], json!({"entity":name})),
            (vec!["links", name], json!({"entity":name})),
            (
                vec!["path", name, "maya"],
                json!({"entity":name,"to":"maya"}),
            ),
            (
                vec!["path", "maya", name],
                json!({"entity":"maya","to":name}),
            ),
        ] {
            let a = w.ask(&line, fields);
            assert_eq!(a.as_object().unwrap().len(), 1, "only a link: {a}");
            let shown = w.open(a["link"].as_str().unwrap());
            assert!(shown.to_string().contains("Noor Aziz"));
        }
    }
    let a = w.ask(&["find", "noor"], json!({"words":"noor"}));
    assert_eq!((&a["matched"], &a["withheld"]), (&json!(1), &json!(1)));
    hidden(&a);
    let a = w.ask(&["about", "Noor Azis"], json!({"entity":"Noor Azis"}));
    assert_eq!((&a["candidates"], &a["withheld"]), (&json!([]), &json!(1)));
    hidden(&a);
    let a = w.ask(&["links", "kestrel"], json!({"entity":"kestrel"}));
    assert_eq!((&a["matched"], &a["withheld"]), (&json!(4), &json!(1)));
    hidden(&a);
    let a = w.ask(
        &["path", "dan", "noor"],
        json!({"entity":"dan","to":"noor"}),
    );
    assert_eq!(a.as_object().unwrap().len(), 1);
    // A count would say what is known of it, so this says only that it was not searched.
    let (_, a) = w.http("POST", "/map/find", Some(&json!({"words":"lighthouse"})));
    assert_eq!((&a["matched"], &a["withheld"]), (&json!(0), &json!(0)));
    // Claude searched for who is away, and said that there was no record of it.
    let note = a["note"].as_str().unwrap();
    assert!(
        note.contains("does not mean that there is no record"),
        "{note}"
    );
    assert_eq!(w.open(a["address"].as_str().unwrap())["matched"], 1);
    let dated = json!({"words":"noor","since":"2026-11-25"});
    let (_, a) = w.http("POST", "/map/find", Some(&dated));
    assert_eq!(a["matched"], 0, "the day of its last record is told: {a}");
    assert_eq!(w.open(a["address"].as_str().unwrap())["matched"], 1);

    // With every source kept here, as a new folder has it, only the address goes out.
    fs::write(
        w.root.join("settings.toml"),
        "[endpoints]\ndefault = \"local\"\nwork = \"local\"\n",
    )
    .unwrap();
    let a = w.ask(&["top"], json!({}));
    assert_eq!((&a["matched"], &a["withheld"]), (&json!(10), &json!(10)));
    assert_eq!(a["entities"], json!([]));
    // A caller cannot say it is the screen.
    let why = w.refused("top", json!({"door":"screen"}));
    assert!(why.contains("door"), "{why}");
}

#[test]
fn a_wrong_filter_is_an_error_that_names_the_right_ones() {
    let w = World::new();
    for (question, fields, says) in [
        (
            "top",
            json!({"strength":"weak"}),
            "It takes kind, group, state, since, limit",
        ),
        ("top", json!({"kind":"boat"}), "It has person, supplier"),
        ("top", json!({"group":"boat"}), "It has supplier, person"),
        ("top", json!({"since":"last week"}), "2026-11-30"),
        ("find", json!({}), "needs `words`"),
        (
            "guess",
            json!({}),
            "find, about, links, path, top, quiet, leads",
        ),
    ] {
        let why = w.refused(question, fields);
        assert!(why.contains(says), "{why}");
    }
    let out = w.cli(&["map", "top", "--strength", "weak"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("--strength")
    );
    assert!(!w.cli(&["map"]).status.success());
}

/// Nothing is confirmed, kept or sent.
#[test]
fn a_question_only_reads() {
    let w = World::new();
    let all = || {
        for (question, fields) in [
            ("find", json!({"words":"a"})),
            ("about", json!({"entity":"maya"})),
            ("links", json!({"entity":"maya"})),
            ("path", json!({"entity":"maya","to":"mill"})),
            ("top", json!({})),
            ("quiet", json!({})),
            ("leads", json!({})),
            ("both-ways", json!({})),
            ("passes-through", json!({})),
        ] {
            w.ask(
                &match question {
                    "find" => vec!["find", "a"],
                    "about" => vec!["about", "maya"],
                    "links" => vec!["links", "maya"],
                    "path" => vec!["path", "maya", "mill"],
                    other => vec![other],
                },
                fields,
            );
        }
    };
    let rows = || -> BTreeMap<String, i64> {
        let db = w.running.as_ref().unwrap().shared().db();
        db.read_sql(|c| {
            let names: Vec<String> = c
                .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let count = |name: &String| {
                c.query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |r| {
                    r.get(0)
                })
            };
            names.iter().map(|n| Ok((n.clone(), count(n)?))).collect()
        })
        .unwrap()
    };
    let before = rows();
    all();
    let after = rows();
    for (name, n) in &after {
        assert_eq!(before.get(name).unwrap_or(&0), n, "{name}");
    }
}

/// Issue 256: Compare lists who else a decision touches, the confirmed links of its
/// subject. Dan has two, one each way. A draft is not one of them. Noor is kept on this
/// machine: the screen names her, and the terminal and the agent tool count her only, as
/// `map links` does.
#[test]
fn compare_lists_the_confirmed_links_of_its_subject_and_keeps_what_the_map_keeps() {
    let w = World::new();
    let post = |path: &str, body: Value| {
        let (code, reply) = w.http("POST", path, Some(&body));
        assert_eq!(code, 200, "{path} {body} → {reply}");
        reply
    };
    let draft = |from: &str| {
        post(
            "/intake",
            json!({"action":"draft","input":{"mode":"link","name":"asks for","from":from,
                "to":"dan","sentence":"An invented tie.","answers":["up","weak"]}}),
        )["id"]
            .clone()
    };
    let confirm = |id: Value| post("/intake", json!({"action":"confirm","id":id}));
    let asked = json!({"text":"Ask Dan about the order date?","about":"dan","wait_ms":0});
    let id = post("/recommend", asked)["described"]
        .as_str()
        .unwrap()
        .to_owned();
    let touches = |path: String| {
        let (code, v) = w.http("GET", &path, None);
        assert_eq!(code, 200, "{v}");
        v
    };
    let screen = || touches(format!("/view/compare/{id}/touches"));
    let agent = || touches(format!("/situations/{id}/touches"));
    // Each row as its ends, its label and whether the run plays it, in a fixed order.
    let rows = |v: &Value| {
        let mut rows: Vec<(String, String, String, bool)> = v["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                let text = |v: &Value| v.as_str().unwrap().to_owned();
                let ends = (text(&l["from"]["name"]), text(&l["to"]["name"]));
                (ends.0, ends.1, text(&l["label"]), l["played"] == true)
            })
            .collect();
        rows.sort();
        rows
    };
    let row = |from: &str, to: &str, label: &str| (from.into(), to.into(), label.into(), false);
    let two = vec![
        row("Dan Ortiz", "Kestrel Paper", "buys from · up weak"),
        row("Maya Lin", "Dan Ortiz", "works with · up medium"),
    ];
    let v = screen();
    assert_eq!(rows(&v), two, "{v}");
    assert_eq!((&v["matched"], &v["withheld"]), (&json!(2), &json!(0)));
    // A draft waits for you, and Dan and Pia only share records: neither is listed.
    let pia = draft("pia");
    assert_eq!(rows(&screen()), two);
    assert_eq!(rows(&agent()), two);

    // Noor's records stay here. The screen names her. The other doors count her.
    confirm(draft("noor"));
    let noor = row("Noor Aziz", "Dan Ortiz", "asks for · up weak");
    let v = screen();
    assert_eq!(rows(&v), [two.clone(), vec![noor]].concat(), "{v}");
    let v = agent();
    assert_eq!(rows(&v), two, "{v}");
    assert_eq!((&v["matched"], &v["withheld"]), (&json!(3), &json!(1)));
    assert!(!v.to_string().contains("Noor"), "{v}");
    // The agent tool carries the same rows on the situation's card.
    let listed = w.tool("list_situations", &json!({}));
    let card = listed["structuredContent"]["situations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(card["touches"], v, "{card}");
    // The terminal prints them under the situation.
    let block = |out: &Output| {
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout.clone()).unwrap();
        let block = text.split("\n\n").find(|b| b.starts_with(&id)).unwrap();
        block.to_owned()
    };
    let printed = block(&w.cli(&["recommend", "--wait", "0"]));
    for line in [
        "  Who else this touches:\n",
        "    Maya Lin → Dan Ortiz · works with · up medium · not modelled\n",
        "    Dan Ortiz → Kestrel Paper · buys from · up weak · not modelled\n",
    ] {
        assert!(printed.contains(line), "{line}: {printed}");
    }
    assert!(
        printed.contains("    1 kept on this machine, not shown here."),
        "{printed}"
    );
    assert!(!printed.contains("Noor"), "{printed}");

    // Up to five rows. Every confirmed link is counted.
    confirm(pia);
    confirm(draft("rowan-1"));
    confirm(draft("rowan-2"));
    let v = screen();
    assert_eq!(v["links"].as_array().unwrap().len(), 5, "{v}");
    assert_eq!((&v["matched"], &v["withheld"]), (&json!(6), &json!(0)));
    let v = agent();
    assert_eq!(v["links"].as_array().unwrap().len(), 5, "{v}");
    assert_eq!((&v["matched"], &v["withheld"]), (&json!(6), &json!(1)));

    // With every source kept here, Dan is too: the other doors name and count nothing.
    fs::write(
        w.root.join("settings.toml"),
        "[endpoints]\ndefault = \"local\"\nwork = \"local\"\n",
    )
    .unwrap();
    assert_eq!(
        agent(),
        json!({"kept":true,"matched":0,"withheld":0,"links":[]})
    );
    assert_eq!(screen()["matched"], 6);
    let printed = block(&w.cli(&["recommend", "--wait", "0"]));
    assert!(
        printed.contains("  Who else this touches: kept on this machine, not shown here."),
        "{printed}"
    );
}
