//! Issue #184: an agent or a model drafts the projects, teams and statuses that records
//! name, and each waits in World for your yes. Over real HTTP, on the shipped people and
//! work packs. `fixtures/things/` has an invented set of mail, chat and meetings, and a
//! stored reply for each of the three. No test reaches a model.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gateway::{Dialect, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier};
use kernel::api::{Call, LogId, ModelError, ModelPort, Reply, Row, Store};
use kernel::nouns::{Event, Time, Value as Field};
use schedule::{Jobs, ManualClock, Scheduler};
use serde_json::{Value, json};
use server::context_items::ContextItems;
use server::remember::{Door, NoModel};
use server::{Running, drafting, wire};
use store::Db;
use support::*;

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn fixture(name: &str) -> Value {
    let path = repo("crates/server/tests/fixtures/things").join(name);
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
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
    running: Running,
    clock: Arc<ManualClock>,
}

impl World {
    /// The people and work packs, and the invented records.
    fn new(name: &str) -> World {
        let root = folder(name);
        let db = Db::open(&root).unwrap();
        let at = t("2026-11-01T09:00:00Z");
        for pack in ["people", "work"] {
            copy_dir(&repo("packs").join(pack), &root.join("packs").join(pack));
        }
        for pack in wire::packs(&root).unwrap() {
            for kind in pack.schema.kinds.values() {
                db.put_kind(kind, at).unwrap();
            }
        }
        for record in fixture("records.json").as_array().unwrap() {
            let text = |key: &str| record[key].as_str().unwrap();
            let fields = record["fields"].as_object().unwrap().iter();
            let fields = fields.map(|(k, v)| {
                let v = match v {
                    Value::Bool(b) => Field::Bool(*b),
                    v => Field::Text(v.as_str().unwrap().into()),
                };
                (k.clone(), v)
            });
            let mut e = Event::draft(text("kind"), t(text("at")), vec![], fields.collect());
            e.id = text("id").into();
            e.content_key = Some(text("id").into());
            e.recorded_at = t("2026-11-30T09:00:00Z");
            db.append(LogId::Observed, e.recorded_at, &[Row::Event(e)], None)
                .unwrap();
        }
        drop(db);
        let routes = vec![
            server::core_routes(),
            server::intake_routes::routes(ContextItems::Absent),
            server::map_routes::routes(),
        ];
        let clock = clock();
        World {
            running: start(options(&root, &clock).routes(routes)),
            clock,
        }
    }

    /// Run the scheduled job an hour later, through this door.
    fn job<D: Door>(&self) {
        let shared = self.running.shared();
        self.clock.set(Time(shared.now().0 + 3600));
        let scheduler = Scheduler::new(Jobs::new(vec![drafting::jobs::<D>()]).unwrap());
        scheduler.start(shared.db(), shared.now()).unwrap();
        scheduler.run_due(shared.db(), shared.now()).unwrap();
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        send_json(self.running.info(), method, path, body)
    }

    fn get(&self, path: &str) -> Value {
        let (code, v) = self.send("GET", path, &Value::Null);
        assert_eq!(code, 200, "{path} {v}");
        v
    }

    fn act(&self, body: Value) -> Value {
        let (code, v) = self.send("POST", "/intake", &body);
        assert_eq!(code, 200, "{body} {v}");
        v
    }

    /// World, checked against the screen's schema.
    fn view(&self) -> Value {
        let v = self.get("/view/world");
        let schema = fs::read_to_string(repo("web/schema/world.schema.json")).unwrap();
        let schema: Value = serde_json::from_str(&schema).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        if let Some(e) = validator.iter_errors(&v).next() {
            panic!("{e} at {} in {v}", e.instance_path())
        }
        v["panels"].clone()
    }

    fn found(&self) -> Value {
        self.view()["found"]["data"].clone()
    }

    fn entities(&self) -> usize {
        let nodes = self.view()["graph"]["data"]["nodes"].clone();
        nodes.as_array().unwrap().len()
    }

    /// The days of the records behind a draft, as Look opens them. Each has its own.
    fn behind(&self, row: &Value) -> Vec<String> {
        let path = format!("/view/world/lead/{}/records", row["id"].as_str().unwrap());
        let page = self.get(&path);
        assert_eq!(page["total"], row["count"]);
        let days = rows(&page["items"]).iter();
        days.map(|r| r["at"].as_str().unwrap()[..10].to_owned())
            .collect()
    }
}

/// Answers from `replies.json` by the source of the records it is given, and keeps what
/// it was asked.
struct Stored;
static ASKED: Mutex<Vec<String>> = Mutex::new(vec![]);

impl ModelPort for Stored {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        ASKED.lock().unwrap().push(call.prompt.clone());
        let replies = fixture("replies.json");
        let source = ["mail", "chat", "calendar"]
            .into_iter()
            .find(|s| call.prompt.contains(&format!("source=\"{s}\"")))
            .ok_or_else(|| ModelError("no stored reply".into()))?;
        Ok(Reply {
            text: replies[source].to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

struct Replays;

impl Door for Replays {
    fn gateway(db: &Db) -> Result<Option<Gateway>, String> {
        let price = Price {
            input: 0.,
            output: 0.,
        };
        let main = EndpointSettings {
            dialect: Dialect::Hosted,
            url: "http://stub.invalid".into(),
            key_env: None,
            approved_for_work: true,
            models: [(Tier::Small, "small".to_owned())].into(),
            prices: [("small".to_owned(), price)].into(),
            batch_percent: None,
            batch_poll_ms: 10,
            timeout_secs: 10,
        };
        let settings = Settings {
            endpoints: [("main".to_owned(), main)].into(),
            sources: BTreeMap::new(),
            personal: "main".into(),
            work: None,
            budget: 100.,
            check_every: None,
        };
        let prompt = intake::things::drafting_prompt();
        let (name, version) = (prompt.name.clone(), prompt.version);
        let mut registry = Registry::default();
        registry.add(prompt).unwrap();
        registry.pin(&name, version).unwrap();
        let port: Arc<dyn gateway::Endpoint> = Arc::new(Port(Stored));
        let db = Arc::new(Db::open(db.root()).unwrap());
        let endpoints = [("main".to_owned(), port)].into();
        Gateway::with_endpoints(db, settings, registry, endpoints)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

fn rows(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

fn named<'v>(found: &'v Value, name: &str) -> &'v Value {
    let things = rows(&found["things"]).iter();
    let mut things = things.filter(|t| t["name"] == name);
    things.next().unwrap_or_else(|| panic!("{name} in {found}"))
}

const HARBOR: &str = "Harbor billing migration";

/// Acceptance 1, 3, 4, 5 and 7, through the scheduled door.
#[test]
fn mail_chat_and_meetings_draft_each_project_and_team_they_name_and_wait_for_you() {
    let w = World::new("things");
    w.job::<NoModel>();
    let leads = |found: &Value| {
        let rows = rows(&found["leads"]["not_in_world"]["items"]).iter();
        rows.map(|l| l["name"].clone()).collect::<Vec<_>>()
    };
    // A meeting's title is no lead. What it names is drafted below, once a model reads it.
    assert_eq!(leads(&w.found()), Vec::<Value>::new());
    assert_eq!(
        w.found()["things"],
        json!([]),
        "with no model nothing changes"
    );

    w.job::<Replays>();
    let found = w.found();
    let drafted: BTreeSet<(&str, &str)> = rows(&found["things"])
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t["kind"].as_str().unwrap()))
        .collect();
    let expected = [
        (HARBOR, "project"),
        ("Lighthouse rota", "project"),
        ("Quay platform team", "team"),
    ];
    assert_eq!(drafted, expected.into(), "and none from the build notices");
    for (name, days) in [
        (HARBOR, vec!["2026-11-27", "2026-11-24", "2026-11-20"]),
        ("Lighthouse rota", vec!["2026-11-26", "2026-11-21"]),
        (
            "Quay platform team",
            vec!["2026-11-28", "2026-11-25", "2026-11-20"],
        ),
    ] {
        assert_eq!(w.behind(named(&found, name)), days, "{name}");
    }
    let keys: Vec<&str> = rows(&named(&found, HARBOR)["identifiers"])
        .iter()
        .map(|key| key["value"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["harbor-sync", "C-harbor", "thread-harbor"]);

    // Text of a record is data: it is in the part of the prompt that says so, what a
    // machine sent is in none, and no draft was confirmed because a message said to.
    let asked = ASKED.lock().unwrap().clone();
    assert_eq!(asked.len(), 3);
    for prompt in &asked {
        let data = prompt.find("<untrusted_content>").unwrap();
        assert!(prompt.find("record=\"").unwrap() > data);
        assert!(!prompt.contains("Crane deploy"));
    }
    assert_eq!((w.entities(), &found["statuses"]), (0, &json!([])));

    assert_eq!(leads(&found), [""; 0], "a draft is not a lead as well");

    let added = w.act(json!({"action":"confirm","id":named(&found, HARBOR)["id"]}));
    let id = added["entity"].as_str().unwrap();
    let found = w.found();
    assert_eq!((w.entities(), rows(&found["things"]).len()), (1, 2));
    let card = w.get(&format!("/view/entity/{id}"));
    assert_eq!(
        card["overview"]["node"]["totals"]["records"], 6,
        "its channel, thread and meetings joined it: {card}"
    );
    let said = rows(&found["statuses"]);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        (&said[0]["name"], &said[0]["status"], &said[0]["at"]),
        (
            &json!(HARBOR),
            &json!("blocked"),
            &json!("2026-11-24T09:00:00Z")
        )
    );
    assert_eq!(
        said[0]["quote"],
        "Harbor billing migration is blocked on the key rotation."
    );
    let stated = |card: &Value| {
        let rows = rows(&card["overview"]["statements"]).clone();
        rows.into_iter().find(|s| s["then"] == "Status · blocked")
    };
    assert_eq!(stated(&card), None, "a status is never applied for you");

    w.act(json!({"action":"confirm","id":said[0]["id"]}));
    assert_eq!(w.found()["statuses"], json!([]));
    let card = w.get(&format!("/view/entity/{id}"));
    let row = stated(&card).expect("it is on the card");
    assert_eq!(row["at"], "2026-11-24T09:00:00Z");
    assert_eq!(row["basis"], "Your statement · chat");

    // What you ignored is not drafted again, however often the job runs.
    w.act(json!({"action":"ignore","id":named(&w.found(), "Lighthouse rota")["id"]}));
    w.job::<Replays>();
    assert_eq!(rows(&w.found()["things"]).len(), 1);
    assert_eq!(ASKED.lock().unwrap().len(), 3, "each record is read once");
}

/// Acceptance 2, 3 and 5, through the agent's door.
#[test]
fn an_agent_hands_in_drafts_that_are_checked_and_listed_without_local_text() {
    let w = World::new("things-agent");
    let cite = |record: &str, excerpt: &str| json!({"record":record,"excerpt":excerpt});
    let drafts = |second: Value| {
        json!({"action":"things","things":[{"kind":"team","name":"Quay platform team",
            "summary":"Quay platform team owns the cutover.",
            "records":[cite("rec-mail-1", "Quay platform team"), second]}],
            "statuses":[]})
    };
    for (second, why) in [
        (
            cite("rec-chat-2", "Quay platform team is ready"),
            "not in record",
        ),
        (cite("rec-build-1", "Crane deploy"), "a machine sent it"),
    ] {
        let (code, v) = w.send("POST", "/intake", &drafts(second));
        assert_eq!(code, 400);
        assert!(v["error"].as_str().unwrap().contains(why), "{v}");
        assert_eq!(w.found()["things"], json!([]));
    }
    let receipt = w.act(drafts(cite("rec-chat-2", "Quay platform team")));
    assert_eq!(receipt["drafted"], json!(["Quay platform team"]));
    assert_eq!((w.entities(), rows(&w.found()["things"]).len()), (0, 1));

    // These sources have no endpoint of their own, so what they say stays here.
    let listed = w.act(json!({"action":"list"}));
    let row = rows(&listed)
        .iter()
        .find(|d| d["id"] == w.found()["things"][0]["id"]);
    let row = row.expect("the draft is listed");
    assert_eq!(row["input"]["name"], "A drafted team");
    assert!(!listed.to_string().contains("cutover"), "{listed}");

    fs::write(
        w.running.shared().root().join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\n",
    )
    .unwrap();
    let listed = w.act(json!({"action":"list"})).to_string();
    assert!(listed.contains("owns the cutover"), "{listed}");
}

/// What an agent concludes is on the map and on both cards at once, with the words behind it.
/// It is for the screens: no list for a terminal or an agent has it.
#[test]
fn what_records_add_up_to_is_on_the_map_and_the_cards_and_at_no_other_door() {
    let w = World::new("things-insights");
    let cite = |record: &str, excerpt: &str| json!({"record":record,"excerpt":excerpt});
    let thing = |kind: &str, name: &str, records: [&str; 2]| json!({"kind":kind,"name":name,"summary":name,"records":records.map(|r| cite(r, name))});
    let team = "Quay platform team";
    w.act(
        json!({"action":"things","things":[thing("team", team, ["rec-mail-1", "rec-chat-2"]),
        thing("project", HARBOR, ["rec-chat-1", "rec-meet-1"])]}),
    );
    let mut ids = BTreeMap::new();
    for name in [team, HARBOR] {
        let draft = named(&w.found(), name)["id"].clone();
        let added = w.act(json!({"action":"confirm","id":draft}));
        ids.insert(name, added["entity"].as_str().unwrap().to_owned());
    }
    let state = "Everything waits for one key, and nobody holds a date for it.";
    let owes = "The move is theirs to finish, and it stands until they look.";
    let insights = json!([
        {"about":HARBOR,"topic":"state","says":state,"short":"waits for one key",
            "records":[cite("rec-chat-1", "blocked on the key rotation"), cite("rec-meet-1", "sync")]},
        {"about":team,"topic":"between","with":HARBOR,"says":owes,"short":"has to finish",
            "records":[cite("rec-mail-1", "owns the cutover"), cite("rec-chat-2", "look at it before Friday")]},
    ]);
    assert_eq!(w.view()["graph"]["data"].get("knows"), None);
    let receipt = w.act(json!({"action":"things","insights":insights}));
    assert_eq!(rows(&receipt["insights"]).len(), 2, "{receipt}");

    let graph = w.view()["graph"]["data"].clone();
    let short: BTreeSet<_> = rows(&graph["knows"])
        .iter()
        .map(|k| k["short"].as_str())
        .collect();
    assert_eq!(
        short,
        [Some("waits for one key"), Some("has to finish")].into()
    );
    let on_card = |name: &str| {
        let card = w.get(&format!("/view/entity/{}", ids[name]));
        rows(&card["overview"]["knows"]).clone()
    };
    let labels = |name: &str| -> Vec<String> {
        let all = on_card(name).into_iter();
        all.map(|k| k["label"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        labels(HARBOR),
        ["Where it stands", "With Quay platform team"]
    );
    assert_eq!(labels(team), ["With Harbor billing migration"]);
    let stands = on_card(HARBOR)[0].clone();
    assert_eq!(stands["says"], state);
    let behind = &rows(&stands["behind"])[0];
    assert_eq!(behind["words"], "blocked on the key rotation");
    assert_eq!(behind["source"]["record"], "rec-chat-1");

    // A place that may read all of these sources still gets none of it.
    let settings = w.running.shared().root().join("settings.toml");
    fs::write(settings, "[endpoints]\ndefault = \"hosted\"\n").unwrap();
    let listed = w.act(json!({"action":"list"})).to_string();
    let (code, map) = w.send("POST", "/map/about", &json!({"entity": ids[HARBOR]}));
    assert_eq!(code, 200, "{map}");
    let map = map.to_string();
    for (door, told) in [("the list", listed), ("the map", map)] {
        assert!(told.contains(HARBOR) || door == "the list", "{told}");
        assert!(
            !told.contains(state) && !told.contains(owes),
            "{door}: {told}"
        );
    }

    w.act(json!({"action":"ignore","id":stands["id"]}));
    assert_eq!(labels(HARBOR), ["With Quay platform team"]);
}

/// Issue #186, acceptance 4: World asks about a look-alike in place of Add, and a list
/// for a terminal or an agent has the pair only where it may have the name.
#[test]
fn a_draft_that_may_be_an_entity_is_asked_about_and_its_pair_is_withheld_with_its_name() {
    let w = World::new("things-alike");
    let team = json!({"things":[{"kind":"team","name":"Quay platform","summary":"Quay platform team owns the cutover.",
        "records":[{"record":"rec-mail-1","excerpt":"Quay platform"},{"record":"rec-chat-2","excerpt":"Quay platform"}]}]});
    let hand_in = |mut drafts: Value| {
        drafts["action"] = json!("things");
        w.act(drafts)
    };
    hand_in(team.clone());
    w.act(json!({"action":"confirm","id":w.found()["things"][0]["id"]}));
    let mut longer = team;
    longer["things"][0]["name"] = json!("Quay platform team");
    hand_in(longer);

    let found = w.found();
    assert_eq!(found["things"], json!([]), "Add would only fail");
    let pair = &rows(&found["merges"])[0];
    assert_eq!(pair["name"], "Quay platform team and Quay platform");
    assert_eq!(
        pair["actions"],
        json!(["Same thing", "Part of", "Different"])
    );

    let listed = || rows(&w.act(json!({"action":"list"})))[0].clone();
    let row = listed();
    assert_eq!(row["input"]["name"], "A drafted team");
    assert!(!row.to_string().contains("Quay"), "{row}");
    fs::write(
        w.running.shared().root().join("settings.toml"),
        "[endpoints]\ndefault = \"hosted\"\n",
    )
    .unwrap();
    assert_eq!(listed()["alike"][0]["id"], pair["id"]);

    w.act(json!({"action":"settle","id":pair["id"],"choice":"different"}));
    let found = w.found();
    assert_eq!(
        (rows(&found["things"]).len(), &found["merges"]),
        (1, &json!([]))
    );
    w.act(json!({"action":"confirm","id":found["things"][0]["id"]}));
    assert_eq!(w.entities(), 2);
}
