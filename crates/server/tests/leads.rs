//! Issue 170: what the records suggest and World does not hold. Over real HTTP, on the
//! people pack and invented people, with a clock that moves only when told. `cli/tests/map.rs`
//! holds that the CLI, the agent tool and the route give the same leads.

mod support;

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Entity, Event, Value as Field};
use schedule::ManualClock;
use serde_json::{Value, json};
use server::context_items::ContextItems;
use server::{Running, wire};
use store::Db;
use support::*;

const KINDS: [&str; 3] = ["missing_link", "not_in_world", "much_depends"];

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
    running: Running,
    clock: Arc<ManualClock>,
    next: Cell<usize>,
}

impl World {
    /// These people, by id, and no record.
    fn new(name: &str, people: &[&str]) -> World {
        let root = folder(name);
        copy_dir(&repo("packs/people"), &root.join("packs/people"));
        let db = Db::open(&root).unwrap();
        let at = t("2026-11-01T09:00:00Z");
        for kind in wire::packs(&root).unwrap()[0].schema.kinds.values() {
            db.put_kind(kind, at).unwrap();
        }
        for id in people {
            let person = Entity {
                id: (*id).into(),
                kind: "people/person".into(),
                keys: [("email".to_owned(), address(id))].into(),
                stated: Default::default(),
            };
            db.put_entity(&person, at).unwrap();
        }
        drop(db);
        let clock = clock();
        let running = start(options(&root, &clock).routes(vec![
            server::core_routes(),
            server::intake_routes::routes(ContextItems::Absent),
            server::map_routes::routes(),
        ]));
        World {
            running,
            clock,
            next: Cell::new(0),
        }
    }

    /// One message, as an import leaves it.
    fn message(&self, from: &str, to: &[&str], subject: &str, more: &[(&str, Field)]) {
        let to: Vec<String> = to.iter().map(|who| address(who)).collect();
        let text = |s: &str| Field::Text(s.to_owned());
        let mut fields = vec![
            ("sender_id", text(&address(from))),
            ("recipients", text(&json!(to).to_string())),
            ("is_from_self", Field::Bool(from == "sam")),
            ("subject", text(subject)),
            ("body_text", text("An invented line.")),
            ("source", text("mail")),
        ];
        fields.extend(more.iter().cloned());
        self.record("message", fields);
    }

    /// One record. Each is a minute after the last.
    fn record(&self, kind: &str, fields: Vec<(&str, Field)>) {
        let n = self.next.get();
        self.next.set(n + 1);
        let mut e = Event::draft(
            kind,
            t(&format!("2026-11-20T10:{n:02}:00Z")),
            vec![],
            fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        );
        e.id = format!("rec-{n:03}").as_str().into();
        e.content_key = Some(e.id.to_string());
        let (db, now) = (self.running.shared().db(), self.running.shared().now());
        e.recorded_at = now;
        db.append(LogId::Observed, now, &[Row::Event(e)], None)
            .unwrap();
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        send_json(self.running.info(), method, path, body)
    }

    fn act(&self, body: Value) -> Value {
        let (code, v) = self.send("POST", "/intake", &body);
        assert_eq!(code, 200, "{body} {v}");
        v
    }

    /// World, checked against the screen's schema.
    fn view(&self) -> Value {
        let (code, v) = self.send("GET", "/view/world", &Value::Null);
        assert_eq!(code, 200, "{v}");
        let schema = fs::read_to_string(repo("web/schema/world.schema.json")).unwrap();
        let schema: Value = serde_json::from_str(&schema).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        if let Some(e) = validator.iter_errors(&v).next() {
            panic!("{e} at {} in {v}", e.instance_path())
        }
        v["panels"].clone()
    }

    fn leads(&self) -> Value {
        self.view()["found"]["data"]["leads"].clone()
    }

    /// How many of each kind there are, in the order of [`KINDS`].
    fn totals(&self) -> [u64; 3] {
        let leads = self.leads();
        KINDS.map(|kind| leads[kind]["total"].as_u64().unwrap())
    }

    /// The subjects of the records behind a lead, and how many there are.
    fn behind(&self, lead: &Value) -> (u64, Vec<String>) {
        let path = format!("/view/world/lead/{}/records", lead["id"].as_str().unwrap());
        let (code, v) = self.send("GET", &path, &Value::Null);
        assert_eq!(code, 200, "{v}");
        let titles = v["items"].as_array().unwrap().iter();
        let titles = titles.map(|r| r["title"].as_str().unwrap().to_owned());
        (v["total"].as_u64().unwrap(), titles.collect())
    }

    fn draft_link(&self, from: &str, to: &str) -> String {
        let input = json!({"mode":"link","name":"works with","sentence":"They work together.",
            "kind":"","answers":["up","strong"],"from":from,"to":to});
        let draft = self.act(json!({"action":"draft","input":input}));
        draft["id"].as_str().unwrap().to_owned()
    }

    fn link(&self, from: &str, to: &str) {
        let id = self.draft_link(from, to);
        self.act(json!({"action":"confirm","id":id}));
    }
}

fn address(who: &str) -> String {
    format!("{who}@example.invalid")
}

fn rows(list: &Value) -> &Vec<Value> {
    list["items"].as_array().unwrap()
}

fn names(list: &Value) -> Vec<&str> {
    rows(list)
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect()
}

fn ends(lead: &Value) -> Vec<&str> {
    let ends = lead["entities"].as_array().unwrap().iter();
    ends.map(|e| e["id"].as_str().unwrap()).collect()
}

/// Point 10, and the machine's messages of point 9.
#[test]
fn five_shared_records_and_no_link_are_one_lead_until_you_add_the_link() {
    let w = World::new("leads-link", &["maya", "pia", "dan"]);
    for n in 1..=5 {
        w.message("maya", &["sam", "pia"], &format!("Note {n}"), &[]);
    }
    // Two are too few, and what a machine sent to both is no tie.
    for n in 1..=2 {
        w.message("maya", &["sam", "dan"], &format!("Plan {n}"), &[]);
    }
    for _ in 0..5 {
        let sent = [("automated", Field::Bool(true))];
        w.message("robot", &["maya", "pia", "dan"], "Digest", &sent);
    }
    assert_eq!(w.totals(), [1, 0, 0], "{}", w.leads());
    let leads = w.leads();
    let lead = &rows(&leads["missing_link"])[0];
    assert_eq!(ends(lead), ["maya", "pia"]);
    assert_eq!(lead["count"], 5);
    let newest = ["Note 5", "Note 4", "Note 3", "Note 2", "Note 1"];
    assert_eq!(w.behind(lead), (5, newest.map(str::to_owned).to_vec()));

    // A draft links nothing. The lead is put away while the draft waits for you, so that
    // one link is not drafted twice, and it is back if you discard the draft.
    let confirmed = || {
        let map = w.view()["graph"]["data"]["links"].clone();
        let links = map.as_array().unwrap().iter();
        links.filter(|l| l["known"] == "confirmed").count()
    };
    let draft = w.draft_link("pia", "maya");
    assert_eq!((w.totals(), confirmed()), ([0, 0, 0], 0));
    w.act(json!({"action":"ignore","id":draft}));
    assert_eq!(rows(&w.leads()["missing_link"])[0]["id"], lead["id"]);

    w.link("pia", "maya");
    assert_eq!((w.totals(), confirmed()), ([0, 0, 0], 1));
    let gone = format!("/view/world/lead/{}/records", lead["id"].as_str().unwrap());
    let (code, v) = w.send("GET", &gone, &Value::Null);
    assert_eq!(code, 400, "{v}");
}

/// Point 3.
#[test]
fn a_subject_or_a_file_that_recurs_and_has_no_entity_is_a_lead() {
    let w = World::new("leads-new", &["maya", "eli"]);
    let file = |name: &str| {
        let listed =
            json!([{"name": name, "media_type": "text/csv", "raw_ref": format!("blob://{name}")}]);
        [("attachments", Field::Text(listed.to_string()))]
    };
    // An import keeps a file it can read as a document too.
    let copy = |name: &str| {
        let text = |s: String| Field::Text(s);
        let fields = vec![
            ("title", text(name.to_owned())),
            ("body_text", text("site,depth".into())),
            ("raw_ref", text(format!("blob://{name}"))),
        ];
        w.record("document", fields);
    };
    // `Eli` is inside the word `Delivery`, and is not what the records are about.
    for subject in ["Delivery dates", "Re: Delivery dates", "delivery dates"] {
        w.message("maya", &["sam"], subject, &[]);
        w.message("maya", &["sam"], "Eli's leave", &[]);
    }
    for subject in ["Depths", "Soundings", "harbour-depths.csv", "Charts"] {
        w.message("maya", &["sam"], subject, &file("harbour-depths.csv"));
    }
    for _ in 0..2 {
        w.message("maya", &["sam"], "Roof", &file("roof.csv"));
        w.message("bo", &["sam"], "", &[]);
    }
    copy("harbour-depths.csv");
    copy("roof.csv");
    let leads = w.leads();
    let new = &leads["not_in_world"];
    assert_eq!(names(new), ["harbour-depths.csv", "Delivery dates"]);
    assert_eq!(
        rows(new)[0]["count"],
        4,
        "a record counts once, and a file once where it was sent"
    );
    assert_eq!(
        rows(new)[0]["why"],
        "A file in 4 records. No entity matches it."
    );
    assert_eq!(
        rows(new)[1]["why"],
        "The subject of 3 records. No entity matches it."
    );
    assert_eq!(w.behind(&rows(new)[0]).0, 4);
    assert_eq!(w.behind(&rows(new)[1]).0, 3);

    // A name that recurs is beside them, with its own records.
    let view = w.view();
    let found = &view["found"]["data"];
    assert_eq!(found["items"].as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found["items"][0]["identifier"], address("bo"));
    assert_eq!(w.behind(&found["items"][0]).0, 2);

    let input = json!({"mode":"thing","name":"Delivery dates","kind":"topic",
        "sentence":"When each delivery is due.","answers":["a","b","c","d"]});
    let draft = w.act(json!({"action":"draft","input":input}));
    assert_eq!(names(&w.leads()["not_in_world"]), ["harbour-depths.csv"]);
    w.act(json!({"action":"confirm","id":draft["id"]}));
    assert_eq!(names(&w.leads()["not_in_world"]), ["harbour-depths.csv"]);
}

/// Points 3 and 6. The same identifier can be a contact and a subject.
#[test]
fn an_ignored_contact_does_not_return_as_a_subject() {
    let w = World::new("leads-contact", &[]);
    let add = || w.message("cedar", &["sam"], &address("cedar"), &[]);
    for _ in 0..3 {
        add();
    }
    let view = w.view();
    let found = &view["found"]["data"];
    let contact = &found["items"][0];
    assert_eq!(contact["identifier"], address("cedar"));
    w.act(json!({"action":"ignore","id":contact["id"]}));
    add();
    assert_eq!(w.totals(), [0, 0, 0], "Ignore survives a new count");
    assert_eq!(
        found["leads"]["not_in_world"]["total"], 0,
        "one row per name"
    );
}

/// Points 3 and 5. Even a source outside the newest four records restricts the draft.
#[test]
fn a_subject_keeps_all_its_sources_through_review() {
    let w = World::new("leads-sources", &["maya"]);
    for source in ["private", "mail", "mail", "mail", "mail"] {
        w.message(
            "maya",
            &["sam"],
            "Harbour plans",
            &[("source", Field::Text(source.into()))],
        );
    }
    let leads = w.leads();
    let lead = &rows(&leads["not_in_world"])[0];
    let input = json!({"mode":"thing","name":"Harbour plans","kind":"topic",
        "sentence":"A survey.","answers":["Review","Weather","When will it finish?","mail"]});
    let draft = w.act(json!({"action":"draft","input":input,"lead":lead["id"]}));
    assert_eq!(draft["sources"], json!(["mail", "private"]));
    let revised = w.act(json!({"action":"draft","input":input,"replace":draft["id"]}));
    assert_eq!(revised["sources"], draft["sources"]);
    let (code, _) = w.send(
        "POST",
        "/intake",
        &json!({"action":"draft","input":input,"lead":lead["id"]}),
    );
    assert_eq!(code, 400, "a stale lead cannot start another draft");
}

/// Point 4.
#[test]
fn an_entity_that_much_rests_on_and_nothing_is_said_of_is_a_lead() {
    let w = World::new("leads-rest", &["noor", "maya", "pia", "dan"]);
    w.message("noor", &["sam"], "Lighthouse", &[]);
    w.link("maya", "noor");
    w.link("pia", "noor");
    assert_eq!(w.totals(), [0, 0, 0], "two links are too few");
    w.link("dan", "noor");
    let leads = w.leads();
    let lead = &rows(&leads["much_depends"])[0];
    assert_eq!(w.totals(), [0, 0, 1], "{leads}");
    assert_eq!(ends(lead), ["noor"]);
    assert_eq!(lead["count"], 3);
    assert_eq!(lead["why"], "3 links point to it. It has no statement.");
    assert_eq!(w.behind(lead), (1, vec!["Lighthouse".to_owned()]));

    let said = json!({"action":"observe","entity":"noor","when":"asked about the lighthouse",
        "then":"replies within two days"});
    w.act(said);
    assert_eq!(w.totals(), [0, 0, 0], "a new statement settles it");
    w.clock.set(t("2027-02-28T09:00:00Z"));
    assert_eq!(w.totals(), [0, 0, 0], "89 days on it still does");
    w.clock.set(t("2027-03-01T09:00:00Z"));
    let leads = w.leads();
    assert_eq!(
        rows(&leads["much_depends"])[0]["why"],
        "3 links point to it. Its last statement is from 2026-12-01."
    );
}

/// Point 6. More of the same records do not bring a lead back.
#[test]
fn a_lead_you_ignored_stays_ignored() {
    let w = World::new("leads-ignore", &["maya", "pia", "noor", "dan", "rowan"]);
    let shared = || w.message("maya", &["sam", "pia"], "Regatta", &[]);
    (0..3).for_each(|_| shared());
    for id in ["dan", "rowan", "pia"] {
        w.link(id, "noor");
    }
    assert_eq!(w.totals(), [1, 1, 1], "{}", w.leads());
    let leads = w.leads();
    for (n, kind) in KINDS.into_iter().enumerate() {
        let id = &rows(&leads[kind])[0]["id"];
        w.act(json!({"action":"ignore","id":id}));
        let left = KINDS.map(|k| u64::from(KINDS.iter().position(|x| *x == k) > Some(n)));
        assert_eq!(w.totals(), left, "ignoring one leaves the others");
    }
    shared();
    w.link("maya", "noor");
    assert_eq!(w.totals(), [0, 0, 0]);
    let (code, all) = w.send("POST", "/map/leads", &json!({}));
    assert_eq!((code, &all["matched"]), (200, &json!(0)), "{all}");
    let none = json!({"action":"ignore","id":"no-such-lead"});
    let (code, v) = w.send("POST", "/intake", &none);
    assert_eq!(code, 400, "{v}");
}

/// Points 1 and 8.
#[test]
fn leads_come_by_importance_then_by_count_and_none_is_left_out_without_a_count() {
    let ids: Vec<String> = (0..9).map(|n| format!("p{n}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let people = [&ids[..], &["maya", "pia", "dan", "noor"]].concat();
    let w = World::new("leads-order", &people);
    // Nine people on three records are 36 pairs.
    for n in 0..3 {
        w.message("sam", &ids, &format!("Regatta {n}"), &[]);
    }
    for n in 0..4 {
        w.message("maya", &["sam", "pia"], &format!("Note {n}"), &[]);
    }
    let leads = w.leads();
    let pairs = &leads["missing_link"];
    assert_eq!(pairs["total"], 37);
    assert_eq!(rows(pairs).len(), 25);
    assert_eq!(pairs["first"], 3);
    assert_eq!(ends(&rows(pairs)[0]), ["maya", "pia"], "most records first");

    // Two links point to `p8`, so it matters more than the pair with one more record.
    w.link("dan", "p8");
    w.link("noor", "p8");
    let leads = w.leads();
    let pairs = rows(&leads["missing_link"]);
    let top: Vec<_> = pairs.iter().take(8).map(ends).collect();
    assert!(top.iter().all(|pair| pair.contains(&"p8")), "{top:?}");
    assert_eq!(ends(&pairs[8]), ["maya", "pia"]);
}
