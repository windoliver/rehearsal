//! Issue 172: one map model for every kind. The server runs as it does in the app, over
//! invented worlds: the `_toy` pack, the shipped delivery, money and people packs, and a
//! pack this file writes for itself.

#[path = "fixtures/history.rs"]
#[allow(dead_code)]
mod history;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::api::{LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{Forecast, Origin, SetupKey};
use kernel::nouns::{Entity, EntityId, Event, EventId, Relation, Time, Value as Field};
use kernel::questions::Distribution;
use schedule::ManualClock;
use serde_json::{Value, json};
use server::context_items::ContextItems;
use server::{Running, wire};
use store::Db;
use support::*;

const ADDED: &str = "2026-11-01T09:00:00Z";
const LATELY: &str = "2026-11-28T10:00:00Z";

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

/// One entity: its id, its kind, its keys and what you stated about it.
type Thing<'a> = (
    &'a str,
    &'a str,
    &'a [(&'a str, &'a str)],
    &'a [(&'a str, f64)],
);

struct World {
    running: Running,
    clock: Arc<ManualClock>,
    next: std::cell::Cell<usize>,
}

impl World {
    /// A data folder holding these packs and these things, and the app running on it.
    fn new(name: &str, packs: &[&str], own: &[(&str, &str)], things: &[Thing]) -> World {
        let root = folder(name);
        for pack in packs {
            copy_dir(&repo("packs").join(pack), &root.join("packs").join(pack));
        }
        for (file, text) in own {
            let path = root.join("packs").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let db = Db::open(&root).unwrap();
        for pack in wire::packs(&root).expect("the packs load") {
            for kind in pack.schema.kinds.values() {
                db.put_kind(kind, t(ADDED)).unwrap();
            }
        }
        for (id, kind, keys, stated) in things {
            let text = |(k, v): &(&str, &str)| ((*k).to_owned(), (*v).to_owned());
            db.put_entity(
                &Entity {
                    id: (*id).into(),
                    kind: (*kind).into(),
                    keys: keys.iter().map(text).collect(),
                    stated: stated
                        .iter()
                        .map(|(k, v)| ((*k).to_owned(), Field::Number(*v)))
                        .collect(),
                },
                t(ADDED),
            )
            .unwrap();
        }
        drop(db);
        let routes = vec![
            server::core_routes(),
            server::intake_routes::routes(ContextItems::Absent),
            server::map_routes::routes(),
            server::status_note::routes(),
        ];
        let clock = clock();
        World {
            running: start(options(&root, &clock).routes(routes)),
            clock,
            next: 0.into(),
        }
    }

    /// Put one record in the observed log, as an import leaves it.
    fn saw(&self, kind: &str, at: &str, names: &[&str], fields: &[(&str, &str)]) -> String {
        let n = self.next.get();
        self.next.set(n + 1);
        let db = self.running.shared().db();
        let now = self.running.shared().now();
        let mut e = Event::draft(
            kind,
            t(at),
            names.iter().map(|id| (*id).into()).collect(),
            fields
                .iter()
                .map(|(k, v)| {
                    let v = match *v {
                        "true" => Field::Bool(true),
                        "false" => Field::Bool(false),
                        // An account's number is text: its leading zeros are part of it.
                        v if v.starts_with('0') => Field::Text(v.into()),
                        v => v.parse().map_or(Field::Text(v.into()), Field::Number),
                    };
                    ((*k).to_owned(), v)
                })
                .collect(),
        );
        e.id = format!("rec-{n:03}").as_str().into();
        e.recorded_at = now;
        e.content_key = Some(e.id.to_string());
        let id = e.id.to_string();
        db.append(LogId::Observed, now, &[Row::Event(e)], None)
            .unwrap();
        id
    }

    fn message(&self, at: &str, from: &str, to: &[&str], subject: &str) -> String {
        let mine = (from == "sam@example.invalid").to_string();
        let to = serde_json::to_string(to).unwrap();
        self.saw(
            "message",
            at,
            &[],
            &[
                ("sender_id", from),
                ("recipients", &to),
                ("is_from_self", &mine),
                ("subject", subject),
                ("body_text", "An invented line."),
                ("source", "mail"),
            ],
        )
    }

    fn get(&self, path: &str) -> Value {
        let (code, v) = send_json(self.running.info(), "GET", path, &Value::Null);
        assert_eq!(code, 200, "{path} {v}");
        let screen = path.split(['/', '?']).nth(2).unwrap();
        validate(screen, &v);
        v
    }

    fn post(&self, body: Value) -> Value {
        let (code, v) = send_json(self.running.info(), "POST", "/intake", &body);
        assert_eq!(code, 200, "{body} {v}");
        v
    }

    fn map(&self) -> Value {
        self.get("/view/world")["panels"]["graph"]["data"].clone()
    }

    /// An entity's part of the map. Whatever its kind, what is attached to it adds up to
    /// the totals on its node.
    fn card(&self, id: &str) -> Value {
        let card = self.get(&format!("/view/entity/{id}"))["overview"].clone();
        for g in card["attached"].as_array().unwrap() {
            let kind = g["type"].as_str().unwrap();
            let total = match kind {
                "topics" => continue,
                _ => &card["node"]["totals"][kind],
            };
            assert_eq!(g["total"], *total, "{kind} of {id}");
            let shown = total.as_u64().unwrap().min(3);
            assert_eq!(g["items"].as_array().unwrap().len() as u64, shown);
        }
        card
    }

    fn page(&self, id: &str, page: usize) -> Value {
        self.records(id, &format!("page={page}"))
    }

    fn records(&self, id: &str, query: &str) -> Value {
        let path = format!("/view/entity/{id}/records?{query}");
        let (code, v) = send_json(self.running.info(), "GET", &path, &Value::Null);
        assert_eq!(code, 200, "{path} {v}");
        v
    }

    /// Draft a link, as World and the CLI do.
    fn draft(&self, from: &str, to: &str, name: &str, strength: &str) -> Value {
        self.post(
            json!({"action":"draft","input":{"mode":"link","name":name,"from":from,"to":to,
            "sentence":"An invented tie.","answers":["up",strength]}}),
        )["id"]
            .clone()
    }
}

fn validate(name: &str, view: &Value) {
    let text = fs::read_to_string(repo("web/schema").join(format!("{name}.schema.json"))).unwrap();
    let schema: Value = serde_json::from_str(&text).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    if let Some(e) = validator.iter_errors(view).next() {
        panic!("{e} at {} in {view}", e.instance_path())
    }
}

/// One field of each row of a page.
fn column<'m>(page: &'m Value, field: &str) -> Vec<&'m str> {
    let rows = page["items"].as_array().unwrap().iter();
    rows.map(|r| r[field].as_str().unwrap()).collect()
}

fn node<'m>(map: &'m Value, id: &str) -> &'m Value {
    let nodes = map["nodes"].as_array().unwrap();
    nodes
        .iter()
        .find(|n| n["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not on the map: {map}"))
}

fn links<'m>(map: &'m Value, from: &str, to: &str) -> Vec<&'m Value> {
    let ends = |l: &&Value| {
        (l["from"] == from && l["to"] == to)
            || (l["known"] == "observed" && l["from"] == to && l["to"] == from)
    };
    map["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(ends)
        .collect()
}

const HARBOUR: &[(&str, &str)] = &[
    (
        "harbour/pack.yaml",
        "pack: harbour\nversion: 0.1.0\nkernel: '>=1.0 <2.0'\npurpose: an invented harbour\n",
    ),
    (
        "harbour/kinds/berth.yaml",
        "kind: harbour/berth
version: 1
about: a place where one boat ties up, such as berth 4
keys: [berth_no]
attributes:
  arrivals:
    type: number
    unit: boats
    about: boats that tied up, counted from your records
    observer: {count: {event: harbour/moored}}
  stay: {type: number, unit: hours, about: how long you expect a boat to stay}
events:
  harbour/moored:
    version: 1
    about: a boat tied up at the berth
    fields:
      length: {type: number, unit: metres}
  harbour/left:
    version: 1
    about: the boat left the berth
relations:
  harbour/run_by:
    version: 1
    about: the office that assigns the berth
    to: harbour/office
",
    ),
    (
        "harbour/kinds/office.yaml",
        "kind: harbour/office\nversion: 1\n",
    ),
    (
        "harbour/behaviours/stay.yaml",
        "behaviour: harbour/stay-v1
kind: harbour/berth
about: a boat leaves after the stay you expect
governs: {event: harbour/left}
form: stated_range
form_version: '1'
grounding: assumed
on: [harbour/moored]
reads: [stay]
emits: [harbour/left]
params: {delay: stay, unit: hours}
assumed: {param: delay, low: 2, best: 4, high: 8, sure: 0.8}
",
    ),
];

/// What the harbour pack says about the map.
const TUNED: (&str, &str) = (
    "harbour/map.yaml",
    "groups: {The waterfront: [harbour/berth, harbour/office]}
depends_on: [harbour/run_by]
lead: {harbour/berth: [arrivals]}
",
);

/// Point 7: a pack tunes its part of the map with data alone.
#[test]
fn a_pack_says_its_groups_its_dependencies_and_which_attributes_lead() {
    let things: &[Thing] = &[
        ("berth-4", "harbour/berth", &[("berth_no", "B4")], &[]),
        ("north-office", "harbour/office", &[], &[]),
        ("south-office", "harbour/office", &[], &[]),
        ("tank-a", "_toy/tank", &[("tag", "A")], &[]),
        ("pump-1", "_toy/pump", &[("serial", "P-001")], &[]),
    ];
    // Beside `run_by`, a relation that is not a dependency.
    let mut berth = HARBOUR[1].1.to_owned();
    berth.push_str(
        "  harbour/near:
    version: 1
    about: the office next to the berth
    to: harbour/office
",
    );
    let plain = [HARBOUR[0], (HARBOUR[1].0, &*berth), HARBOUR[2], HARBOUR[3]];
    let read = |name: &str, own: &[(&str, &str)]| {
        let w = World::new(name, &["_toy"], own, things);
        for (kind, from, to) in [
            ("harbour/run_by", "berth-4", "north-office"),
            ("harbour/near", "berth-4", "south-office"),
            ("_toy/fed_by", "tank-a", "pump-1"),
        ] {
            let r = Relation {
                kind: kind.into(),
                from: from.into(),
                to: to.into(),
                since: t("2026-10-01T00:00:00Z"),
                until: None,
            };
            let db = w.running.shared().db();
            db.put_relation(&r, t(ADDED)).unwrap();
        }
        let map = w.map();
        let first = w.card("berth-4")["details"]["attributes"][0]["name"].clone();
        let groups: Vec<Value> = map["groups"].as_array().unwrap().clone();
        let names = groups
            .iter()
            .map(|g| g["name"].as_str().unwrap().to_owned());
        let score = |id: &str| node(&map, id)["score"].as_u64().unwrap();
        let scores = ["north-office", "south-office", "pump-1"].map(score);
        assert_eq!(
            score("berth-4"),
            score("north-office") + score("south-office"),
            "both ends of each confirmed dependency count toward attention"
        );
        assert!(
            w.card("berth-4")["why"]
                .as_str()
                .unwrap()
                .contains("outgoing")
        );
        w.running.stop();
        (names.collect::<Vec<_>>(), groups, scores, first)
    };
    let (names, _, [north, south, pump], first) = read("map-untuned", &plain);
    assert_eq!(names, ["berth", "office", "tank", "pump"]);
    assert!(
        north > 0 && north == south && south == pump,
        "every link counts"
    );
    assert_eq!(first, "stay", "the one a behaviour reads");

    let tuned = [&plain[..], &[TUNED]].concat();
    let (names, groups, [north, south, pump], first) = read("map-tuned", &tuned);
    assert_eq!(names, ["The waterfront", "tank", "pump"]);
    assert_eq!(groups[0]["kinds"], json!(["berth", "office"]));
    assert_eq!(groups[0]["entities"], 3);
    assert!(
        north > 0 && south == 0,
        "only what it lists: {north} {south}"
    );
    assert_eq!(pump, north, "another pack's links are not touched");
    assert_eq!(first, "arrivals");
}

/// Issue 167, points 2 and 9: a link counts for more when what it comes from matters more,
/// and one order serves the map, a list and what is attached. Both offices run two berths.
#[test]
fn an_office_ranks_higher_when_the_berth_it_runs_matters_more() {
    let w = World::new(
        "map-importance",
        &[],
        HARBOUR,
        &[
            ("berth-1", "harbour/berth", &[("berth_no", "B1")], &[]),
            ("berth-2", "harbour/berth", &[("berth_no", "B2")], &[]),
            ("berth-3", "harbour/berth", &[("berth_no", "B3")], &[]),
            ("office-a", "harbour/office", &[], &[]),
            ("office-b", "harbour/office", &[], &[]),
        ],
    );
    for (from, to) in [
        ("berth-1", "office-a"),
        ("berth-2", "office-b"),
        ("berth-3", "office-a"),
        ("berth-3", "office-b"),
    ] {
        let r = Relation {
            kind: "harbour/run_by".into(),
            from: from.into(),
            to: to.into(),
            since: t("2026-10-01T00:00:00Z"),
            until: None,
        };
        w.running.shared().db().put_relation(&r, t(ADDED)).unwrap();
    }
    for _ in 0..30 {
        w.saw("harbour/moored", LATELY, &["B2"], &[]);
    }
    // Too long ago to count for either. It puts berth 3 and office A on a record together.
    w.saw(
        "harbour/moored",
        "2026-09-01T10:00:00Z",
        &["B3", "office-a"],
        &[],
    );
    let map = w.map();
    let score = |id: &str| node(&map, id)["score"].as_u64().unwrap();
    assert_eq!(
        ["berth-1", "berth-2", "berth-3", "office-a", "office-b"].map(score),
        // Berth 2 scores 18, so the link from it counts 1.18 times.
        [3, 18, 6, 6, 7]
    );
    let mut nodes: Vec<&Value> = map["nodes"].as_array().unwrap().iter().collect();
    nodes.sort_by_key(|n| n["place"].as_u64());
    let ids = |rows: &[&Value]| -> Vec<String> {
        rows.iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let order = ["berth-2", "office-b", "berth-3", "office-a", "berth-1"];
    assert_eq!(ids(&nodes), order);
    let (code, top) = send_json(w.running.info(), "GET", "/view/map?ask=top", &Value::Null);
    assert_eq!(code, 200, "{top}");
    let top = &top["data"]["entities"];
    assert_eq!(
        ids(&top.as_array().unwrap().iter().collect::<Vec<_>>()),
        order
    );
    // Both links are as strong. The one to the office that matters more is first, though
    // only the other is on a record with the berth.
    let card = w.card("berth-3");
    let links = card["attached"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["type"] == "links")
        .unwrap()["items"]
        .clone();
    assert_eq!(
        ids(&links.as_array().unwrap().iter().collect::<Vec<_>>()),
        ["office-b", "office-a"]
    );
    w.running.stop();
}

/// Thirty recent records add all that records can. Of two with more than that, the one on
/// the newest record came first, whatever each of them was on.
#[test]
fn of_two_with_the_same_score_the_one_on_more_records_leads() {
    let w = World::new(
        "map-same-score",
        &[],
        HARBOUR,
        &[
            ("berth-1", "harbour/berth", &[("berth_no", "B1")], &[]),
            ("berth-2", "harbour/berth", &[("berth_no", "B2")], &[]),
        ],
    );
    for (berth, records) in [("B1", 31), ("B2", 40)] {
        for _ in 0..records {
            w.saw("harbour/moored", LATELY, &[berth], &[]);
        }
    }
    w.saw("harbour/moored", "2026-12-01T10:00:00Z", &["B1"], &[]);
    let map = w.map();
    let of = |id: &str| {
        [
            node(&map, id)["score"].clone(),
            node(&map, id)["place"].clone(),
        ]
    };
    assert_eq!(of("berth-2")[0], of("berth-1")[0]);
    assert_eq!([of("berth-2")[1].clone(), of("berth-1")[1].clone()], [1, 2]);
    w.running.stop();
}

/// Issue 167, point 9: the screen draws the first few of these, so what matters most leads.
/// By name they come the other way round.
#[test]
fn links_seen_in_records_lead_with_what_matters_most() {
    let berth = |n: usize| ["B1", "B2", "B3", "B4", "B5", "B6"][n - 1];
    let keys: Vec<[(&str, &str); 1]> = (1..=6).map(|n| [("berth_no", berth(n))]).collect();
    let w = World::new(
        "map-seen-order",
        &[],
        HARBOUR,
        &[
            ("berth-1", "harbour/berth", &keys[0], &[]),
            ("berth-2", "harbour/berth", &keys[1], &[]),
            ("berth-3", "harbour/berth", &keys[2], &[]),
            ("berth-4", "harbour/berth", &keys[3], &[]),
            ("berth-5", "harbour/berth", &keys[4], &[]),
            ("berth-6", "harbour/berth", &keys[5], &[]),
        ],
    );
    // One record each with berth 1. Alone, berth 3 has ten more and berth 4 thirty.
    for (n, more) in [(2, 0), (3, 10), (4, 30)] {
        w.saw("harbour/moored", LATELY, &[berth(1), berth(n)], &[]);
        for _ in 0..more {
            w.saw("harbour/moored", LATELY, &[berth(n)], &[]);
        }
    }
    // Berths 5 and 6 are on no record with it. Their records hold the same address.
    let plan = [("url", "https://docs.example.invalid/d/harbour-plan")];
    for n in [1, 5, 6] {
        w.saw("harbour/moored", LATELY, &[berth(n)], &plan);
    }
    for _ in 0..20 {
        w.saw("harbour/moored", LATELY, &[berth(6)], &[]);
    }
    let card = w.card("berth-1");
    let links: Vec<_> = card["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["id"].as_str().unwrap(), l["records"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        links,
        [
            ("berth-4", 1),
            ("berth-3", 1),
            ("berth-2", 1),
            ("berth-6", 0),
            ("berth-5", 0)
        ]
    );
    w.running.stop();
}

/// A file that names what its pack does not declare is refused when the pack is added.
#[test]
fn a_pack_whose_map_file_is_wrong_is_not_installed() {
    for (text, says) in [
        (
            "groups: {Docks: [harbour/pier]}",
            "harbour/pier is not a kind",
        ),
        (
            "groups: {Docks: [people/person]}",
            "people/person is not a kind",
        ),
        (
            "groups: {A: [harbour/berth], B: [harbour/berth]}",
            "two groups",
        ),
        (
            "depends_on: [harbour/owned_by]",
            "not a relation of this pack",
        ),
        ("lead: {harbour/berth: [depth]}", "has no attribute depth"),
        ("colour: blue", "`groups`, `depends_on` and `lead`"),
    ] {
        let root = folder("map-file");
        let db = Db::open(&root).unwrap();
        let add = |text: &str| {
            let mut pack = intake::packs::Folder::new(&db).unwrap();
            for (path, text) in HARBOUR.iter().copied().chain([(TUNED.0, text)]) {
                let path = path.strip_prefix("harbour/").unwrap();
                pack.put(path, text.as_bytes()).unwrap();
            }
            intake::packs::add(&db, pack, &[]).map_err(|e| format!("{e:#}"))
        };
        let why = add(text).unwrap_err();
        assert!(why.contains(says) && why.contains("map.yaml"), "{why}");
        assert!(!root.join("packs/harbour").exists());
        add(TUNED.1).unwrap();
    }
}

/// Points 1, 5 and 6: nothing in the app's code changes for a pack to be on the map.
#[test]
fn every_kind_of_an_installed_pack_is_on_the_map() {
    let w = World::new(
        "map-packs",
        &["_toy"],
        HARBOUR,
        &[
            (
                "tank-a",
                "_toy/tank",
                &[("tag", "A")],
                &[("capacity", 100.)],
            ),
            ("pump-1", "_toy/pump", &[("serial", "P-001")], &[]),
            (
                "berth-4",
                "harbour/berth",
                &[("berth_no", "B4")],
                &[("stay", 5.)],
            ),
            ("south-office", "harbour/office", &[], &[]),
        ],
    );
    w.saw("_toy/level", LATELY, &["tank-a"], &[("litres", "66")]);
    w.saw(
        "_toy/level",
        "2026-11-20T10:00:00Z",
        &["tank-a"],
        &[("litres", "30")],
    );
    w.saw("_toy/filled", LATELY, &["pump-1"], &[("litres", "36")]);
    w.saw("harbour/moored", LATELY, &["berth-4"], &[("length", "11")]);
    let map = w.map();

    let groups: BTreeMap<&str, &Value> = map["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["id"].as_str().unwrap(), g))
        .collect();
    assert_eq!(
        groups.keys().copied().collect::<Vec<_>>(),
        ["_toy/pump", "_toy/tank", "harbour/berth", "harbour/office"]
    );
    assert_eq!(map["start"], "berth-4", "no exchange: the newest record");
    assert_eq!(groups["harbour/berth"]["name"], "berth");
    assert_eq!(groups["harbour/berth"]["entities"], 1);
    assert_eq!(groups["harbour/berth"]["active"], 1);
    assert_eq!(
        groups["harbour/office"]["quiet"], 0,
        "south-office has no record and was added 30 days ago"
    );

    for (id, kind, records) in [
        ("tank-a", "_toy/tank", 2),
        ("pump-1", "_toy/pump", 1),
        ("berth-4", "harbour/berth", 1),
    ] {
        let n = node(&map, id);
        assert_eq!(n["group"], kind);
        assert_eq!(n["state"], "active", "{n}");
        assert_eq!(n["last"], LATELY, "{n}");
        assert_eq!(n["totals"]["records"], records, "{n}");
        assert!(n["score"].as_u64().unwrap() > 0, "{n}");
        let card = w.card(id);
        assert_eq!(&card["node"], n, "the card and the map hold one answer");
        assert_eq!(card["recent"].as_array().unwrap().len(), records);
        assert_eq!(card["details"]["about"], i_about(&w, kind));
    }

    let tank = w.card("tank-a");
    let said = |name: &str| {
        let all = tank["details"]["attributes"].as_array().unwrap();
        all.iter().find(|a| a["name"] == name).unwrap().clone()
    };
    let level = said("level");
    assert_eq!(
        (&level["value"], &level["unit"], &level["known"]),
        (&json!("66"), &json!("litres"), &json!("observed"))
    );
    let capacity = said("capacity");
    assert_eq!(
        (&capacity["value"], &capacity["known"]),
        (&json!("100"), &json!("stated"))
    );
    assert_eq!(
        tank["details"]["events"][0],
        json!({"kind":"_toy/level","name":"level","about":"a reading of the water in one tank","count":2,"last":LATELY})
    );
    assert_eq!(tank["recent"][0]["title"], "Level");
    assert_eq!(tank["recent"][0]["body"], "66 litres");

    let berth = w.card("berth-4");
    assert_eq!(
        berth["details"]["attributes"],
        json!([
            {"name":"stay","about":"how long you expect a boat to stay","unit":"hours","value":"5","known":"stated"},
            {"name":"arrivals","about":"boats that tied up, counted from your records","unit":"boats","value":"1","known":"observed"},
        ])
    );

    // A kind that declares nothing but its name.
    let bare = node(&map, "south-office");
    assert_eq!(
        (&bare["name"], &bare["kind"], &bare["state"]),
        (&json!("south-office"), &json!("office"), &json!("active"))
    );
    assert_eq!(
        (&bare["score"], &bare["totals"]["records"]),
        (&json!(0), &json!(0))
    );
    let bare = w.card("south-office");
    assert_eq!(
        bare["details"],
        json!({"about":"","attributes":[],"events":[]})
    );
    w.running.stop();
}

fn i_about(w: &World, kind: &str) -> Value {
    let world = w.get("/view/world");
    let kinds = world["panels"]["kinds"]["data"]["items"]
        .as_array()
        .unwrap()
        .clone();
    kinds.iter().find(|k| k["name"] == kind).unwrap()["about"].clone()
}

/// Point 4: a pack's keys and events join a record, for any kind.
#[test]
fn a_receipt_a_balance_and_a_message_count_alike() {
    let w = World::new(
        "map-join",
        &["delivery", "money", "people"],
        &[],
        &[
            (
                "kestrel",
                "delivery/supplier",
                &[("supplier_id", "S-17"), ("name", "Kestrel Paper")],
                &[],
            ),
            (
                "everyday",
                "money/account",
                &[("account", "00004217"), ("name", "Everyday")],
                &[],
            ),
            (
                "power",
                "money/contract",
                &[("payee", "INVENTED POWER CO")],
                &[],
            ),
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid")],
                &[],
            ),
        ],
    );
    let records = |id: &str| node(&w.map(), id)["totals"]["records"].as_u64().unwrap();
    for id in ["kestrel", "everyday", "power", "maya"] {
        assert_eq!(records(id), 0, "{id}");
    }
    // Named by the entity's id, as a pack's own layouts name it.
    w.saw(
        "delivery/received",
        LATELY,
        &["kestrel"],
        &[("quantity", "40")],
    );
    // Named by the key its kind declares, where an export writes no id of the app.
    w.saw(
        "delivery/received",
        LATELY,
        &["S-17"],
        &[("quantity", "12")],
    );
    // A declared key that a record holds in a field of the same name.
    w.saw(
        "delivery/ordered",
        LATELY,
        &["po-9"],
        &[("supplier_id", "s-17")],
    );
    assert_eq!(records("kestrel"), 3);
    let kestrel = w.card("kestrel");
    let receipts = kestrel["details"]["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "receipts")
        .unwrap()
        .clone();
    assert_eq!(receipts["value"], "2", "{receipts}");

    w.saw(
        "money/balance",
        LATELY,
        &["everyday"],
        &[("amount", "6535.15"), ("currency", "USD")],
    );
    w.saw(
        "transaction",
        LATELY,
        &[],
        &[
            ("account", "00004217"),
            ("amount", "-52.85 USD"),
            ("counterparty", "Invented  Power Co"),
            ("source", "bank"),
        ],
    );
    assert_eq!(
        records("everyday"),
        2,
        "its balance, and the line its number is on"
    );
    assert_eq!(records("power"), 1, "the payee of that line");
    assert_eq!(w.card("power")["recent"][0]["direction"], "Transaction");

    w.message(
        LATELY,
        "maya@example.invalid",
        &["sam@example.invalid"],
        "Draft",
    );
    w.message(
        "2026-11-29T10:00:00Z",
        "sam@example.invalid",
        &["maya@example.invalid"],
        "Draft",
    );
    let map = w.map();
    let maya = &node(&map, "maya")["totals"];
    assert_eq!(
        (&maya["records"], &maya["sent"], &maya["received"]),
        (&json!(2), &json!(1), &json!(1))
    );
    w.saw(
        "money/balance",
        "2026-11-30T10:00:00Z",
        &["everyday"],
        &[("amount", "6000.10"), ("currency", "USD")],
    );
    let map = w.map();
    assert_eq!(node(&map, "everyday")["last"], "2026-11-30T10:00:00Z");
    assert_eq!(
        map["start"], "maya",
        "the last exchange decides where the map opens, not the bank's daily line"
    );
    w.running.stop();
}

/// #201: a screen writes a time in its reader's zone. A record that gives only its day is
/// sent as that day, which no zone moves, and every other record with its time.
#[test]
fn a_record_that_gives_only_its_day_is_sent_as_that_day() {
    let w = World::new(
        "map-days",
        &["money", "people"],
        &[],
        &[
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid")],
                &[],
            ),
            ("everyday", "money/account", &[("account", "00004217")], &[]),
        ],
    );
    let last = |id: &str| {
        let card = w.card(id);
        assert_eq!(card["recent"][0]["at"], card["node"]["last"], "{id}");
        card["node"]["last"].clone()
    };
    // Midnight in UTC is the evening before in New York: a message keeps its time.
    let midnight = "2026-11-24T00:00:00Z";
    w.message(
        midnight,
        "maya@example.invalid",
        &["sam@example.invalid"],
        "Draft",
    );
    assert_eq!(last("maya"), midnight);
    let meeting = |at: &str, all_day: &str| {
        w.saw(
            "event",
            at,
            &[],
            &[
                ("sender_id", "maya@example.invalid"),
                ("title", "Harbour day"),
                ("all_day", all_day),
            ],
        );
        last("maya")
    };
    assert_eq!(meeting("2026-11-25T00:00:00Z", "true"), "2026-11-25");
    let timed = "2026-11-26T00:00:00Z";
    assert_eq!(meeting(timed, "false"), timed);

    w.saw(
        "money/balance",
        "2026-11-24T00:00:00Z",
        &["everyday"],
        &[("amount", "6535.15"), ("currency", "USD")],
    );
    let card = w.card("everyday");
    assert_eq!(card["node"]["last"], "2026-11-24");
    let events = card["details"]["events"].as_array().unwrap();
    let balance = events.iter().find(|e| e["kind"] == "money/balance");
    assert_eq!(balance.unwrap()["last"], "2026-11-24");
    // The bank's date, read as midnight in New York.
    w.saw(
        "transaction",
        "2026-11-25T05:00:00Z",
        &[],
        &[
            ("account", "00004217"),
            ("date", "2026-11-25"),
            ("amount", "-52.85 USD"),
            ("counterparty", "Invented Power Co"),
            ("source", "bank"),
        ],
    );
    assert_eq!(last("everyday"), "2026-11-25");
    w.running.stop();
}

/// #169: the test server's clock reads 1 December, independent of the machine's date.
#[test]
fn quiet_after_sixty_days_and_the_map_opens_on_an_active_entity() {
    let w = World::new(
        "map-quiet",
        &["people", "_toy"],
        &[],
        &[
            (
                "lee",
                "people/person",
                &[("email", "lee@example.invalid")],
                &[],
            ),
            ("tank", "_toy/tank", &[("tag", "A")], &[]),
            ("empty", "_toy/tank", &[("tag", "B")], &[]),
        ],
    );
    w.message(
        "2026-10-02T09:00:00Z",
        "lee@example.invalid",
        &["sam@example.invalid"],
        "Plans",
    );
    w.saw(
        "_toy/level",
        "2026-10-03T09:00:00Z",
        &["tank"],
        &[("litres", "1")],
    );
    // A future reading is already on file. It has not happened yet.
    w.saw(
        "_toy/level",
        "2026-12-02T09:00:00Z",
        &["empty"],
        &[("litres", "2")],
    );
    let map = w.map();
    assert_eq!(node(&map, "lee")["state"], "quiet");
    assert_eq!(node(&map, "tank")["state"], "active");
    assert_eq!(
        map["start"], "tank",
        "a quiet exchange cannot take first place"
    );
    assert_eq!(
        node(&map, "empty")["state"],
        "active",
        "nothing has happened yet, and it was added 30 days ago"
    );
    assert_eq!(node(&map, "empty")["last"], "");
    assert_eq!(node(&map, "empty")["totals"]["records"], 1);
    w.message(
        LATELY,
        "lee@example.invalid",
        &["sam@example.invalid"],
        "New plans",
    );
    let map = w.map();
    assert_eq!(node(&map, "lee")["state"], "active");
    assert_eq!(map["start"], "lee");
    w.running.stop();
}

#[test]
fn open_decisions_requests_and_forecasts_keep_otherwise_quiet_entities_active() {
    let w = World::new(
        "map-open",
        &["people"],
        &[],
        &[
            (
                "kim",
                "people/person",
                &[("email", "kim@example.invalid")],
                &[],
            ),
            (
                "lee",
                "people/person",
                &[("email", "lee@example.invalid")],
                &[],
            ),
            (
                "jo",
                "people/person",
                &[("email", "jo@example.invalid")],
                &[],
            ),
            (
                "reader99999",
                "people/person",
                &[("email", "reader@example.invalid")],
                &[],
            ),
        ],
    );
    // They were added 65 days ago, with no record since.
    w.clock.set(t("2027-01-05T09:00:00Z"));
    let s = w.running.shared();
    let now = s.now();
    let world = wire::world(s.db()).unwrap();
    let advisor = advisor::situations::Advisor::new(s.db(), &world, vec![]).unwrap();
    let decision = advisor
        .describe_candidates("Who can review?", &["lee".into(), "kim".into()], now)
        .unwrap();
    history::newest(s.db(), now);
    let mut event = Event::draft(
        "message",
        now,
        vec![],
        BTreeMap::from([("sender_id".into(), Field::Text("jo@example.invalid".into()))]),
    );
    event.id = "ask".into();
    let record = commitments::records::Record::of(1, event);
    let items = commitments::Commitments::open(s.db()).unwrap();
    let ask = items
        .asked(
            &record,
            "Please reply.",
            "Reply",
            None,
            1.,
            "local",
            &commitments::NoPeople,
            now,
        )
        .unwrap();
    let map = w.map();
    for (id, signal) in [
        ("lee", "decisions"),
        ("kim", "decisions"),
        ("jo", "promises"),
        ("reader99999", "forecasts"),
    ] {
        let n = node(&map, id);
        assert_eq!(n["totals"]["records"], 0, "{id}");
        assert_eq!(n["totals"][signal], 1, "{id}");
        assert_eq!(n["state"], "active", "{id}");
    }
    advisor.dismiss(&decision.id, now).unwrap();
    drop(advisor);
    items.dismiss(&ask, &commitments::NoPeople, now).unwrap();
    let map = w.map();
    assert_eq!(node(&map, "lee")["state"], "quiet");
    assert_eq!(node(&map, "kim")["state"], "quiet");
    assert_eq!(node(&map, "jo")["state"], "quiet");
    assert_eq!(map["start"], "reader99999");
    w.running.stop();
}

/// The entities `map quiet` lists. The map hides the same ones.
fn quiet(w: &World) -> BTreeSet<String> {
    let path = "/view/map?ask=quiet";
    let (code, v) = send_json(w.running.info(), "GET", path, &Value::Null);
    assert_eq!(code, 200, "{v}");
    validate("map", &v);
    let rows = v["data"]["entities"].as_array().unwrap().iter();
    let listed: BTreeSet<String> = rows.map(|r| r["id"].as_str().unwrap().into()).collect();
    let map = w.map();
    let nodes = map["nodes"].as_array().unwrap().iter();
    let hidden = nodes.filter(|n| n["state"] == "quiet");
    let hidden: BTreeSet<String> = hidden.map(|n| n["id"].as_str().unwrap().into()).collect();
    assert_eq!(listed, hidden, "map quiet and the map disagree");
    listed
}

/// #169: something you just added is on the map. With no record, it goes quiet 60 days
/// after you added it.
#[test]
fn an_entity_with_no_record_counts_from_the_day_you_added_it() {
    let w = World::new(
        "map-quiet-added",
        &[],
        HARBOUR,
        &[
            ("berth-4", "harbour/berth", &[("berth_no", "B4")], &[]),
            ("south-office", "harbour/office", &[], &[]),
        ],
    );
    w.saw("harbour/moored", LATELY, &["berth-4"], &[]);
    assert_eq!(quiet(&w), BTreeSet::new(), "added 30 days ago");
    // It is quiet since the day it was added. With a record, since its last record.
    let map = w.map();
    let office = node(&map, "south-office");
    assert_eq!(
        (&office["last"], &office["since"]),
        (&json!(""), &json!("2026-11-01T09:00:00Z"))
    );
    let berth = node(&map, "berth-4");
    assert_eq!(
        (&berth["last"], &berth["since"]),
        (
            &json!("2026-11-28T10:00:00Z"),
            &json!("2026-11-28T10:00:00Z")
        )
    );
    w.clock.set(t("2026-12-30T23:00:00Z"));
    assert_eq!(quiet(&w), BTreeSet::new());
    w.clock.set(t("2026-12-31T00:00:00Z"));
    let only = BTreeSet::from(["south-office".to_owned()]);
    assert_eq!(quiet(&w), only, "60 days after it was added");
    w.running.stop();
}

/// Commit an open forecast about `subject`, opened by the record `opened_by`.
fn forecast(db: &Db, subject: &str, opened_by: &str, now: Time) {
    let world = wire::world(db).unwrap();
    let mut templates = world.schema.questions.values();
    let template = templates
        .find(|q| q.question.as_str() == "people/replies_within-v1")
        .unwrap();
    let declared = wire::Loop::read(db).unwrap().scoring().observer_keys;
    let setup =
        SetupKey::for_template(&world.schema, &template.question, &declared, None, None).unwrap();
    let mut question = template.fill(EntityId::new(subject), now, vec![]);
    question.stimulus = Some(EventId::new(opened_by));
    let frame = Frame {
        as_of: now,
        recorded_at: now,
        horizon: question.due,
        seed: 1,
        setup,
    };
    let said = BTreeMap::from([("yes".into(), 0.5), ("no".into(), 0.5)]);
    let f = Forecast::new(
        question,
        frame,
        Distribution::Outcomes(said),
        Origin::Shadow,
        now,
    );
    db.append(LogId::Ledger, now, &[Row::Forecast(f)], None)
        .unwrap();
}

/// #169, point 3: an entity named in an open decision or forecast is never hidden. That
/// includes the others on the record that raised it, and not as what it is about.
#[test]
fn whoever_is_on_the_record_behind_an_open_decision_or_forecast_is_not_quiet() {
    let names = ["maya", "dan", "pia", "noor", "lee"];
    let keys = names.map(|id| format!("{id}@example.invalid"));
    let keys = keys.each_ref().map(|email| [("email", email.as_str())]);
    let things: Vec<Thing> = names
        .iter()
        .zip(&keys)
        .map(|(id, key)| (*id, "people/person", key.as_slice(), &[] as &[(&str, f64)]))
        .collect();
    let w = World::new("map-quiet-named", &["people"], &[], &things);
    let both = |from: &str, to: &str, subject: &str| {
        let to = format!("{to}@example.invalid");
        let to = ["sam@example.invalid", to.as_str()];
        let from = format!("{from}@example.invalid");
        w.message("2026-09-01T10:00:00Z", &from, &to, subject)
    };
    let plan = both("maya", "dan", "Plan");
    let keys = both("pia", "noor", "Keys");
    let now = t("2027-01-15T09:00:00Z");
    w.clock.set(now);
    let all: BTreeSet<String> = names.iter().map(|id| (*id).to_owned()).collect();
    assert_eq!(quiet(&w), all);

    let db = w.running.shared().db();
    forecast(db, "pia", &keys, now);
    let world = wire::world(db).unwrap();
    let s = advisor::situations::Advisor::new(db, &world, vec![])
        .unwrap()
        .describe("Should I ask for the plan?", Some(&"maya".into()), now)
        .unwrap();
    // As a trigger raises it: by a record, which names Dan too.
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE advisor_situations SET raised_by=?1, body=json_set(body,'$.raised_by',?1) WHERE id=?2",
            [&plan, &s.id],
        )
    })
    .unwrap();
    let only = BTreeSet::from(["lee".to_owned()]);
    assert_eq!(
        quiet(&w),
        only,
        "Dan and Noor are on the records behind them"
    );
    let map = w.map();
    for (id, kind) in [("dan", "decisions"), ("noor", "forecasts")] {
        assert_eq!(
            node(&map, id)["totals"][kind],
            0,
            "{id} is named in it, and it is not about {id}"
        );
    }

    // Once the decision's time has passed, it keeps nobody on the map.
    w.clock.set(s.deadline.plus(kernel::nouns::Span(86_400)));
    let left = quiet(&w);
    assert!(left.contains("maya") && left.contains("dan"), "{left:?}");
    w.running.stop();
}

/// The records listed for an entity are the ones its node counts, and the places they
/// name are read from any type of record (#166).
#[test]
fn the_records_and_places_of_an_entity_of_any_kind_are_listed() {
    let w = World::new(
        "map-records",
        &["delivery", "money", "people"],
        HARBOUR,
        &[
            (
                "kestrel",
                "delivery/supplier",
                &[("supplier_id", "S-17")],
                &[],
            ),
            ("everyday", "money/account", &[("account", "00004217")], &[]),
            ("berth-4", "harbour/berth", &[("berth_no", "B4")], &[]),
            ("office", "harbour/office", &[], &[]),
        ],
    );
    for n in 1..=21 {
        let at = format!("2026-11-{n:02}T10:00:00Z");
        w.saw("delivery/received", &at, &["S-17"], &[("quantity", "40")]);
    }
    w.saw("harbour/moored", LATELY, &["berth-4"], &[("length", "11")]);
    w.saw(
        "transaction",
        LATELY,
        &[],
        &[
            ("account", "00004217"),
            ("counterparty", "Invented Press"),
            ("memo", "Invoice at https://press.example.org/17."),
            ("raw_ref", "https://bank.example.org/raw/1"),
            ("source", "bank"),
        ],
    );
    let map = w.map();
    for (id, records) in [
        ("kestrel", 21),
        ("everyday", 1),
        ("berth-4", 1),
        ("office", 0),
    ] {
        let first = w.page(id, 1);
        assert_eq!(node(&map, id)["totals"]["records"], records, "{id}");
        assert_eq!(first["total"], records, "{id}");
        let pages = first["pages"].as_u64().unwrap() as usize;
        let days: Vec<String> = (1..=pages)
            .flat_map(|n| w.page(id, n)["items"].as_array().unwrap().clone())
            .map(|r| r["at"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(days.len(), records, "{id}");
        assert!(days.windows(2).all(|d| d[0] > d[1]), "{id}: {days:?}");
    }
    let moored = &w.page("berth-4", 1)["items"][0];
    assert_eq!(
        (&moored["title"], &moored["body"], &moored["direction"]),
        (
            &json!("Moored"),
            &json!("length 11 metres"),
            &json!("Event")
        )
    );
    let places = &w.card("everyday")["places"];
    assert_eq!(
        places["links"]["items"],
        json!([{"name": "https://press.example.org/17", "at": "2026-11-28", "source": "bank", "records": 1}])
    );
    assert_eq!(places["files"]["total"], 0);
    assert_eq!(
        w.card("office")["statements"],
        json!([]),
        "nothing is known of it, and nothing is modelled"
    );
    let why = ["kestrel", "berth-4", "everyday", "office"].map(|id| w.card(id)["why"].clone());
    assert_eq!(
        why,
        [
            "1 of 4. 21 records in 30 days.",
            "2 of 4. 1 record in 30 days.",
            "3 of 4. 1 record in 30 days.",
            "4 of 4. No open items, counted links or recent records.",
        ]
    );
    w.running.stop();
}

/// The rule the map had for people holds for every kind: an identifier two entities
/// claim joins neither.
#[test]
fn an_identifier_two_entities_share_joins_neither() {
    let w = World::new(
        "map-shared-key",
        &["delivery"],
        &[],
        &[
            (
                "kestrel",
                "delivery/supplier",
                &[("supplier_id", "S-17")],
                &[],
            ),
            (
                "heron",
                "delivery/supplier",
                &[("supplier_id", "s-17")],
                &[],
            ),
        ],
    );
    w.saw(
        "delivery/received",
        LATELY,
        &["S-17"],
        &[("supplier_id", "S-17")],
    );
    let map = w.map();
    for id in ["kestrel", "heron"] {
        assert_eq!(node(&map, id)["totals"]["records"], 0, "{id}");
    }
    w.running.stop();
}

/// Two people can be shown as Maya. A name is for reading, also where a kind lists it
/// among its keys, so it joins nothing. The pack's other keys still do.
#[test]
fn a_display_name_joins_nothing() {
    let w = World::new(
        "map-names",
        &["delivery", "people"],
        &[],
        &[
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid"), ("name", "Maya")],
                &[],
            ),
            (
                "kestrel",
                "delivery/supplier",
                &[("supplier_id", "S-17"), ("name", "Kestrel Paper")],
                &[],
            ),
        ],
    );
    w.message(LATELY, "Maya", &["sam@example.invalid"], "Hello");
    w.message(LATELY, "sam@example.invalid", &["kestrel paper"], "Hello");
    w.saw("delivery/ordered", LATELY, &["po-9"], &[("name", "Maya")]);
    let map = w.map();
    for id in ["maya", "kestrel"] {
        assert_eq!(node(&map, id)["totals"]["records"], 0, "{id}");
    }
    w.saw("delivery/received", LATELY, &["S-17"], &[]);
    assert_eq!(node(&w.map(), "kestrel")["totals"]["records"], 1);
    w.running.stop();
}

/// What the app reads off a message is about that message, not a second record.
#[test]
fn a_reading_of_a_record_is_not_counted_as_another_record() {
    let w = World::new(
        "map-readings",
        &["people"],
        &[],
        &[(
            "maya",
            "people/person",
            &[("email", "maya@example.invalid")],
            &[],
        )],
    );
    let id = w.message(
        LATELY,
        "sam@example.invalid",
        &["maya@example.invalid"],
        "Draft",
    );
    w.saw("people/message", LATELY, &["maya"], &[("record", &id)]);
    let maya = w.card("maya");
    assert_eq!(maya["node"]["totals"]["records"], 1, "{maya}");
    assert_eq!(maya["recent"].as_array().unwrap().len(), 1);
    let events = maya["details"]["events"].as_array().unwrap();
    let sent = events
        .iter()
        .find(|e| e["kind"] == "people/message")
        .unwrap();
    assert_eq!(
        (&sent["count"], &sent["read"]),
        (&json!(1), &json!(true)),
        "the event its kind declares is still counted, as one read off the mail"
    );

    // An entry the app makes off the clock names Maya too. It is no record of hers.
    let clock = [("source", advisor::situations::APP_READING)];
    let due = advisor::delivery::links::ITEM_DUE;
    w.saw(due, "2026-11-30T09:00:00Z", &["maya"], &clock);
    let later = w.card("maya");
    for part in ["records", "sent"] {
        assert_eq!(later["node"]["totals"][part], 1, "{part}");
    }
    assert_eq!(later["node"]["last"], maya["node"]["last"]);
    assert_eq!(later["node"]["sources"], maya["node"]["sources"]);
    assert_eq!(later["recent"], maya["recent"]);

    // Her replies are counted from such events too. The second one is read off no record.
    let replies = || {
        let card = w.card("maya");
        let all = card["details"]["attributes"].as_array().unwrap();
        let of = all.iter().find(|a| a["name"] == "replies").unwrap();
        (of["value"].clone(), of["read"].clone())
    };
    assert_eq!(replies(), (json!("0"), Value::Null));
    w.saw("people/replied", LATELY, &["maya"], &[("record", &id)]);
    assert_eq!(replies(), (json!("1"), json!(true)));
    w.saw("people/replied", LATELY, &["maya"], &[]);
    assert_eq!(replies(), (json!("2"), Value::Null));
    w.running.stop();
}

fn hypothesis_case() -> Value {
    serde_json::from_str(include_str!(
        "../../../integrations/examples/hypothesis-world.json"
    ))
    .unwrap()
}

/// Issue 199: both sides of the case bear on the hypothesis, even though its
/// arrows point out to the sources.
#[test]
fn a_hypothesis_ranks_above_its_supporting_and_challenging_sources() {
    let w = World::new("map-evidence", &[], &[], &[]);
    w.post(json!({"action":"import", "world":hypothesis_case(), "apply":true}));

    let hypothesis = w.card("one-device");
    assert_eq!(hypothesis["why"], "1 of 3. 2 links to evidence.");
    // Medium support and strong challenge both add weight.
    assert_eq!(hypothesis["node"]["score"], 5);
    for id in ["design-talk", "pilot-report"] {
        let source = w.card(id);
        assert_eq!(source["node"]["totals"]["links"], 1);
        assert_eq!(source["node"]["score"], 0);
        assert!(!source["why"].as_str().unwrap().contains("points here"));
    }
    w.running.stop();
}

#[test]
fn a_dependency_and_a_link_to_evidence_count_at_opposite_ends() {
    let w = World::new("map-mixed-links", &[], &[], &[]);
    let mut case = hypothesis_case();
    case["links"] = json!([
        {"from":"one-device","to":"pilot-report","label":"Depends on",
         "sentence":"The pilot tested the battery.","direction":"down","strength":"weak"},
        {"from":"pilot-report","to":"design-talk","label":" supported by ",
         "sentence":"The talk described the same design.","direction":"up","strength":"weak"}
    ]);
    w.post(json!({"action":"import", "world":case, "apply":true}));
    let report = w.card("pilot-report");
    assert_eq!(report["node"]["score"], 2);
    assert_eq!(
        report["why"],
        "1 of 3. 1 link points here. 1 link to evidence."
    );
    w.running.stop();
}

/// Point 1: a link carries fields, and says how it is known.
#[test]
fn a_link_says_how_it_is_known_and_what_is_behind_it() {
    let w = World::new(
        "map-links",
        &["_toy", "people"],
        &[],
        &[
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid")],
                &[],
            ),
            (
                "dan",
                "people/person",
                &[("email", "dan@example.invalid")],
                &[],
            ),
            (
                "eli",
                "people/person",
                &[("email", "eli@example.invalid")],
                &[],
            ),
            ("tank-a", "_toy/tank", &[], &[]),
            ("pump-1", "_toy/pump", &[], &[]),
        ],
    );
    let db = w.running.shared().db();
    let fed = |from: &str, to: &str, until: Option<&str>| {
        let r = Relation {
            kind: "_toy/fed_by".into(),
            from: from.into(),
            to: to.into(),
            since: t("2026-10-01T00:00:00Z"),
            until: until.map(t),
        };
        db.put_relation(&r, t(ADDED)).unwrap();
    };
    fed("tank-a", "pump-1", None);
    let me = "sam@example.invalid";
    w.message(
        "2026-11-10T10:00:00Z",
        me,
        &["maya@example.invalid", "dan@example.invalid"],
        "Plan",
    );
    w.message(
        LATELY,
        me,
        &[
            "maya@example.invalid",
            "dan@example.invalid",
            "eli@example.invalid",
        ],
        "Plan",
    );
    let draft = w.post(
        json!({"action":"draft","input":{"mode":"link","name":"Supports","from":"maya","to":"dan",
        "sentence":"Helps out.","answers":["up","strong"]}}),
    );
    w.post(json!({"action":"confirm","id":draft["id"]}));

    let map = w.map();
    let confirmed = links(&map, "maya", "dan");
    assert_eq!(confirmed.len(), 1, "one link for the pair: {confirmed:?}");
    let l = confirmed[0];
    assert_eq!(
        (&l["kind"], &l["known"], &l["strength"], &l["direction"]),
        (
            &json!("Supports"),
            &json!("confirmed"),
            &json!("strong"),
            &json!("up")
        )
    );
    assert_eq!(
        (&l["records"], &l["since"]),
        (&json!(2), &json!("2026-12-01T09:00:00Z"))
    );
    let seen = links(&map, "maya", "eli");
    assert_eq!(seen.len(), 1);
    assert_eq!(
        (&seen[0]["known"], &seen[0]["records"], &seen[0]["strength"]),
        (&json!("observed"), &json!(1), &Value::Null)
    );
    assert_eq!(seen[0]["since"], "2026-11-28T10:00:00Z");
    // A typed relation the store holds is the one the simulator plays.
    let typed = links(&map, "tank-a", "pump-1");
    assert_eq!(
        (&typed[0]["kind"], &typed[0]["known"]),
        (&json!("fed by"), &json!("confirmed"))
    );
    assert_eq!(node(&map, "maya")["totals"]["links"], 2);
    assert_eq!(w.card("maya")["links"].as_array().unwrap().len(), 2);
    assert_eq!(map["unlisted"], 0);

    // A relation that has ended is not on the map.
    fed("tank-a", "pump-1", Some("2026-11-02T00:00:00Z"));
    assert!(links(&w.map(), "tank-a", "pump-1").is_empty());
    w.running.stop();
}

// ---------------------------------------------------------------------------
// Issue 168: how a link is known, what is behind it, and which ones are drawn

/// Maya and Dan on two records, one of them with Eli, and Pat on none.
fn linked(name: &str) -> World {
    let mut ids = people(0);
    for who in ["maya", "dan", "eli", "pat"] {
        ids.push((who.to_owned(), format!("{who}@example.invalid")));
    }
    let w = world_of(name, &ids);
    let me = "sam@example.invalid";
    let (maya, dan, eli) = (&*ids[0].1, &*ids[1].1, &*ids[2].1);
    w.message("2026-11-10T10:00:00Z", me, &[maya, dan], "First plan");
    w.message(LATELY, me, &[maya, dan, eli], "Second plan");
    w
}

/// Points 1 and 6: a draft is an assumed link. It is told apart from what the records
/// show and from what you confirmed, and counts for nothing until you confirm it.
#[test]
fn a_drafted_link_is_assumed_until_you_confirm_or_ignore_it() {
    let w = linked("links-assumed");
    let before = w.map();
    let id = w.draft("maya", "dan", "Supports", "strong");
    let map = w.map();
    let both = links(&map, "maya", "dan");
    assert_eq!(
        both.len(),
        2,
        "the draft, and what the records show: {both:?}"
    );
    let draft = both.iter().find(|l| l["known"] == "assumed").unwrap();
    assert_eq!(
        **draft,
        json!({"from":"maya","to":"dan","kind":"Supports","label":"Supports · up strong",
            "about":"Pushes dan up. Strength: strong.","known":"assumed","direction":"up",
            "strength":"strong","since":"2026-12-01T09:00:00Z","records":2,"topics":2,
            "together":"2 shared topics","crowd":false,"common":null,"on":"First plan","drawn":true}),
        "the first plan is between these two, and Eli is on the second"
    );
    let seen = both.iter().find(|l| l["known"] == "observed").unwrap();
    assert_eq!(seen["kind"], "Seen together");
    assert_eq!(
        seen["about"],
        "Both are named on the same records. Nothing more is claimed."
    );
    // No score, place, reason or word of the map rests on a draft.
    for id in ["maya", "dan", "eli", "pat"] {
        let (a, b) = (node(&before, id), node(&map, id));
        assert_eq!(
            (&a["score"], &a["state"]),
            (&b["score"], &b["state"]),
            "{id}"
        );
    }
    assert_eq!(before["description"], map["description"]);
    assert_eq!(node(&map, "dan")["totals"]["links"], 3);
    let card = w.card("dan");
    let rows = card["links"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "the total is the length of the list");
    assert_eq!(
        (&rows[0]["known"], &rows[0]["incoming"], &rows[0]["id"]),
        (&json!("assumed"), &json!(true), &json!("maya")),
        "what waits for you comes first"
    );

    w.post(json!({"action":"confirm","id":id}));
    let map = w.map();
    let one = links(&map, "maya", "dan");
    assert_eq!(one.len(), 1, "{one:?}");
    assert_eq!(one[0]["known"], "confirmed");

    let id = w.draft("pat", "eli", "Trusts", "weak");
    assert_eq!(links(&w.map(), "pat", "eli")[0]["known"], "assumed");
    w.post(json!({"action":"ignore","id":id}));
    assert!(links(&w.map(), "pat", "eli").is_empty());
    w.running.stop();
}

/// Points 4 and 5: a filter marks what is drawn. Nothing else of the map or of a card
/// changes with it, and what it hides is counted.
#[test]
fn a_filter_marks_what_is_drawn_and_changes_nothing_else() {
    let w = linked("links-filter");
    let id = w.draft("maya", "dan", "Supports", "strong");
    w.post(json!({"action":"confirm","id":id}));
    let id = w.draft("pat", "maya", "Reviews", "weak");
    w.post(json!({"action":"confirm","id":id}));
    w.draft("dan", "pat", "Trusts", "medium");
    // Confirmed: maya>dan strong and pat>maya weak. Assumed: dan>pat medium. Observed:
    // dan-eli and eli-maya.
    let drawn = |query: &str| {
        let map = w.get(&format!("/view/world?{query}"))["panels"]["graph"]["data"].clone();
        let name = |l: &Value| {
            let end = |k: &str| l[k].as_str().unwrap().to_owned();
            format!("{}>{}", end("from"), end("to"))
        };
        let links = map["links"].as_array().unwrap();
        let kept = links.iter().filter(|l| l["drawn"] == true).map(name);
        let kept: Vec<String> = kept.collect();
        assert_eq!(map["hidden"], links.len() - kept.len(), "{query}");
        kept
    };
    for (query, expected) in [
        (
            "",
            vec!["maya>dan", "pat>maya", "dan>pat", "dan>eli", "eli>maya"],
        ),
        ("known=confirmed", vec!["maya>dan", "pat>maya"]),
        (
            "known=confirmed,assumed",
            vec!["maya>dan", "pat>maya", "dan>pat"],
        ),
        ("known=observed", vec!["dan>eli", "eli>maya"]),
        ("strength=medium", vec!["maya>dan", "dan>pat"]),
        ("strength=weak", vec!["maya>dan", "pat>maya", "dan>pat"]),
        ("relation=reviews", vec!["pat>maya"]),
        ("relation=Seen%20together", vec!["dan>eli", "eli>maya"]),
        ("touches=maya", vec!["maya>dan", "pat>maya", "eli>maya"]),
        (
            "touches=maya&known=confirmed&strength=strong",
            vec!["maya>dan"],
        ),
        ("touches=nobody", vec![]),
    ] {
        assert_eq!(drawn(query), expected, "{query}");
    }
    let map = w.map();
    assert_eq!(
        map["relations"],
        json!(["Reviews", "Seen together", "Supports", "Trusts"])
    );

    // Every list of links carries the flag: the map's, an entity's and what is attached to it.
    fn undrawn(v: &mut Value) {
        match v {
            Value::Object(o) => {
                if let Some(drawn) = o.get_mut("drawn") {
                    *drawn = Value::Null;
                }
                o.values_mut().for_each(undrawn);
            }
            Value::Array(a) => a.iter_mut().for_each(undrawn),
            _ => {}
        }
    }
    let plain = |mut v: Value| {
        let graph = &mut v["panels"]["graph"]["data"];
        if graph.is_object() {
            graph["hidden"] = Value::Null;
        }
        assert!(
            v.pointer("/panels/graph/data/links").is_some()
                || v.pointer("/overview/links").is_some()
        );
        undrawn(&mut v);
        // What is attached is read in pages, so it lists only the links drawn. The next test
        // holds that.
        if let Some(groups) = v.pointer_mut("/overview/attached") {
            for g in groups.as_array_mut().unwrap() {
                if g["type"] == "links" {
                    *g = Value::Null;
                }
            }
        }
        v
    };
    for path in ["/view/world", "/view/entity/maya"] {
        let all = plain(w.get(path));
        for query in [
            "known=confirmed",
            "strength=strong",
            "relation=Trusts",
            "touches=pat",
        ] {
            assert_eq!(
                plain(w.get(&format!("{path}?{query}"))),
                all,
                "{path} {query}"
            );
        }
    }
    let of_maya = w.get("/view/entity/maya?known=observed")["overview"]["links"].clone();
    for l in of_maya.as_array().unwrap() {
        assert_eq!(l["drawn"] == true, l["known"] == "observed", "{l}");
    }
    for (query, says) in [
        ("known=sure", "confirmed, observed or assumed"),
        ("strength=huge", "weak"),
        ("strong=weak", "strength"),
        ("known=", "Give `known` a value"),
        ("known=observed&known=confirmed", "Give `known` once"),
    ] {
        let path = format!("/view/world?{query}");
        let (code, v) = send_json(w.running.info(), "GET", &path, &Value::Null);
        assert_eq!(code, 400, "{query}");
        assert!(v["error"].as_str().unwrap().contains(says), "{query}: {v}");
    }
    w.running.stop();
}

/// A pair the map only counts is hidden by a filter too, and the count says so.
#[test]
fn the_hidden_count_includes_the_pairs_the_map_does_not_list() {
    let ids = people(13);
    let w = world_of("links-hidden", &ids);
    let all: Vec<&str> = ids.iter().map(|(_, a)| a.as_str()).collect();
    w.message(LATELY, "sam@example.invalid", &all, "All hands");
    for (query, hidden) in [
        ("", 0),
        ("known=observed", 0),
        ("known=confirmed,assumed", 78),
        ("strength=weak", 78),
        ("touches=p000", 78 - 12),
    ] {
        let v = w.get(&format!("/view/world?{query}"));
        let map = &v["panels"]["graph"]["data"];
        assert_eq!(
            (&map["hidden"], &map["unlisted"]),
            (&json!(hidden), &json!(78)),
            "{query}"
        );
        assert_eq!(map["relations"], json!(["Seen together"]));
    }
    let card = w.get("/view/entity/p001?touches=p000")["overview"].clone();
    let drawn = card["links"].as_array().unwrap().iter();
    let drawn: Vec<&Value> = drawn
        .filter(|l| l["drawn"] == true)
        .map(|l| &l["id"])
        .collect();
    assert_eq!(drawn, ["p000"]);
    w.running.stop();
}

/// Point 3: the records behind a link are those that name both ends, newest first, with
/// their dates and sources. Their number is the one on the link.
#[test]
fn the_records_behind_a_link_name_both_its_ends() {
    let w = linked("links-records");
    let behind = w.records("maya", "with=dan");
    assert_eq!(
        behind["total"],
        links(&w.map(), "maya", "dan")[0]["records"]
    );
    let rows = behind["items"].as_array().unwrap().iter();
    let rows: Vec<[&Value; 3]> = rows
        .map(|r| [&r["title"], &r["at"], &r["source"]])
        .collect();
    assert_eq!(
        rows,
        [
            [&json!("Second plan"), &json!(LATELY), &json!("mail")],
            [
                &json!("First plan"),
                &json!("2026-11-10T10:00:00Z"),
                &json!("mail")
            ],
        ]
    );
    assert_eq!(w.records("dan", "with=maya&page=1")["total"], 2);
    assert_eq!(w.records("eli", "with=maya")["total"], 1);
    assert_eq!(w.records("eli", "with=pat")["total"], 0);
    assert_eq!(w.records("maya", "page=1")["total"], 2);
    let path = "/view/entity/maya/records?with=nobody";
    assert_eq!(
        send_json(w.running.info(), "GET", path, &Value::Null).0,
        400
    );
    w.running.stop();
}

/// `n` invented people: each one's id and address.
fn people(n: usize) -> Vec<(String, String)> {
    (0..n)
        .map(|n| (format!("p{n:03}"), format!("p{n:03}@example.invalid")))
        .collect()
}

fn world_of(name: &str, ids: &[(String, String)]) -> World {
    let keys: Vec<[(&str, &str); 1]> = ids.iter().map(|(_, a)| [("email", a.as_str())]).collect();
    let things: Vec<Thing> = ids
        .iter()
        .zip(&keys)
        .map(|((id, _), k)| (id.as_str(), "people/person", &k[..], &[][..]))
        .collect();
    World::new(name, &["people"], &[], &things)
}

/// The total of statements is the length of the list on the card: what stands in memory,
/// what you stated, and what the packs model for its kind. A kind with no model has none.
#[test]
fn the_statements_counted_are_the_ones_on_the_card() {
    let supplier = |id: &'static str, stated: &'static [(&'static str, f64)]| -> Thing<'static> {
        (
            id,
            "delivery/supplier",
            &[("supplier_id", "S-17"), ("phone", "invented")],
            stated,
        )
    };
    let w = World::new(
        "map-statements",
        &["delivery", "people"],
        HARBOUR,
        &[
            supplier("kestrel", &[("lead_days", 4.)]),
            supplier("kestrel-ltd", &[]),
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid")],
                &[],
            ),
            (
                "dan",
                "people/person",
                &[("email", "dan@example.invalid")],
                &[],
            ),
            ("office", "harbour/office", &[], &[]),
            ("berth-4", "harbour/berth", &[], &[]),
        ],
    );
    let state = |about: &str, behaviour: &str| {
        let claim = memory::Claim {
            about: about.into(),
            situation: "the draft is late".into(),
            behaviour: behaviour.into(),
        };
        let s = w.running.shared();
        memory::Memory::open(s.db())
            .unwrap()
            .state(&claim, s.now())
            .unwrap();
    };
    state("maya", "asks for the date in writing");
    state("maya", "replies within one day");
    for id in ["kestrel", "kestrel-ltd"] {
        state(id, "replies within one day");
    }
    let listed = |id: &str| w.card(id)["statements"].as_array().unwrap().len() as u64;
    let counted = |map: &Value, id: &str| node(map, id)["totals"]["statements"].as_u64().unwrap();
    let map = w.map();
    for n in map["nodes"].as_array().unwrap() {
        let id = n["id"].as_str().unwrap();
        assert_eq!(counted(&map, id), listed(id), "{id}");
    }
    // Kestrel also has the lead time you stated. The packs model a person and a berth, and
    // nobody has said anything of Dan or of this berth.
    let said = [
        ("maya", 2),
        ("kestrel", 2),
        ("kestrel-ltd", 1),
        ("dan", 0),
        ("berth-4", 0),
        ("office", 0),
    ];
    for (id, n) in said {
        assert_eq!(counted(&map, id), n, "{id}");
    }
    let merges = w.get("/view/world")["panels"]["found"]["data"]["merges"].clone();
    w.post(json!({"action":"merge","id":merges[0]["id"]}));
    let map = w.map();
    let root = ["kestrel", "kestrel-ltd"]
        .into_iter()
        .find(|id| {
            map["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["id"] == *id)
        })
        .unwrap();
    // What was said of it, the lead time, and the name the other one had (#186). What was
    // said of the other one stays with that one.
    assert_eq!((counted(&map, root), listed(root)), (3, 3), "merged");
    w.running.stop();
}

/// A record with everyone on it counts for each of them. It does not draw a line between
/// every two.
#[test]
fn a_record_naming_a_crowd_is_counted_but_not_drawn() {
    let ids = people(13);
    let w = world_of("map-crowd", &ids);
    let all: Vec<&str> = ids.iter().map(|(_, a)| a.as_str()).collect();
    w.message(LATELY, "sam@example.invalid", &all, "All hands");
    let map = w.map();
    assert_eq!(map["links"], json!([]));
    assert_eq!(
        map["unlisted"],
        13 * 12 / 2,
        "nothing is left out without a count"
    );
    assert_eq!(node(&map, "p000")["totals"]["links"], 12);
    assert_eq!(w.card("p000")["links"].as_array().unwrap().len(), 12);
    w.running.stop();
}

/// A busy world has tens of thousands of pairs. The map lists the strongest, says how many
/// more there are, and leaves none out of the cards.
#[test]
fn the_map_lists_the_pairs_with_the_most_records_and_counts_the_rest() {
    let ids = people(120);
    let w = world_of("map-pairs", &ids);
    let me = "sam@example.invalid";
    // Ten threads of twelve people, with 66 pairs in each.
    let threads: Vec<Vec<&str>> = ids
        .chunks(12)
        .map(|c| c.iter().map(|(_, a)| a.as_str()).collect())
        .collect();
    for thread in &threads {
        w.message(LATELY, me, thread, "Plan");
    }
    // The last thread has a second record, so its pairs come first.
    w.message(LATELY, me, &threads[9], "Plan");
    let map = w.map();
    let links = map["links"].as_array().unwrap();
    assert_eq!(links.len(), 500);
    assert_eq!(map["caps"]["pairs"], 500);
    assert_eq!(map["unlisted"], 10 * 66 - 500);
    let records: Vec<u64> = links
        .iter()
        .map(|l| l["records"].as_u64().unwrap())
        .collect();
    assert_eq!(records[..66], [2; 66]);
    assert!(records[66..].iter().all(|n| *n == 1));
    for id in ["p000", "p107", "p119"] {
        assert_eq!(node(&map, id)["totals"]["links"], 11, "{id}");
        assert_eq!(w.card(id)["links"].as_array().unwrap().len(), 11, "{id}");
    }
    w.running.stop();
}

/// Point 10: whoever you exchange messages with, most first, whatever their kind.
#[test]
fn the_contacts_are_the_entities_with_messages_of_any_kind() {
    let w = World::new(
        "map-contacts",
        &["delivery", "people"],
        &[],
        &[
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid")],
                &[],
            ),
            (
                "kestrel",
                "delivery/supplier",
                &[("supplier_id", "orders@kestrel.invalid")],
                &[],
            ),
            ("storage", "people/team", &[("name", "Storage")], &[]),
        ],
    );
    let me = "sam@example.invalid";
    w.message(
        "2026-11-10T10:00:00Z",
        me,
        &["orders@kestrel.invalid"],
        "Order",
    );
    w.message(LATELY, "orders@kestrel.invalid", &[me], "Order");
    w.message(LATELY, me, &["maya@example.invalid"], "Draft");
    assert_eq!(w.map()["contacts"], json!(["kestrel", "maya"]));
    w.running.stop();
}

/// A calendar writes to people in your name and in theirs, and so does a mail program while
/// someone is away. That is a record of what it is about, and no message between you.
#[test]
fn what_a_program_sends_for_someone_is_a_record_and_no_message_between_you() {
    let w = world_of("map-programs", &people(2));
    let (me, ann, bo) = (
        "sam@example.invalid",
        "p000@example.invalid",
        "p001@example.invalid",
    );
    let mail = |day: usize, from: &str, to: &[&str], subject: &str, body: &str| {
        w.saw(
            "message",
            &format!("2026-11-{day}T10:00:00Z"),
            &[],
            &[
                ("sender_id", from),
                ("recipients", &serde_json::to_string(to).unwrap()),
                ("is_from_self", &(from == me).to_string()),
                ("subject", subject),
                ("body_text", body),
                ("source", "mail"),
            ],
        );
    };
    let joining = "Microsoft Teams meeting\nJoin: https://meet.example.invalid/1";
    mail(10, ann, &[me, bo], "Tide survey", "Here is the plan.");
    mail(11, ann, &[me, bo], "Tide survey", joining);
    for day in 12..17 {
        mail(day, ann, &[me, bo], "Canceled: Tide survey", "");
    }
    mail(17, me, &[ann], "Accepted: Tide survey", "");
    mail(18, ann, &[me], "Automatic reply: Tide survey", "I am away.");
    let map = w.map();
    let ann = node(&map, "p000");
    let totals = &ann["totals"];
    assert_eq!(
        (&totals["received"], &totals["sent"], &totals["records"]),
        (&json!(1), &json!(0), &json!(9)),
        "one of the nine is a message somebody wrote"
    );
    assert_eq!(ann["exchanged"], "2026-11-10T10:00:00Z");
    assert_eq!(ann["last"], "2026-11-18T10:00:00Z");
    assert!(node(&map, "p001").get("exchanged").is_none());
    // The event keeps one name: on the link between them, among topics and as a thread.
    assert_eq!(links(&map, "p000", "p001")[0]["on"], "Tide survey");
    let card = w.card("p000");
    assert_eq!(card["topics"], json!([{"name": "Tide survey", "count": 9}]));
    // Programs wrote the four newest records. What Ann wrote last is still there.
    assert_eq!(card["recent"][2]["title"], "Canceled: Tide survey");
    assert_eq!(card["last_message"]["body"], "Here is the plan.");
    assert!(w.card("p001").get("last_message").is_none());
    w.running.stop();
}

/// Slack writes the "&" of an address as "&amp;". What the map lists is the address itself.
#[test]
fn an_address_in_a_chat_is_listed_as_it_opens() {
    let w = world_of("map-chat-address", &people(1));
    w.saw(
        "message",
        LATELY,
        &[],
        &[
            ("sender_id", "p000@example.invalid"),
            ("recipients", r#"["sam@example.invalid"]"#),
            ("channel_id", "D0TIDE"),
            (
                "body_text",
                "See <https://example.invalid/map?x=1&amp;y=2|the map>",
            ),
            ("source", "chat"),
        ],
    );
    let links = w.card("p000")["places"]["links"].clone();
    assert_eq!(
        column(&links, "name"),
        ["https://example.invalid/map?x=1&y=2"]
    );
    w.running.stop();
}

/// Point 7, with what a pack declares today: the attributes its behaviours read lead.
#[test]
fn the_attributes_a_packs_behaviours_read_lead_the_details() {
    let order = |own: &[(&str, &str)]| {
        let w = World::new(
            "map-lead",
            &[],
            own,
            &[("berth-4", "harbour/berth", &[], &[])],
        );
        let names: Vec<String> = w.card("berth-4")["details"]["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap().to_owned())
            .collect();
        w.running.stop();
        names
    };
    assert_eq!(order(HARBOUR), ["stay", "arrivals"]);
    let reads = HARBOUR[3].1.replace("[stay]", "[stay, arrivals]");
    let tuned = [HARBOUR[0], HARBOUR[1], HARBOUR[2], (HARBOUR[3].0, &reads)];
    assert_eq!(order(&tuned), ["arrivals", "stay"]);
}

/// Point 9: an entity the card keeps on this machine is marked so on the map, by the
/// same rule, and so is one whose only tie to a restricted source is a pack's record.
#[test]
fn the_map_marks_what_the_card_keeps_on_this_machine() {
    let w = World::new(
        "map-access",
        &["delivery", "people"],
        &[],
        &[
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid")],
                &[],
            ),
            (
                "dan",
                "people/person",
                &[("email", "dan@example.invalid")],
                &[],
            ),
            (
                "kestrel",
                "delivery/supplier",
                &[("supplier_id", "S-17")],
                &[],
            ),
        ],
    );
    let root = w.running.shared().root().to_owned();
    for source in ["default", "mail"] {
        server::settings::set(&root, &format!("endpoints.{source}"), "hosted").unwrap();
    }
    server::settings::set(&root, "endpoints.private", "local").unwrap();
    w.message(
        LATELY,
        "maya@example.invalid",
        &["sam@example.invalid"],
        "Draft",
    );
    w.saw(
        "message",
        LATELY,
        &[],
        &[
            ("sender_id", "dan@example.invalid"),
            ("recipients", "[\"sam@example.invalid\"]"),
            ("is_from_self", "false"),
            ("source", "private"),
        ],
    );
    w.saw(
        "delivery/received",
        LATELY,
        &["kestrel"],
        &[("source", "private")],
    );
    let sent_out = |id: &str| {
        let (code, v) = send_json(w.running.info(), "POST", "/context", &json!({"entity":id}));
        assert_eq!(code, 200, "{v}");
        !v.as_str().unwrap().starts_with("http://127.0.0.1")
    };
    let marks = |map: &Value| {
        ["maya", "dan", "kestrel"].map(|id| node(map, id)["local"].as_bool().unwrap())
    };
    assert_eq!(marks(&w.map()), [false, true, true]);
    assert_eq!(
        ["maya", "dan", "kestrel"].map(sent_out),
        [true, false, false]
    );
    server::settings::set(&root, "endpoints.private", "hosted").unwrap();
    assert_eq!(marks(&w.map()), [false; 3]);
    assert!(["maya", "dan", "kestrel"].map(sent_out).iter().all(|x| *x));
    w.running.stop();
}

/// Points 1 and 9: merged entities are one, and the model is worked out again each time.
#[test]
fn a_merged_entity_takes_both_halves_records_until_it_is_undone() {
    let w = World::new(
        "map-merge",
        &["delivery"],
        &[],
        &[
            (
                "kestrel",
                "delivery/supplier",
                &[("supplier_id", "S-17"), ("phone", "invented")],
                &[],
            ),
            (
                "kestrel-ltd",
                "delivery/supplier",
                &[("supplier_id", "S-17"), ("phone", "invented")],
                &[],
            ),
        ],
    );
    w.saw("delivery/received", LATELY, &["kestrel"], &[]);
    w.saw("delivery/received", LATELY, &["kestrel-ltd"], &[]);
    let merges = w.get("/view/world")["panels"]["found"]["data"]["merges"].clone();
    let id = &merges[0]["id"];
    w.post(json!({"action":"merge","id":id}));
    let map = w.map();
    assert_eq!(map["nodes"].as_array().unwrap().len(), 1);
    let root = map["nodes"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(node(&map, &root)["totals"]["records"], 2);
    let card = w.card(&root);
    let receipts = card["details"]["attributes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "receipts")
        .unwrap()
        .clone();
    assert_eq!(receipts["value"], "2");
    let id = w.get("/view/world")["panels"]["found"]["data"]["merges"][0]["id"].clone();
    w.post(json!({"action":"undo","id":id}));
    let map = w.map();
    for id in ["kestrel", "kestrel-ltd"] {
        assert_eq!(node(&map, id)["totals"]["records"], 1, "{id}");
    }
    w.running.stop();
}

// ---------------------------------------------------------------------------
// Point 3: no word of a pack in the map

/// The code of a source file, without its comments.
fn code(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap();
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at..].split_once("*/").map_or("", |(_, r)| r);
    }
    out.push_str(rest);
    out.lines()
        .map(|l| match l.find("//") {
            // Keep an address such as http://, which is not a comment.
            Some(at) if at == 0 || !l[..at].ends_with(':') => &l[..at],
            _ => l,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The words of a text: a pack's names are made of letters, digits, `_` and `/`.
fn words(text: &str) -> BTreeSet<String> {
    let part = |c: char| c.is_alphanumeric() || "_/".contains(c);
    text.split(|c| !part(c))
        .flat_map(|w| w.split('/').chain([w]))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every name the shipped packs declare: kinds, keys, attributes, events and relations,
/// whole and without the pack's own prefix.
fn pack_words() -> BTreeSet<String> {
    let root = folder("map-words");
    copy_dir(&repo("packs"), &root.join("packs"));
    let schema = wire::schema(&wire::packs(&root).unwrap()).unwrap();
    let mut out = BTreeSet::new();
    let mut name = |id: &str| {
        out.insert(id.to_owned());
        out.insert(id.rsplit('/').next().unwrap().to_owned());
    };
    for (id, kind) in &schema.kinds {
        name(id.as_str());
        kind.keys.iter().for_each(|k| name(k));
        kind.attributes.keys().for_each(|a| name(a));
        kind.events.keys().for_each(|e| name(e.as_str()));
        kind.relations.keys().for_each(|r| name(r.as_str()));
    }
    out
}

#[test]
fn no_word_of_a_pack_is_in_the_maps_code() {
    // The kernel's own record types and fields are every pack's, such as `message`.
    let kernel: BTreeSet<String> = kernel::schema::records::record_types()
        .iter()
        .flat_map(|(id, def)| {
            [id.to_string()]
                .into_iter()
                .chain(def.fields.keys().cloned())
        })
        .collect();
    // Ordinary words of the model and the screen that a pack also has as a name.
    let shared = [
        "name",
        "handle",
        "question",
        "received",
        "decisions",
        "due",
        "held",
        "change",
        "merged",
    ];
    let packs = pack_words();
    for probe in [
        "person",
        "people/person",
        "people/replied",
        "replied",
        "email",
        "tank",
        "supplier_id",
        "people/reports_to",
    ] {
        assert!(packs.contains(probe), "{probe} is a pack's word");
    }
    let mut files = vec![
        repo("web/src/screens/EntityDetails.tsx"),
        repo("web/src/screens/KnowledgeMap.tsx"),
        repo("web/src/screens/MapLevels.tsx"),
        repo("web/src/screens/SmallMap.tsx"),
        repo("web/src/screens/Attached.tsx"),
        repo("web/src/screens/links.tsx"),
        repo("web/src/screens/Importance.tsx"),
        repo("web/src/view/map.ts"),
    ];
    files.extend(
        fs::read_dir(repo("crates/server/src/map"))
            .unwrap()
            .map(|f| f.unwrap().path()),
    );
    assert!(files.len() > 4, "{files:?}");
    // The map's own route, and its leads in World.
    files.push(repo("crates/server/src/map_routes.rs"));
    files.push(repo("web/src/screens/Leads.tsx"));
    let mut named = BTreeMap::new();
    for file in files {
        let found: Vec<String> = words(&code(&file))
            .intersection(&packs)
            .filter(|w| !kernel.contains(*w) && !shared.contains(&w.as_str()))
            .cloned()
            .collect();
        if !found.is_empty() {
            named.insert(file, found);
        }
    }
    assert!(named.is_empty(), "a pack's words: {named:#?}");
}

// ---------------------------------------------------------------------------
// Issue 164: the whole map in levels. Each entity has a place in its group, and each
// group one on the map

fn group<'m>(map: &'m Value, id: &str) -> &'m Value {
    let mut groups = map["groups"].as_array().unwrap().iter();
    groups.find(|g| g["id"] == id).unwrap()
}

/// The ids in a list of places.
fn placed(list: &Value) -> Vec<String> {
    let ids = list.as_array().unwrap().iter();
    ids.map(|id| id.as_str().unwrap().to_owned()).collect()
}

impl World {
    /// Add one entity the way the app stores it, now.
    fn add(&self, id: &str, kind: &str, keys: &[(&str, &str)]) {
        let text = |(k, v): &(&str, &str)| ((*k).to_owned(), (*v).to_owned());
        let entity = Entity {
            id: id.into(),
            kind: kind.into(),
            keys: keys.iter().map(text).collect(),
            stated: BTreeMap::new(),
        };
        let now = self.running.shared().now();
        self.running.shared().db().put_entity(&entity, now).unwrap();
    }
}

/// Sentence 6. Every new id here sorts before the ones already there.
#[test]
fn adding_an_entity_moves_no_group_and_no_other_entity() {
    let ids = people(30);
    let w = world_of("map-places", &ids);
    let me = "sam@example.invalid";
    // Everyone but the first six has a recent message.
    for (_, address) in &ids[6..] {
        w.message(LATELY, address, &[me], "Plan");
    }
    let first = 24;
    let before = w.map();
    assert_eq!(before["caps"]["group"], first);
    assert_eq!(w.map(), before, "the same world is the same picture");
    let people = placed(&group(&before, "people/person")["inside"]);
    assert_eq!(people.len(), 30);
    let most: BTreeSet<&str> = ids[6..].iter().map(|(id, _)| id.as_str()).collect();
    let drawn = |all: &[String]| all[..first].iter().cloned().collect::<BTreeSet<_>>();
    assert!(
        drawn(&people).iter().all(|id| most.contains(id.as_str())),
        "the first places are for those that matter most: {people:?}"
    );

    // One that matters less than those drawn takes the next place.
    w.add("a-quiet-one", "people/person", &[]);
    let added = placed(&group(&w.map(), "people/person")["inside"]);
    assert_eq!(added[..30], people[..]);
    assert_eq!(added[30], "a-quiet-one");

    // One that matters more takes the place of the one that now matters least.
    w.add(
        "a-busy-one",
        "people/person",
        &[("email", "busy@example.invalid")],
    );
    for _ in 0..3 {
        w.message(LATELY, "busy@example.invalid", &[me], "Plan");
    }
    let busy = placed(&group(&w.map(), "people/person")["inside"]);
    assert_eq!(busy.len(), 32);
    let moved: Vec<usize> = (0..31).filter(|n| busy[*n] != added[*n]).collect();
    assert_eq!(moved.len(), 1, "{busy:?}");
    assert_eq!(busy[moved[0]], "a-busy-one");
    assert_eq!(busy[31], added[moved[0]], "only the one it replaced moved");
    assert!(moved[0] < first);
    w.running.stop();
}

#[test]
fn a_new_group_stands_after_the_others() {
    let w = World::new(
        "map-new-group",
        &["_toy", "people"],
        &[],
        &[
            ("tank-a", "_toy/tank", &[], &[]),
            ("maya", "people/person", &[], &[]),
        ],
    );
    let names = |map: &Value| {
        let groups = map["groups"].as_array().unwrap().iter();
        groups
            .map(|g| g["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&w.map()), ["_toy/tank", "people/person"]);
    w.add("a-pump", "_toy/pump", &[]);
    let map = w.map();
    assert_eq!(names(&map), ["_toy/tank", "people/person", "_toy/pump"]);
    assert_eq!(
        map["description"],
        "3 groups. tank, 1 inside. person, 1 inside. pump, 1 inside."
    );
    w.running.stop();
}

/// A quiet entity gives its place to an active one, and hiding it moves nobody.
#[test]
fn active_entities_take_the_first_places() {
    let ids = people(26);
    let w = world_of("map-active-first", &ids);
    let me = "sam@example.invalid";
    // Old records for the first 25. Only the last two are active.
    for (_, address) in &ids[..24] {
        w.message("2026-09-01T10:00:00Z", address, &[me], "Plan");
    }
    let map = w.map();
    assert_eq!(group(&map, "people/person")["quiet"], 24);
    let places = placed(&group(&map, "people/person")["inside"]);
    for id in ["p024", "p025"] {
        let at = places.iter().position(|p| p == id).unwrap();
        assert!(at < 24, "{id} is at {at}");
    }
    w.running.stop();
}

/// Sentence 2. A confirmed link has a direction. One seen in records has none, so each end
/// is at the edge of the other's group, also when the record names a crowd.
#[test]
fn a_group_lists_the_entities_of_other_groups_that_link_into_it() {
    let mut ids = people(13);
    ids.push(("maya".into(), "maya@example.invalid".into()));
    let keys: Vec<[(&str, &str); 1]> = ids.iter().map(|(_, a)| [("email", a.as_str())]).collect();
    let mut things: Vec<Thing> = ids
        .iter()
        .zip(&keys)
        .map(|((id, _), k)| (id.as_str(), "people/person", &k[..], &[][..]))
        .collect();
    things.push(("tank-a", "_toy/tank", &[], &[]));
    things.push(("pump-1", "_toy/pump", &[], &[]));
    things.push(("pump-2", "_toy/pump", &[], &[]));
    things.push((
        "kestrel",
        "delivery/supplier",
        &[("supplier_id", "orders@kestrel.invalid")],
        &[],
    ));
    let w = World::new("map-edges", &["_toy", "people", "delivery"], &[], &things);
    let r = Relation {
        kind: "_toy/fed_by".into(),
        from: "tank-a".into(),
        to: "pump-1".into(),
        since: t("2026-10-01T00:00:00Z"),
        until: None,
    };
    w.running.shared().db().put_relation(&r, t(ADDED)).unwrap();
    let me = "sam@example.invalid";
    let all: Vec<&str> = ids[..13].iter().map(|(_, a)| a.as_str()).collect();
    w.message(
        LATELY,
        "orders@kestrel.invalid",
        &[&all[..], &[me]].concat(),
        "All",
    );
    let map = w.map();
    let outside = |id: &str| placed(&group(&map, id)["outside"]);
    assert_eq!(outside("_toy/pump"), ["tank-a"], "the tank links to a pump");
    assert_eq!(outside("_toy/tank"), [""; 0], "no pump links to the tank");
    assert_eq!(outside("people/person"), ["kestrel"]);
    assert_eq!(map["links"].as_array().unwrap().len(), 1, "a crowd");
    let seen = outside("delivery/supplier");
    assert_eq!(seen.len(), 13, "nobody is left out: {seen:?}");
    assert!(!seen.contains(&"maya".to_owned()), "she is on no record");
    assert_eq!(map["caps"]["outside"], 8);
    // The map draws a link you have not confirmed yet, so its other end is there too.
    w.draft("pump-2", "tank-a", "Fills", "weak");
    assert_eq!(placed(&group(&w.map(), "_toy/tank")["outside"]), ["pump-2"]);
    w.running.stop();
}

/// Sentence 7. A topic leads to the entity with most of its records.
#[test]
fn a_topic_is_found_by_its_words_with_the_entity_it_is_most_about() {
    let ids = people(2);
    let w = world_of("map-topics", &ids);
    let me = "sam@example.invalid";
    let (first, second) = (ids[0].1.as_str(), ids[1].1.as_str());
    w.message(LATELY, first, &[me], "Harbour lights");
    for _ in 0..2 {
        w.message(LATELY, second, &[me], "Harbour lights");
    }
    w.message(LATELY, first, &[me], "Lights");
    let find = |words: &str| {
        let path = format!("/view/world/topics?words={words}");
        let (code, v) = send_json(w.running.info(), "GET", &path, &Value::Null);
        assert_eq!(code, 200, "{path} {v}");
        v["data"].clone()
    };
    let found = find("lights%20HARBOUR");
    assert_eq!(found["total"], 1);
    assert_eq!(found["words"], "lights HARBOUR");
    let entity = json!({"id":"p001","name":"p001","kind":"person"});
    assert_eq!(
        found["items"],
        json!([{"name":"Harbour lights","records":2,"entity":entity}])
    );
    let topics = w.card("p001")["topics"].clone();
    assert_eq!(topics, json!([{"name":"Harbour lights","count":2}]));
    let both = find("lights");
    let names: Vec<&Value> = both["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["name"])
        .collect();
    assert_eq!(names, ["Lights", "Harbour lights"], "the exact name first");
    assert_eq!(find("boat")["total"], 0);
    let none = send_json(
        w.running.info(),
        "GET",
        "/view/world/topics?words=%20",
        &Value::Null,
    );
    assert_eq!(none.0, 400, "{}", none.1);
    w.running.stop();
}

// ---------------------------------------------------------------------------
// Point 8: the model has a version and a written shape

fn fields(v: &Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

/// The links around an expanded entity, and every page of them, are the ones the filter
/// draws. Their count is of those too.
#[test]
fn what_is_attached_to_an_entity_lists_the_links_a_filter_draws() {
    let w = linked("links-attached-filter");
    let id = w.draft("maya", "dan", "Supports", "strong");
    w.post(json!({"action":"confirm","id":id}));
    w.draft("dan", "pat", "Trusts", "medium");
    // Dan has one link of each kind: maya>dan confirmed, dan>pat assumed, dan-eli observed.
    let ends = |items: &Value| {
        let mut ids: Vec<String> = items
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    };
    for (query, expected) in [
        ("", vec!["eli", "maya", "pat"]),
        ("known=confirmed", vec!["maya"]),
        ("known=assumed", vec!["pat"]),
        ("known=observed", vec!["eli"]),
        ("strength=strong", vec!["maya"]),
        ("touches=pat", vec!["pat"]),
    ] {
        let entity = w.get(&format!("/view/entity/dan?{query}"))["overview"].clone();
        let drawn: Vec<Value> = entity["links"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["drawn"] == true)
            .cloned()
            .collect();
        assert_eq!(ends(&json!(drawn)), expected, "{query}");
        let groups = entity["attached"].as_array().unwrap();
        let card = groups.iter().find(|g| g["type"] == "links").unwrap();
        assert_eq!(ends(&card["items"]), expected, "{query}");
        assert_eq!(card["total"], expected.len(), "{query}");
        let path = format!("/view/entity/dan/attached/links?page=1&{query}");
        let (code, page) = send_json(w.running.info(), "GET", &path, &Value::Null);
        assert_eq!(code, 200, "{path} {page}");
        assert_eq!(ends(&page["items"]), expected, "{query}");
        assert_eq!(page["total"], expected.len(), "{query}");
    }
    w.running.stop();
}

/// Readers rely on these names. Change one, and the version goes up with it.
#[test]
fn version_nine_of_the_model_has_this_shape() {
    let w = World::new(
        "map-shape",
        &["people"],
        &[],
        &[
            (
                "maya",
                "people/person",
                &[("email", "maya@example.invalid")],
                &[],
            ),
            (
                "dan",
                "people/person",
                &[("email", "dan@example.invalid")],
                &[],
            ),
        ],
    );
    w.saw(
        "message",
        LATELY,
        &[],
        &[
            ("sender_id", "maya@example.invalid"),
            (
                "recipients",
                r#"["sam@example.invalid", "dan@example.invalid"]"#,
            ),
            ("thread_id", "plan"),
            ("subject", "Plan"),
        ],
    );
    let map = w.map();
    assert_eq!(map["version"], server::map::VERSION);
    assert_eq!(
        server::map::VERSION,
        9,
        "write down the shape of the new version below"
    );
    let mut shape = BTreeMap::from([
        ("map", fields(&map)),
        ("caps", fields(&map["caps"])),
        ("group", fields(&map["groups"][0])),
        ("node", fields(node(&map, "maya"))),
        ("importance", fields(&map["importance"])),
        ("signal", fields(&map["importance"]["signals"][0])),
        ("totals", fields(&map["nodes"][0]["totals"])),
        ("link", fields(&map["links"][0])),
    ]);
    let card = w.card("maya");
    shape.insert("details", fields(&card["details"]));
    shape.insert("attribute", fields(&card["details"]["attributes"][0]));
    shape.insert("event", fields(&card["details"]["events"][0]));
    shape.insert("attached", fields(&card["attached"][0]));
    let page = w.page("maya", 1);
    shape.insert("places", fields(&card["places"]));
    shape.insert("place", fields(&card["places"]["threads"]["items"][0]));
    shape.insert("page", fields(&page));
    shape.insert("record", fields(&page["items"][0]));
    let written: BTreeMap<&str, Vec<&str>> = BTreeMap::from([
        (
            "map",
            vec![
                "caps",
                "contacts",
                "description",
                "groups",
                "hidden",
                "importance",
                "links",
                "nodes",
                "relations",
                "start",
                "unlisted",
                "version",
            ],
        ),
        (
            "caps",
            vec![
                "attached",
                "contacts",
                "crowd",
                "group",
                "links",
                "outside",
                "page",
                "pairs",
                "places",
                "records",
                "results",
                "shared",
                "statements",
                "topics",
            ],
        ),
        (
            "group",
            vec![
                "about", "active", "entities", "id", "inside", "kinds", "name", "outside", "quiet",
            ],
        ),
        (
            "node",
            vec![
                "exchanged",
                "group",
                "id",
                "kind",
                "last",
                "local",
                "name",
                "place",
                "score",
                "scored",
                "since",
                "sources",
                "state",
                "totals",
            ],
        ),
        ("importance", vec!["about", "limits", "signals"]),
        ("signal", vec!["counts", "full", "worth"]),
        (
            "totals",
            vec![
                "decisions",
                "forecasts",
                "links",
                "meetings",
                "promises",
                "received",
                "records",
                "sent",
                "statements",
                "turns",
            ],
        ),
        (
            "link",
            vec![
                "about",
                "common",
                "crowd",
                "direction",
                "drawn",
                "from",
                "kind",
                "known",
                "label",
                "on",
                "records",
                "since",
                "strength",
                "to",
                "together",
                "topics",
            ],
        ),
        ("details", vec!["about", "attributes", "events"]),
        ("attribute", vec!["about", "known", "name", "unit", "value"]),
        ("event", vec!["about", "count", "kind", "last", "name"]),
        ("attached", vec!["items", "sorted", "total", "type"]),
        ("places", vec!["files", "links", "threads"]),
        ("place", vec!["at", "name", "records", "source"]),
        ("page", vec!["items", "page", "pages", "total"]),
        (
            "record",
            vec!["at", "body", "by", "direction", "source", "title"],
        ),
    ]);
    assert_eq!(shape, written);
    w.running.stop();
}

// #183. The same records count on the card, in both questions and in the note.
#[test]
fn record_identifiers_need_confirmation_and_removal_ungroups_the_asks() {
    let w = World::new(
        "record-identifiers",
        &["people", "work"],
        &[],
        &[
            ("harbor", "work/project", &[], &[]),
            ("tomas", "people/person", &[("handle", "tom")], &[]),
        ],
    );
    for n in 0..5 {
        w.saw(
            "message",
            LATELY,
            &[],
            &[
                ("sender_id", "tom"),
                ("recipients", r#"{"to":["you"]}"#),
                ("is_from_self", "false"),
                ("source", "chat"),
                ("thread_id", &format!("chat-{n}")),
                ("channel_id", "C-harbor"),
                ("body_text", &format!("Can you check plan {n}?")),
            ],
        );
    }
    for _ in 0..3 {
        w.saw(
            "event",
            LATELY,
            &[],
            &[("title", "Harbor billing sync"), ("source", "calendar")],
        );
    }
    // A separate series with the same title has its own explicit identifier.
    w.saw(
        "event",
        LATELY,
        &[],
        &[("title", "Harbor billing sync"), ("series", "other-series")],
    );
    let db = w.running.shared().db();
    let world = wire::world(db).unwrap();
    let read = advisor::situations::Advisor::new(db, &world, vec![])
        .unwrap()
        .read_asks(None, w.running.shared().now())
        .unwrap();
    assert_eq!(read.asks, 5);
    let get = |path: &str| {
        let (code, v) = send_json(w.running.info(), "GET", path, &Value::Null);
        assert_eq!(code, 200, "{v}");
        v
    };
    let check = |records: usize, group: Value| {
        let card = w.card("harbor");
        assert_eq!(card["node"]["totals"]["records"], records);
        assert_eq!(w.page("harbor", 1)["total"], records);
        // With no record it counts from the day it was added, 30 days ago.
        assert_eq!(
            get("/view/map?ask=quiet&kind=project&days=10")["data"]["matched"],
            usize::from(records == 0)
        );
        let top = &get("/view/map?ask=top&kind=project")["data"]["entities"][0];
        assert_eq!(top["totals"]["records"], records);
        assert_eq!(top["score"].as_u64().unwrap() > 0, records > 0);
        let note = get("/view/today/status-note");
        assert_eq!(note["groups"][0]["project"], group, "{note}");
        assert_eq!(note["groups"][0]["lines"].as_array().unwrap().len(), 5);
    };
    let found = w.get("/view/world")["panels"]["found"]["data"]["identifiers"].clone();
    check(0, Value::Null);
    for (field, value, count) in [
        ("channel_id", "C-harbor", 5),
        ("series", "Harbor billing sync", 3),
    ] {
        let suggestion = found
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["field"] == field)
            .unwrap();
        assert_eq!(suggestion["value"], value);
        assert_eq!(suggestion["count"], count);
        w.post(json!({"action":"tie","id":suggestion["id"],"entity":"harbor"}));
    }
    check(8, json!("harbor"));
    let card = w.card("harbor");
    let ids = card["identifiers"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    assert!(
        card["recent"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["direction"] == "Message")
    );
    assert_eq!(card["node"]["totals"]["received"], 0);
    assert_eq!(ids[0]["since"], "2026-12-01T09:00:00Z");
    assert_eq!(ids[0]["key"]["source"], "chat");
    assert_eq!(ids[1]["key"]["source"], "calendar");
    assert_eq!(
        card["statements"].as_array().unwrap().len() as u64,
        card["node"]["totals"]["statements"]
    );
    for (n, id) in ids.iter().enumerate() {
        w.post(json!({"action":"untie","entity":"harbor","previous":id}));
        check(if n == 0 { 3 } else { 0 }, Value::Null);
    }
    w.running.stop();
}

/// #183, points 1 to 3, for a team: its channel is suggested from the records, and they
/// join the team once you tie it.
#[test]
fn a_team_holds_its_channel_and_gets_the_records_in_it() {
    let w = World::new(
        "team-channel",
        &["people", "work"],
        &[],
        &[("storage", "people/team", &[], &[])],
    );
    for n in 0..3 {
        w.saw(
            "message",
            LATELY,
            &[],
            &[
                ("sender_id", "tom"),
                ("source", "chat"),
                ("thread_id", &format!("chat-{n}")),
                ("channel_id", "C-storage"),
                ("body_text", "The disks are full again."),
            ],
        );
    }
    assert_eq!(w.page("storage", 1)["total"], 0);
    let world = w.get("/view/world");
    let found = world["panels"]["found"]["data"]["identifiers"].as_array();
    let channel = found.unwrap().iter().find(|d| d["field"] == "channel_id");
    let channel = channel.unwrap_or_else(|| panic!("no channel to tie: {found:?}"));
    assert_eq!(channel["value"], "C-storage");
    assert_eq!(channel["count"], 3);
    w.post(json!({"action":"tie","id":channel["id"],"entity":"storage"}));
    assert_eq!(w.page("storage", 1)["total"], 3);
    // A team's channel does not make the team a project in the weekly note.
    let (code, note) = send_json(
        w.running.info(),
        "GET",
        "/view/today/status-note",
        &Value::Null,
    );
    assert_eq!(code, 200, "{note}");
    let groups = note["groups"].as_array().unwrap();
    assert!(groups.iter().all(|g| g["project"].is_null()), "{note}");
    w.running.stop();
}

/// A chat between two people and a meeting with one person are with that person, and a
/// meeting that was called off is nowhere, so none of them asks for a card.
#[test]
fn only_a_channel_and_a_meeting_of_several_ask_for_a_card() {
    let w = World::new(
        "places-that-ask",
        &["people", "work"],
        &[],
        &[("pier", "work/project", &[], &[])],
    );
    let several = r#"["sam@example.org","dan@example.org","pia@example.org"]"#;
    for n in 0..3 {
        for (channel, thread) in [("D0MAYA", "D0MAYA"), ("C-pier", "chat")] {
            let thread = format!("{thread}/{n}");
            let fields = [
                ("channel_id", channel),
                ("thread_id", &thread),
                ("source", "chat"),
            ];
            w.saw("message", LATELY, &[], &fields);
        }
        for (title, who, status) in [
            (
                "Maya / Sam 1:1",
                r#"["sam@example.org","maya@example.org"]"#,
                "confirmed",
            ),
            ("Boat drill", several, "cancelled"),
            ("Pier review", several, "confirmed"),
        ] {
            let fields = [
                ("title", title),
                ("attendees", who),
                ("status", status),
                ("source", "calendar"),
            ];
            w.saw("event", LATELY, &[], &fields);
        }
    }
    let world = w.get("/view/world");
    let found = world["panels"]["found"]["data"]["identifiers"]
        .as_array()
        .unwrap();
    let mut found: Vec<&str> = found.iter().map(|d| d["value"].as_str().unwrap()).collect();
    found.sort();
    assert_eq!(found, ["C-pier", "Pier review"]);
    w.running.stop();
}

#[test]
fn record_identifiers_match_only_their_fields_and_only_one_owner() {
    let w = World::new("identifier-fields", &["people", "work"], &[], &[]);
    let keys = json!([
        {"field":"channel_id","value":"shared","source":"chat"},
        {"field":"thread_id","value":"T-1","source":"mail"},
        {"field":"thread_id","value":"T-2","source":"mail"},
        {"field":"tracker_id","value":"TR-2","source":"tracker"},
        {"field":"file_address","value":"Plan.pdf","source":"mail"},
        {"field":"link_address","value":"https://example.invalid/Doc","source":"chat"}
    ]);
    let project = json!({"mode":"thing","kind":"work/project","name":"Pier","sentence":"Renew the pier.",
        "event":"Opened","dependencies":"Tide","prediction":"Will it open?","source":"Logs","identifiers":keys});
    let import =
        |apply| w.post(json!({"action":"import","world":{"entities":[project]},"apply":apply}));
    let preview = import(false);
    assert_eq!(preview["entities"][0]["identifiers"][1]["value"], "T-1");
    assert_eq!(w.map()["nodes"], json!([]));
    import(true);
    for (field, value) in [
        ("channel_id", "shared"),
        ("thread_id", "T-1"),
        ("thread_id", "T-2"),
        ("tracker_id", "TR-2"),
        ("attachments", r#"[{"name":"Plan.pdf"}]"#),
        ("body_text", "See https://example.invalid/Doc."),
    ] {
        w.saw("message", LATELY, &[], &[(field, value)]);
    }
    w.saw(
        "message",
        LATELY,
        &[],
        &[
            ("channel_id", "T-1"),
            ("sender_id", "shared"),
            ("thread_id", "TR-2"),
            ("body_text", "See https://example.invalid/doc"),
            ("subject", "Plan.pdf"),
        ],
    );
    w.saw("event", LATELY, &[], &[("title", "Pier")]);
    w.saw(
        "message",
        LATELY,
        &[],
        &[("sender_id", "https://example.invalid/Doc")],
    );
    // The tracker CSV maps its Key column to the project event's subject.
    w.saw("work/landed", LATELY, &["TR-2"], &[]);
    w.saw("work/landed", LATELY, &["TR-2"], &[("tracker_id", "TR-3")]);
    w.saw("message", LATELY, &["TR-2"], &[]);
    assert_eq!(w.page("pier", 1)["total"], 7);
    let (code, note) = send_json(
        w.running.info(),
        "GET",
        "/view/today/status-note",
        &Value::Null,
    );
    assert_eq!(code, 200, "{note}");
    assert_eq!(note["groups"][0]["project"], "pier");
    let draft = w.post(json!({"action":"draft","input":{"mode":"thing","kind":"work/project","name":"Quay",
        "sentence":"Renew the quay.","answers":["Opened","Tide","Will it open?","Logs"],"identifiers":[keys[0]]}}));
    assert_eq!(w.page("pier", 1)["total"], 7);
    w.post(json!({"action":"confirm","id":draft["id"]}));
    assert_eq!(w.page("pier", 1)["total"], 6);
    assert_eq!(w.page("quay", 1)["total"], 0);
    w.running.stop();
}

#[test]
fn record_identifiers_reject_bad_fields_stale_counts_and_ignored_suggestions() {
    let w = World::new(
        "identifier-review",
        &["people", "work"],
        &[],
        &[("harbor", "work/project", &[], &[])],
    );
    let reject = |action: Value| {
        let (code, _) = send_json(w.running.info(), "POST", "/intake", &action);
        assert_eq!(code, 400, "{action}");
    };
    for field in ["name", "body_text", "email"] {
        reject(
            json!({"action":"identify","entity":"harbor","identifier":{"field":field,"value":"Harbor","source":"me"}}),
        );
    }
    let message = || {
        w.saw(
            "message",
            LATELY,
            &[],
            &[(
                "body_text",
                "https://example.invalid/p and https://example.invalid/p",
            )],
        )
    };
    let found = || w.get("/view/world")["panels"]["found"]["data"]["identifiers"].clone();
    message();
    assert_eq!(found(), json!([]));
    message();
    let old = found()[0]["id"].clone();
    assert!(old.is_string());
    message();
    reject(json!({"action":"tie","entity":"harbor","id":old}));
    assert_eq!(w.page("harbor", 1)["total"], 0);
    let current = found();
    assert_eq!(current[0]["count"], 3);
    w.post(json!({"action":"dismiss","id":current[0]["id"]}));
    message();
    assert_eq!(found(), json!([]));
    w.post(json!({"action":"identify","entity":"harbor","identifier":{"field":"link_address","value":"https://example.invalid/p","source":"Meeting log"}}));
    assert_eq!(w.page("harbor", 1)["total"], 4);
    w.running.stop();
}

#[test]
fn preview_and_confirmation_use_the_same_channel_and_account() {
    let w = World::new(
        "channel-preview",
        &["people", "work"],
        &[],
        &[
            ("pier", "work/project", &[], &[]),
            ("buoy", "work/project", &[], &[]),
        ],
    );
    for account in ["one", "two"] {
        for n in 0..2 {
            let via = json!([{"source":"chat","account_id":account,"native_id":format!("{account}-{n}")}]).to_string();
            w.saw(
                "message",
                LATELY,
                &[],
                &[
                    ("channel_id", "C-same"),
                    ("seen_via", &via),
                    ("subject", account),
                ],
            );
        }
    }
    let found = w.get("/view/world");
    let drafts = found["panels"]["found"]["data"]["identifiers"]
        .as_array()
        .unwrap();
    assert_eq!(drafts.len(), 2);
    let one = drafts.iter().find(|d| d["account_id"] == "one").unwrap();
    assert_eq!(one["count"], 2);
    let path = format!("/view/world/lead/{}/records", one["id"].as_str().unwrap());
    let preview = || send_json(w.running.info(), "GET", &path, &Value::Null);
    let (code, records) = preview();
    assert_eq!(code, 200, "{records}");
    assert_eq!(records["total"], one["count"]);
    let items = records["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item["title"] == "one"), "{records}");
    assert_eq!(w.page("pier", 1)["total"], 0);
    w.post(json!({"action":"tie","id":one["id"],"entity":"pier"}));
    assert_eq!(preview().0, 400);
    assert_eq!(w.page("pier", 1)["total"], 2);
    let bind = |account: &str| {
        w.post(json!({"action":"import","apply":true,"world":{"identifiers":[{
            "entity":"buoy","source":"chat","account_id":account,"field":"channel_id","value":"C-same"
        }]}}));
    };
    bind("two");
    assert_eq!(w.page("buoy", 1)["total"], 2);
    bind("one");
    assert_eq!(w.page("buoy", 1)["total"], 2);
    assert_eq!(w.page("pier", 1)["total"], 0);
    w.running.stop();
}

#[test]
fn map_answers_include_confirmed_identifier_statements_until_removed() {
    let w = World::new(
        "identifier-answers",
        &["people", "work"],
        &[],
        &[("pier", "work/project", &[], &[])],
    );
    let ask = |question: &str| {
        let path = format!("/view/map?ask={question}");
        let (code, answer) = send_json(w.running.info(), "GET", &path, &Value::Null);
        assert_eq!(code, 200, "{answer}");
        answer["data"].clone()
    };
    let find = || ask("find&words=C-unique")["matched"].clone();
    assert_eq!(find(), 0);
    w.post(json!({"action":"identify","entity":"pier","identifier":{
        "field":"channel_id","value":"C-unique","source":"chat","account_id":"one"
    }}));
    assert_eq!(find(), 1);
    let about = ask("about&entity=pier");
    let stated = about["about"]["statements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["text"] == "channel_id · C-unique")
        .unwrap();
    assert_eq!(stated["known"], "stated");
    assert_eq!(stated["last"], "2026-12-01T09:00:00Z");
    let previous = &w.card("pier")["identifiers"][0];
    w.post(json!({"action":"untie","entity":"pier","previous":previous}));
    assert_eq!(find(), 0);
    w.running.stop();
}

/// Issue 186. A short name for a project you have: one entity with the records of both,
/// until you undo it. Every name, channel and message is invented.
#[test]
fn the_same_thing_under_two_names_has_the_records_of_both_until_undone() {
    const LONG: &str = "harbor-billing-migration";
    let w = World::new("two-names", &["people", "work"], &[], &[]);
    let project = |name: &str, channel: &str| {
        json!({"mode":"thing","kind":"work/project","name":name,"sentence":"Move the billing.",
            "event":"It ships","dependencies":"Review","prediction":"Will it ship?","source":"Plan",
            "identifiers":[{"field":"channel_id","value":channel,"source":"chat"}]})
    };
    let import = |entity: Value, duplicates: Value, apply: bool| {
        let world = json!({"entities":[entity],"duplicates":duplicates});
        w.post(json!({"action":"import","world":world,"apply":apply}))
    };
    import(
        project("Harbor billing migration", "C-move"),
        json!([]),
        true,
    );
    for (channel, count) in [("C-move", 3), ("C-harbor", 2)] {
        for _ in 0..count {
            w.saw("message", LATELY, &[], &[("channel_id", channel)]);
        }
    }
    // A message that only says the name joins nothing.
    let said = [
        ("subject", "Harbor billing"),
        ("body_text", "Harbor billing"),
    ];
    w.saw("message", LATELY, &[], &said);

    let short = project("Harbor billing", "C-harbor");
    let plan = import(short.clone(), json!([]), false);
    let pair = &plan["duplicates"][0];
    assert_eq!(pair["other"], LONG, "{plan}");
    let world = json!({"entities":[short],"duplicates":[]});
    let unanswered = json!({"action":"import","world":world,"apply":true});
    assert_eq!(
        send_json(w.running.info(), "POST", "/intake", &unanswered).0,
        400
    );
    assert_eq!(w.map()["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(w.page(LONG, 1)["total"], 3);

    import(short, json!([pair["choices"]["Same thing"]]), true);
    assert_eq!(w.map()["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(w.page(LONG, 1)["total"], 5);
    // The card has the other name and its channel, and either name opens it.
    let card = w.card(LONG);
    let keys = card["identifiers"].as_array().unwrap();
    let values: Vec<_> = keys.iter().map(|k| k["key"]["value"].as_str()).collect();
    assert_eq!(
        values,
        [Some("C-move"), Some("Harbor billing"), Some("C-harbor")]
    );
    assert_eq!(keys[1]["key"]["field"], "name");
    assert_eq!(keys[1]["since"], "2026-12-01T09:00:00Z");
    assert_eq!(
        card["statements"].as_array().unwrap().len() as u64,
        card["node"]["totals"]["statements"]
    );
    assert_eq!(w.card("Harbor%20billing")["node"]["id"], LONG);
    assert_eq!(w.map()["nodes"][0]["also"], json!(["Harbor billing"]));
    // A channel that came with the other name can be taken off this card.
    w.post(json!({"action":"untie","entity":LONG,"previous":keys[2]}));
    assert_eq!(w.page(LONG, 1)["total"], 3);
    w.post(json!({"action":"identify","entity":LONG,"identifier":keys[2]["key"]}));
    assert_eq!(w.page(LONG, 1)["total"], 5);

    let merges = || w.get("/view/world")["panels"]["found"]["data"]["merges"].clone();
    assert_eq!(merges()[0]["actions"], json!(["Undo merge"]));
    w.post(json!({"action":"undo","id":merges()[0]["id"]}));
    assert_eq!(w.map()["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(w.page("harbor-billing", 1)["total"], 0);
    assert_eq!(merges(), json!([]));
    w.running.stop();
}

/// Issue 186, point 4. A draft from records is listed with the entity it may be.
#[test]
fn a_draft_from_records_is_shown_with_the_entity_it_may_already_be() {
    let w = World::new(
        "draft-names",
        &["people", "delivery"],
        &[],
        &[(
            "north-pier",
            "delivery/supplier",
            &[("name", "North Pier")],
            &[],
        )],
    );
    for name in ["North Pier Supplies", "Kestrel Freight", "Kestrel"] {
        for _ in 0..2 {
            w.saw("document", LATELY, &[], &[("counterparty", name)]);
        }
    }
    let found = || w.get("/view/world")["panels"]["found"]["data"].clone();
    let first = found();
    let names = |list: &Value| -> Vec<String> {
        let rows = list.as_array().unwrap().iter();
        rows.map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(&first["items"]),
        ["Kestrel", "Kestrel Freight"],
        "{first}"
    );
    assert_eq!(
        names(&first["merges"]),
        ["North Pier Supplies and North Pier"]
    );
    let pair = &first["merges"][0];
    assert_eq!(
        pair["actions"],
        json!(["Same thing", "Part of", "Different"])
    );
    // The terminal and the agent tools list the same pair.
    let listed = w.post(json!({"action":"list"}));
    let drafts = listed.as_array().unwrap().iter();
    let alike: Vec<_> = drafts.filter(|d| d["alike"].is_array()).collect();
    assert_eq!(alike.len(), 1);
    assert_eq!(alike[0]["alike"][0]["id"], pair["id"]);
    // Adding every draft of the kind leaves this one for its own choice.
    // Two new names on the list that are alike are added, and asked about next.
    let reviews = json!([first["items"][0]["review"], first["items"][1]["review"]]);
    w.post(
        json!({"action":"review","kind":"delivery/supplier","reviews":reviews,"decision":"add"}),
    );
    assert_eq!(w.map()["nodes"].as_array().unwrap().len(), 3);
    assert_eq!(found()["merges"].as_array().unwrap().len(), 2);

    w.post(json!({"action":"settle","id":pair["id"],"choice":"different"}));
    let after = found();
    assert_eq!(names(&after["merges"]), ["Kestrel Freight and Kestrel"]);
    assert_eq!(names(&after["items"]), ["North Pier Supplies"]);
    w.running.stop();
}

/// #187, points 1 and 2: two entities with no record between them whose records hold the
/// same channel, series, file or address are linked by that. The link is only observed,
/// and says what it is, how many records are behind it and which.
#[test]
fn what_the_records_of_two_entities_both_hold_links_them() {
    const DOC: &str = "https://docs.example.invalid/d/harbour-plan";
    let names = [
        "maya", "dan", "eli", "pia", "noor", "rowan", "tomas", "wren",
    ];
    let mut things: Vec<(String, String)> = names
        .iter()
        .map(|n| ((*n).to_owned(), format!("{n}@example.invalid")))
        .collect();
    things.sort();
    let keys: Vec<[(&str, &str); 1]> = things
        .iter()
        .map(|(_, a)| [("email", a.as_str())])
        .collect();
    let mut all: Vec<Thing> = things
        .iter()
        .zip(&keys)
        .map(|((id, _), k)| (id.as_str(), "people/person", &k[..], &[][..]))
        .collect();
    all.push(("berth-4", "harbour/berth", &[], &[]));
    let w = World::new("map-common", &["people"], HARBOUR, &all);
    let chat = |at: &str, from: &str, source: &str, body: &str| {
        w.saw(
            "message",
            at,
            &[],
            &[
                ("sender_id", &format!("{from}@example.invalid")),
                ("is_from_self", "false"),
                ("channel_id", "C-tide"),
                ("channel_name", "tide-watch"),
                ("thread_id", &format!("{from}-{at}")),
                ("body_text", body),
                ("source", source),
            ],
        );
    };
    chat(
        "2026-11-10T10:00:00Z",
        "maya",
        "chat",
        "High water at noon.",
    );
    chat("2026-11-11T10:00:00Z", "maya", "chat", "And at midnight.");
    chat("2026-11-12T10:00:00Z", "dan", "chat", "The buoy is back.");
    // The same name in another chat tool is another channel.
    chat(LATELY, "tomas", "other-chat", "An invented line.");
    // One document, named by a message and by an event of a pack.
    let dates = format!("The dates are in {DOC}.");
    w.saw(
        "message",
        LATELY,
        &[],
        &[
            ("sender_id", "wren@example.invalid"),
            ("recipients", r#"["sam@example.invalid"]"#),
            ("is_from_self", "false"),
            ("body_text", &dates),
            ("source", "mail"),
        ],
    );
    w.saw("harbour/moored", LATELY, &["berth-4"], &[("url", DOC)]);
    // What a machine sent shows no tie.
    w.saw(
        "message",
        LATELY,
        &[],
        &[
            ("sender_id", "robot@example.invalid"),
            ("recipients", r#"["tomas@example.invalid"]"#),
            ("is_from_self", "false"),
            ("automated", "true"),
            ("body_text", &dates),
            ("source", "mail"),
        ],
    );
    // Two sittings of one series, with one of them at each.
    for who in ["eli", "pia"] {
        let there = json!([format!("{who}@example.invalid")]).to_string();
        w.saw(
            "event",
            LATELY,
            &[],
            &[
                ("title", "Harbour sync"),
                ("attendees", &there),
                ("source", "calendar"),
            ],
        );
    }
    for who in ["noor", "rowan"] {
        w.saw(
            "message",
            LATELY,
            &[],
            &[
                ("sender_id", &format!("{who}@example.invalid")),
                ("recipients", r#"["sam@example.invalid"]"#),
                ("is_from_self", "false"),
                ("subject", who),
                (
                    "attachments",
                    r#"[{"name":"depths.csv","media_type":"text/csv","raw_ref":"blob://1"},{"name":"logo.png","media_type":"image/png","raw_ref":"blob://2"}]"#,
                ),
                ("source", "mail"),
            ],
        );
    }

    let behind = |a: &str, b: &str| w.records(a, &format!("with={b}"));
    let map = w.map();
    assert_eq!(
        map["links"].as_array().unwrap().len(),
        4,
        "{}",
        map["links"]
    );
    // Behind each is a row for every subject or chat they are in.
    for (a, b, records, rows, label, on) in [
        (
            "maya",
            "dan",
            3,
            1,
            "Same channel in 3 records",
            "tide-watch",
        ),
        ("wren", "berth-4", 2, 2, "Same link in 2 records", DOC),
        (
            "eli",
            "pia",
            2,
            1,
            "Same meeting series in 2 records",
            "Harbour sync",
        ),
        (
            "noor",
            "rowan",
            2,
            2,
            "Same file in 2 records",
            "depths.csv",
        ),
    ] {
        let found = links(&map, a, b);
        assert_eq!(found.len(), 1, "{a} {b}");
        let l = found[0];
        assert_eq!(l["label"], label);
        assert_eq!(
            (&l["known"], &l["kind"], &l["strength"], &l["records"]),
            (
                &json!("observed"),
                &json!("In common"),
                &Value::Null,
                &json!(0)
            )
        );
        assert_eq!(l["common"]["records"], records);
        assert_eq!(l["on"], on);
        assert_eq!(behind(a, b)["total"], rows);
        assert_eq!(behind(b, a)["total"], rows);
        for id in [a, b] {
            let card = w.card(id);
            assert_eq!(card["links"].as_array().unwrap().len(), 1);
            assert_eq!(card["links"][0]["label"], label);
            assert_eq!(card["links"][0]["on"], on);
        }
    }
    // A chat is one place to read more, by its name, with every thread in it.
    assert_eq!(
        w.card("maya")["places"]["threads"],
        json!({"total":1,"items":[
            {"name":"tide-watch","at":"2026-11-11T10:00:00Z","source":"chat","records":2}
        ]})
    );
    // It began when the second of them was there too.
    assert_eq!(
        links(&map, "maya", "dan")[0]["since"],
        "2026-11-12T10:00:00Z"
    );
    // The chat is one row, with its newest message, how many there are and who wrote them.
    assert_eq!(
        behind("maya", "dan")["items"],
        json!([{"at":"2026-11-12T10:00:00Z","source":"chat","direction":"Received",
            "by":["dan","maya"],"records":3,"title":"","body":"The buoy is back."}])
    );
    assert_eq!(node(&map, "tomas")["totals"]["links"], 0);
    let summary = w.get("/view/world")["summary"].clone();
    assert!(
        summary.as_str().unwrap().contains("0 relations"),
        "{summary}"
    );

    // Once a record names both, they are linked by it, and the one link says the rest.
    w.message(
        LATELY,
        "sam@example.invalid",
        &["maya@example.invalid", "dan@example.invalid"],
        "Plan",
    );
    let map = w.map();
    let found = links(&map, "maya", "dan");
    assert_eq!(found.len(), 1);
    assert_eq!(
        (&found[0]["kind"], &found[0]["label"], &found[0]["records"]),
        (
            &json!("Seen together"),
            &json!("1 shared topic · same channel in 3 more"),
            &json!(1)
        )
    );
    assert_eq!(found[0]["on"], "Plan", "the record that names both leads");
    assert_eq!(column(&behind("maya", "dan"), "title"), ["Plan", ""]);

    // A link you confirm stays the only one, in your words.
    let draft = w.draft("maya", "dan", "Supports", "strong");
    let map = w.map();
    let found = links(&map, "maya", "dan");
    let known: Vec<_> = found.iter().map(|l| &l["known"]).collect();
    assert_eq!(known, ["assumed", "observed"]);
    w.post(json!({"action":"confirm","id":draft}));
    let map = w.map();
    let found = links(&map, "maya", "dan");
    assert_eq!(found.len(), 1);
    assert_eq!(
        (&found[0]["known"], &found[0]["label"], &found[0]["common"]),
        (
            &json!("confirmed"),
            &json!("Supports · up strong"),
            &json!({"records":3,"label":"same channel in 3 more"})
        )
    );
    let draft = w.draft("noor", "rowan", "Supports", "strong");
    w.post(json!({"action":"confirm","id":draft}));
    let map = w.map();
    let found = links(&map, "noor", "rowan");
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0]["common"],
        json!({"records":2,"label":"same file in 2 records"})
    );
    w.running.stop();
}

/// A calendar sends the same invitation again for each change to an event. That is one
/// message and one thing both are on. What went to a crowd, most of it unknown to World,
/// ties no two of those on it.
#[test]
fn two_people_are_tied_by_what_they_share_and_not_by_how_often_it_was_sent() {
    let ids =
        ["maya", "dan", "pia", "eli"].map(|id| (id.to_owned(), format!("{id}@example.invalid")));
    let w = world_of("map-shared-topics", &ids);
    let [maya, dan, pia, eli] = [0, 1, 2, 3].map(|n| ids[n].1.as_str());
    let me = "sam@example.invalid";
    let wrote = |at: &str, from: &str, to: &[&str], subject: &str, body: &str| {
        let to = json!(to).to_string();
        let mine = (from == me).to_string();
        w.saw(
            "message",
            at,
            &[],
            &[
                ("sender_id", from),
                ("recipients", &to),
                ("is_from_self", &mine),
                ("subject", subject),
                ("body_text", body),
                ("source", "mail"),
            ],
        );
    };
    // The second was read from a list of mail, which cuts a text short.
    let invitation = "Hello all, this is our weekly look at the tide boards.";
    for (day, subject, words) in [
        (10, "Tide boards", invitation),
        (11, "Tide boards", &invitation[..48]),
        (12, "Canceled: Tide boards", invitation),
    ] {
        let at = format!("2026-11-{day}T10:00:00Z");
        wrote(&at, pia, &[me, maya, dan], subject, words);
    }
    wrote(
        "2026-11-13T10:00:00Z",
        dan,
        &[me, maya],
        "Oars",
        "Two are missing.",
    );
    wrote(
        "2026-11-14T10:00:00Z",
        maya,
        &[me, dan],
        "Re: Oars",
        "Thanks!",
    );
    wrote(
        "2026-11-15T10:00:00Z",
        dan,
        &[me, maya],
        "Re: Oars",
        "Thanks!",
    );
    wrote(
        "2026-11-16T10:00:00Z",
        dan,
        &[me, maya],
        "Re: Oars",
        "Thanks!",
    );
    // Thirteen people are on this one. World knows three of them.
    let others: Vec<String> = (0..10)
        .map(|n| format!("crew-{n}@example.invalid"))
        .collect();
    let all: Vec<&str> = [me, maya, eli]
        .into_iter()
        .chain(others.iter().map(String::as_str))
        .collect();
    wrote(LATELY, pia, &all, "All hands", "See you there.");

    let map = w.map();
    let received = |id: &str| node(&map, id)["totals"]["received"].clone();
    assert_eq!(received("pia"), 2, "one invitation and the notice to all");
    assert_eq!(received("dan"), 3, "short words can be said twice");
    let l = links(&map, "maya", "dan")[0];
    assert_eq!(
        (&l["label"], &l["records"], &l["crowd"]),
        (&json!("2 shared topics"), &json!(5), &json!(false))
    );
    assert_eq!(l["on"], "Oars", "Pia is on the other one too");
    let rows = w.records("maya", "with=dan");
    assert_eq!(rows["total"], 2);
    let told = |r: &Value| (r["title"].clone(), r["by"].clone(), r["records"].clone());
    assert_eq!(
        rows["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(told)
            .collect::<Vec<_>>(),
        [
            (json!("Oars"), json!(["dan", "maya"]), json!(4)),
            (json!("Tide boards"), json!(["pia"]), Value::Null),
        ]
    );
    // Pia and Maya share a small mail as well, and that is what counts for them.
    assert_eq!(links(&map, "maya", "pia")[0]["label"], "1 shared topic");
    assert_eq!(links(&map, "maya", "pia")[0]["on"], "Tide boards");
    // Eli is only on the big one: no line, and the card says why.
    assert!(links(&map, "eli", "maya").is_empty() && links(&map, "eli", "pia").is_empty());
    assert_eq!(map["unlisted"], 2);
    let card = w.card("eli");
    let said: Vec<_> = card["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (&l["label"], &l["crowd"]))
        .collect();
    let label = json!("1 shared topic, to more than 12 people");
    assert_eq!(said, [(&label, &json!(true)); 2]);
    assert_eq!(
        w.records("eli", "with=maya")["items"][0]["title"],
        "All hands"
    );
    // On a card, what only a crowd shares comes after what a few do.
    let last = w.card("pia")["links"].as_array().unwrap().last().unwrap()["id"].clone();
    assert_eq!(last, "eli");
    w.running.stop();
}

/// Two people have a link in common when it came from one of them. The same link in your
/// own message to each, or in a notice to a crowd, says nothing of the two.
#[test]
fn a_link_you_sent_to_both_or_a_crowd_was_sent_ties_no_two() {
    let ids = ["maya", "dan", "pia"].map(|id| (id.to_owned(), format!("{id}@example.invalid")));
    let w = world_of("map-common-yours", &ids);
    let [maya, dan, pia] = [0, 1, 2].map(|n| ids[n].1.as_str());
    let me = "sam@example.invalid";
    let sent = |from: &str, to: &[&str], subject: &str| {
        let to = json!(to).to_string();
        let mine = (from == me).to_string();
        let body = "Worth reading: https://docs.example.invalid/d/tides";
        w.saw(
            "message",
            LATELY,
            &[],
            &[
                ("sender_id", from),
                ("recipients", &to),
                ("is_from_self", &mine),
                ("subject", subject),
                ("body_text", body),
                ("source", "mail"),
            ],
        );
    };
    sent(me, &[maya], "For Maya");
    sent(me, &[dan], "For Dan");
    assert_eq!(w.map()["links"], json!([]), "you are what they share");
    let others: Vec<String> = (0..13)
        .map(|n| format!("crew-{n}@example.invalid"))
        .collect();
    let all: Vec<&str> = [me, dan]
        .into_iter()
        .chain(others.iter().map(String::as_str))
        .collect();
    sent("news@example.invalid", &all, "This week");
    assert_eq!(
        w.map()["links"],
        json!([]),
        "Dan was only one of its readers"
    );
    // Pia writes to you about it. Now it is hers, and Maya and Dan have it from you.
    sent(pia, &[me], "The harbour plan");
    let map = w.map();
    assert_eq!(
        links(&map, "pia", "maya")[0]["label"],
        "Same link in 2 records"
    );
    assert_eq!(
        links(&map, "pia", "dan")[0]["label"],
        "Same link in 2 records"
    );
    assert!(links(&map, "maya", "dan").is_empty());
    w.running.stop();
}

/// #187: what a crowd has in common ties no two of them, as with a record that names one.
#[test]
fn a_series_a_crowd_is_in_links_no_pair() {
    let ids = people(13);
    let w = world_of("map-common-crowd", &ids);
    let sitting = |who: &str| {
        let there = json!([who]).to_string();
        w.saw(
            "event",
            LATELY,
            &[],
            &[("title", "All hands"), ("attendees", &there)],
        );
    };
    for (_, address) in &ids[..12] {
        sitting(address);
    }
    assert_eq!(w.map()["links"].as_array().unwrap().len(), 66);
    sitting(&ids[12].1);
    assert_eq!(w.map()["links"], json!([]));
    w.running.stop();
}

/// #187 with #168: a pair the map has no room for is still counted by what links it.
#[test]
fn pairs_with_only_something_in_common_are_filtered_and_counted_as_that() {
    let ids = people(96);
    let w = world_of("map-common-many", &ids);
    for (n, (_, address)) in ids.iter().enumerate() {
        let there = json!([address]).to_string();
        let title = format!("Sitting {}", n / 12);
        w.saw(
            "event",
            LATELY,
            &[],
            &[("title", &title), ("attendees", &there)],
        );
    }
    let hidden = |filter: &str| {
        let map = w.get(&format!("/view/world{filter}"))["panels"]["graph"]["data"].clone();
        assert_eq!(map["links"].as_array().unwrap().len(), 500);
        assert_eq!(map["unlisted"], 28);
        assert_eq!(map["relations"], json!(["In common"]));
        map["hidden"].clone()
    };
    assert_eq!(hidden(""), 0);
    assert_eq!(hidden("?relation=In%20common"), 0);
    assert_eq!(hidden("?relation=Seen%20together"), 528);
    w.running.stop();
}
