//! Issues 170 and 187: what the records suggest and World does not hold. Over real HTTP, on
//! the people pack and invented people, with a clock that moves only when told.
//! `cli/tests/map.rs` holds that the CLI, the agent tool and the route give the same leads.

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

const KINDS: [&str; 4] = [
    "missing_link",
    "not_in_world",
    "much_depends",
    "should_talk",
];
const DOC: &str = "https://docs.example.invalid/d/harbour-plan";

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
            server::screens::routes::<ingest::Unwired>(),
        ]));
        World {
            running,
            clock,
            next: Cell::new(0),
        }
    }

    /// One message, as an import leaves it.
    fn message(&self, from: &str, to: &[&str], subject: &str, more: &[(&str, Field)]) {
        self.message_on(20, from, to, subject, more);
    }

    /// The same, on a day of the month.
    fn message_on(&self, day: u8, from: &str, to: &[&str], subject: &str, more: &[(&str, Field)]) {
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
        let at = format!("2026-11-{day}T10:{:02}:00Z", self.next.get());
        self.record_at(&at, "message", fields);
    }

    /// One chat message, which names who wrote it and no one else.
    fn chat(&self, from: &str, channel: &str, thread: &str, body: &str) {
        let text = |s: &str| Field::Text(s.to_owned());
        let fields = vec![
            ("sender_id", text(&address(from))),
            ("is_from_self", Field::Bool(false)),
            ("channel_id", text(channel)),
            ("thread_id", text(thread)),
            ("body_text", text(body)),
            ("source", text("chat")),
        ];
        self.record("message", fields);
    }

    /// One record. Each is a minute after the last.
    fn record(&self, kind: &str, fields: Vec<(&str, Field)>) {
        let at = format!("2026-11-20T10:{:02}:00Z", self.next.get());
        self.record_at(&at, kind, fields);
    }

    fn record_at(&self, at: &str, kind: &str, fields: Vec<(&str, Field)>) {
        let n = self.next.get();
        self.next.set(n + 1);
        let mut e = Event::draft(
            kind,
            t(at),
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
        self.screen("world")
    }

    fn screen(&self, name: &str) -> Value {
        let (code, v) = self.send("GET", &format!("/view/{name}"), &Value::Null);
        assert_eq!(code, 200, "{v}");
        let schema = fs::read_to_string(repo(&format!("web/schema/{name}.schema.json"))).unwrap();
        let schema: Value = serde_json::from_str(&schema).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        if let Some(e) = validator.iter_errors(&v).next() {
            panic!("{e} at {} in {v}", e.instance_path())
        }
        v["panels"].clone()
    }

    /// What the map shows around one entity.
    fn screen_of(&self, id: &str) -> Value {
        let (code, v) = self.send("GET", &format!("/view/entity/{id}"), &Value::Null);
        assert_eq!(code, 200, "{v}");
        v
    }

    fn leads(&self) -> Value {
        self.view()["found"]["data"]["leads"].clone()
    }

    /// How many of each kind there are, in the order of [`KINDS`].
    fn totals(&self) -> [u64; 4] {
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

/// The same invitation five times is one thing, and a mail to a crowd is none.
#[test]
fn a_notice_sent_again_or_to_a_crowd_is_no_missing_link() {
    let w = World::new("leads-notices", &["maya", "pia", "dan"]);
    let words = "Hello all, this is our weekly look at the tide boards.";
    let body = [("body_text", Field::Text(words.into()))];
    for _ in 0..5 {
        w.message("maya", &["sam", "pia"], "Tide boards", &body);
    }
    let crew: Vec<String> = (0..12).map(|n| format!("crew-{n}")).collect();
    let all: Vec<&str> = ["pia"]
        .into_iter()
        .chain(crew.iter().map(String::as_str))
        .collect();
    for n in 1..=5 {
        w.message("dan", &all, &format!("Bulletin {n}"), &[]);
    }
    assert_eq!(rows(&w.leads()["missing_link"]), &Vec::<Value>::new());
    for n in 1..=2 {
        w.message("maya", &["sam", "pia"], &format!("Note {n}"), &[]);
    }
    let leads = w.leads();
    let lead = &rows(&leads["missing_link"])[0];
    assert_eq!(
        (ends(lead), &lead["count"]),
        (vec!["maya", "pia"], &json!(3))
    );
    w.running.stop();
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
    assert_eq!(w.totals(), [1, 0, 0, 0], "{}", w.leads());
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
    assert_eq!((w.totals(), confirmed()), ([0, 0, 0, 0], 0));
    w.act(json!({"action":"ignore","id":draft}));
    assert_eq!(rows(&w.leads()["missing_link"])[0]["id"], lead["id"]);

    w.link("pia", "maya");
    assert_eq!((w.totals(), confirmed()), ([0, 0, 0, 0], 1));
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
    for (day, subject) in [
        (18, "Delivery dates"),
        (19, "Re: Delivery dates"),
        (20, "delivery dates"),
    ] {
        w.message_on(day, "maya", &["sam"], subject, &[]);
        w.message_on(day, "maya", &["sam"], "Eli's leave", &[]);
    }
    for (day, subject) in [
        (17, "Depths"),
        (18, "Soundings"),
        (19, "harbour-depths.csv"),
        (20, "Charts"),
    ] {
        w.message_on(day, "maya", &["sam"], subject, &file("harbour-depths.csv"));
    }
    // Answers to one mail on the same day or the next are one exchange, and no thing of its own.
    for day in [19, 20, 20, 20] {
        w.message_on(day, "maya", &["sam"], "Welcome aboard", &[]);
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
        "A file in 4 records. Nothing in World matches it."
    );
    assert_eq!(
        rows(new)[1]["why"],
        "The subject of 3 records. Nothing in World matches it."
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

    // Three meetings on three days, all read today. When people meet is no work of its own,
    // whether it is over, ahead or called off.
    for day in ["24", "25", "26"] {
        for (title, month, status) in [
            ("Rope audit", "2026-11", "confirmed"),
            ("Boat day", "2026-12", "confirmed"),
            ("Ferry drill", "2026-11", "cancelled"),
        ] {
            let text = |s: String| Field::Text(s);
            let fields = vec![
                ("title", text(title.into())),
                ("sender_id", text(address("maya"))),
                ("attendees", text(json!([address("eli")]).to_string())),
                ("start", text(format!("{month}-{day}T10:00:00Z"))),
                ("status", text(status.into())),
                ("source", text("calendar".into())),
            ];
            w.record_at("2026-12-01T08:00:00Z", "event", fields);
        }
    }
    assert_eq!(names(&w.leads()["not_in_world"]), ["harbour-depths.csv"]);
}

/// Issue 332. A sender is suggested from the second message on. When that leaves no one to
/// suggest, both screens give the reason, and World lists the senders for you to pick from.
#[test]
fn senders_who_each_wrote_once_are_listed_with_the_reason_until_one_writes_again() {
    let w = World::new("leads-once", &[]);
    for (who, subject) in [("maya", "Berth"), ("dan", "Crane"), ("noor", "Tide")] {
        w.message(who, &["sam"], subject, &[]);
    }
    w.message("sam", &["eli"], "Keys", &[]);
    let list = Field::Text("List-Id".into());
    let sent = [("automated", Field::Bool(true)), ("automated_by", list)];
    w.message("robot", &["sam"], "Digest", &sent);

    let once = || w.view()["found"]["data"]["once"].clone();
    let who = |once: &Value| -> Vec<String> {
        let rows = rows(once).iter();
        rows.map(|r| r["identifier"].as_str().unwrap().to_owned())
            .collect()
    };
    let sources = || w.screen("sources")["sources"]["data"].clone();
    let said = || sources()["once"].clone();
    let people = || w.view()["graph"]["data"]["nodes"].as_array().unwrap().len();
    let listed = once();
    assert_eq!(listed["why"], "Each sender wrote once");
    assert_eq!(who(&listed), ["dan", "maya", "noor"].map(address));
    assert_eq!(said(), "Each sender wrote once", "Sources gives the same");
    let maya = &rows(&listed)[1];
    assert_eq!(maya["detail"], "1 message");
    assert_eq!(w.behind(maya), (1, vec!["Berth".to_owned()]));
    assert_eq!(w.view()["found"]["data"]["items"], json!([]));
    assert_eq!(people(), 0, "nothing is added without a yes");

    // The rest stay after the first pick.
    w.act(json!({"action":"confirm","id":maya["id"]}));
    w.act(json!({"action":"ignore","id":rows(&listed)[0]["id"]}));
    assert_eq!((people(), who(&once())), (1, vec![address("noor")]));
    // The count of the day Maya was added would be wrong with the next message.
    let maya = w.view()["graph"]["data"]["nodes"][0]["id"].clone();
    let card = format!("/view/entity/{}", maya.as_str().unwrap());
    assert_eq!(w.send("GET", &card, &Value::Null).1["summary"], "Card v0");

    w.message("noor", &["sam"], "Tide again", &[]);
    assert_eq!((once(), said()), (Value::Null, Value::Null));
    let found = w.view()["found"]["data"]["items"].clone();
    assert_eq!(found[0]["identifier"], address("noor"), "{found}");
    assert_eq!(found[0]["detail"], "2 messages");
    // Sources offers the review for as long as there is someone to review.
    assert_eq!(sources()["people"], 1);
    w.act(json!({"action":"confirm","id":found[0]["id"]}));
    assert_eq!((people(), &sources()["people"]), (2, &json!(0)));
}

/// Point 4.
#[test]
fn an_entity_that_much_rests_on_and_nothing_is_said_of_is_a_lead() {
    let w = World::new("leads-rest", &["noor", "maya", "pia", "dan"]);
    w.message("noor", &["sam"], "Lighthouse", &[]);
    w.link("maya", "noor");
    w.link("pia", "noor");
    assert_eq!(w.totals(), [0, 0, 0, 0], "two links are too few");
    w.link("dan", "noor");
    let leads = w.leads();
    let lead = &rows(&leads["much_depends"])[0];
    assert_eq!(w.totals(), [0, 0, 1, 0], "{leads}");
    assert_eq!(ends(lead), ["noor"]);
    assert_eq!(lead["count"], 3);
    assert_eq!(lead["why"], "3 links point here. No statement added yet.");
    assert_eq!(w.behind(lead), (1, vec!["Lighthouse".to_owned()]));

    let said = json!({"action":"observe","entity":"noor","when":"asked about the lighthouse",
        "then":"replies within two days"});
    w.act(said);
    assert_eq!(w.totals(), [0, 0, 0, 0], "a new statement settles it");
    w.clock.set(t("2027-02-28T09:00:00Z"));
    assert_eq!(w.totals(), [0, 0, 0, 0], "89 days on it still does");
    w.clock.set(t("2027-03-01T09:00:00Z"));
    let leads = w.leads();
    let lead = &rows(&leads["much_depends"])[0];
    assert_eq!(lead["why"], "3 links point here.");
    let said = lead["said"].as_str().unwrap();
    assert!(said.starts_with("2026-12-01T"), "a time, not words: {said}");
}

/// Point 6. More of the same records do not bring a lead back.
#[test]
fn a_lead_you_ignored_stays_ignored() {
    let w = World::new("leads-ignore", &["maya", "pia", "noor", "dan", "rowan"]);
    let shared = |day| w.message_on(day, "maya", &["sam", "pia"], "Regatta", &[]);
    (18..21).for_each(shared);
    for id in ["dan", "rowan", "pia"] {
        w.link(id, "noor");
    }
    let apart = || {
        w.chat("dan", "C-tide", "one", "An invented line.");
        w.chat("rowan", "C-tide", "two", "An invented line.");
    };
    apart();
    assert_eq!(w.totals(), [1, 1, 1, 1], "{}", w.leads());
    let leads = w.leads();
    for (n, kind) in KINDS.into_iter().enumerate() {
        let id = &rows(&leads[kind])[0]["id"];
        w.act(json!({"action":"ignore","id":id}));
        let left = KINDS.map(|k| u64::from(KINDS.iter().position(|x| *x == k) > Some(n)));
        assert_eq!(w.totals(), left, "ignoring one leaves the others");
    }
    shared(17);
    apart();
    w.link("maya", "noor");
    assert_eq!(w.totals(), [0, 0, 0, 0]);
    let (code, all) = w.send("POST", "/map/leads", &json!({}));
    assert_eq!((code, &all["matched"]), (200, &json!(0)), "{all}");
    let none = json!({"action":"ignore","id":"no-such-lead"});
    let (code, v) = w.send("POST", "/intake", &none);
    assert_eq!(code, 400, "{v}");
}

/// Points 3 and 6. One address can be who wrote and what the records are about.
#[test]
fn a_name_world_already_offers_or_you_ignored_is_not_a_subject_too() {
    // `Cedar` writes to you. You write to `crew`, which never answers.
    for (from, to, named) in [("cedar", "sam", "items"), ("sam", "crew", "held")] {
        let who = if from == "sam" { to } else { from };
        let w = World::new(&format!("leads-name-{who}"), &[]);
        let add = || w.message(from, &[to], &address(who), &[]);
        (0..3).for_each(|_| add());
        let view = w.view();
        let found = &view["found"]["data"];
        assert_eq!(found[named][0]["identifier"], address(who), "{found}");
        assert_eq!(w.totals(), [0, 0, 0, 0], "{who} is listed once: {found}");
        let (_, all) = w.send("POST", "/map/leads", &json!({}));
        assert_eq!(all["matched"], 1, "{all}");

        w.act(json!({"action":"ignore","id":found[named][0]["id"]}));
        add();
        assert_eq!(w.totals(), [0, 0, 0, 0], "{who} stays ignored");
        let (_, all) = w.send("POST", "/map/leads", &json!({}));
        assert_eq!(all["matched"], 0, "{all}");
    }
}

/// Points 3 and 5. A draft keeps every source behind its lead, not only those of the newest
/// records on the screen.
#[test]
fn a_draft_from_a_lead_keeps_the_sources_of_all_its_records() {
    let w = World::new("leads-sources", &["maya", "pia"]);
    for (day, source) in (15..21).zip(["private", "mail", "mail", "mail", "mail", "mail"]) {
        let from = [("source", Field::Text(source.into()))];
        w.message_on(day, "maya", &["sam", "pia"], "Harbour plans", &from);
    }
    let leads = w.leads();
    let thing = json!({"mode":"thing","name":"Harbour plans","kind":"topic",
        "sentence":"A survey.","answers":["Review","Weather","When will it finish?","mail"]});
    let link = json!({"mode":"link","name":"works with","kind":"","sentence":"They work together.",
        "answers":["up","strong"],"from":"maya","to":"pia"});
    for (kind, input) in [("not_in_world", thing), ("missing_link", link)] {
        let lead = &rows(&leads[kind])[0]["id"];
        let draft = json!({"action":"draft","input":input,"lead":lead});
        let saved = w.act(draft.clone());
        assert_eq!(saved["sources"], json!(["mail", "private"]), "{kind}");
        let edit = json!({"action":"draft","input":input,"replace":saved["id"]});
        assert_eq!(
            w.act(edit)["sources"],
            saved["sources"],
            "an edit drops none"
        );
        let (code, v) = w.send("POST", "/intake", &draft);
        assert_eq!(code, 400, "a lead a draft covers starts no other: {v}");
    }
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

/// Issue 187, points 3 and 5.
#[test]
fn two_people_on_one_document_who_never_write_to_each_other_should_talk() {
    let w = World::new("leads-talk", &["ann", "cal", "maya"]);
    w.chat("ann", "C-harbour", "one", &format!("My notes: {DOC}."));
    w.chat(
        "cal",
        "C-billing",
        "two",
        &format!("The dates in {DOC} moved"),
    );
    w.message("maya", &["sam"], "Lunch", &[]);
    assert_eq!(w.totals(), [0, 0, 0, 1], "{}", w.leads());
    let leads = w.leads();
    let lead = &rows(&leads["should_talk"])[0];
    assert_eq!(ends(lead), ["ann", "cal"]);
    assert_eq!(lead["count"], 2);
    assert_eq!(
        lead["why"],
        format!("They share the link {DOC} in 2 records. No record between them in 60 days.")
    );
    assert_eq!(w.behind(lead).0, 2);
    assert_eq!(leads["should_talk"]["first"], 3);

    w.message("ann", &["sam", "cal"], "Harbour plan", &[]);
    assert_eq!(w.totals(), [0; 4], "one message between them is enough");
}

/// Issue 187, point 3: what two people share is what each of them wrote.
#[test]
fn people_share_a_subject_a_channel_or_a_file_that_both_wrote_about() {
    let people = [
        "ann", "cal", "dan", "eli", "maya", "pia", "noor", "rowan", "bo",
    ];
    let w = World::new("leads-share", &people);
    let crew = Entity {
        id: "crew".into(),
        kind: "people/team".into(),
        keys: [("email".to_owned(), address("crew"))].into(),
        stated: Default::default(),
    };
    let shared = w.running.shared();
    shared.db().put_entity(&crew, shared.now()).unwrap();
    let file = |name: &str, media: &str| {
        let listed =
            json!([{"name": name, "media_type": media, "raw_ref": format!("blob://{name}")}]);
        [("attachments", Field::Text(listed.to_string()))]
    };
    w.message("ann", &["sam"], "Re: Slipway", &[]);
    w.message("cal", &["sam"], "slipway", &[]);
    // A team is not a person.
    w.message("crew", &["sam"], "Slipway", &[]);
    w.chat("dan", "C-tide", "one", "High water at noon.");
    w.chat("dan", "C-tide", "two", "And again at midnight.");
    w.chat("eli", "C-tide", "three", "The buoy is back.");
    let depths = file("harbour-depths.csv", "text/csv");
    w.message("maya", &["sam"], "Depths", &depths);
    w.message("pia", &["sam"], "Soundings", &depths);

    // None of this shows that Noor and Rowan work on one thing.
    for who in ["noor", "rowan"] {
        let text = |s: &str| Field::Text(s.to_owned());
        // The front page of a site, and a logo, as a signature has them.
        let signed = [("body_text", text("See https://harbour.example.invalid/"))];
        w.message(who, &["sam"], &format!("Signed {who}"), &signed);
        let logo = file("image001.png", "image/png");
        w.message(who, &["sam"], &format!("Logo {who}"), &logo);
        // What you wrote to each, what each was copied on, and what a machine sent.
        w.message("sam", &[who], "Your own words", &[]);
        w.message("bo", &["sam", who], "For information", &[]);
        let machine = [("automated", Field::Bool(true))];
        w.message(who, &["sam"], "Out of office", &machine);
        // A series is what they go to, and not what they work on.
        let series = [("series", text("weekly works"))];
        w.message(who, &["sam"], &format!("Notes {who}"), &series);
        // Their own meeting with you.
        let invited = vec![
            ("title", text("Weekly")),
            ("description", text(DOC)),
            ("organiser", text(&address("sam"))),
            ("attendees", text(&json!([address(who)]).to_string())),
            ("source", text("calendar")),
        ];
        w.record("event", invited);
    }
    let leads = w.leads();
    let said: Vec<_> = rows(&leads["should_talk"])
        .iter()
        .map(|l| (ends(l), l["why"].as_str().unwrap()))
        .collect();
    let quiet = "No record between them in 60 days.";
    assert_eq!(
        said,
        [
            (
                vec!["dan", "eli"],
                &*format!("They share the channel C-tide in 3 records. {quiet}")
            ),
            (
                vec!["ann", "cal"],
                &*format!("They share the subject “Slipway” in 2 records. {quiet}")
            ),
            (
                vec!["maya", "pia"],
                &*format!("They share the file harbour-depths.csv in 2 records. {quiet}")
            ),
        ]
    );

    // One row says all that two people share, most records first.
    w.message("dan", &["sam"], "Moorings", &depths);
    w.message("eli", &["sam"], "Moorings", &depths);
    let leads = w.leads();
    let talk = rows(&leads["should_talk"]).iter();
    let both = talk.clone().find(|l| ends(l) == ["dan", "eli"]).unwrap();
    assert_eq!(
        both["why"],
        format!(
            "They share the channel C-tide, the file harbour-depths.csv and the subject “Moorings” in 5 records. {quiet}"
        )
    );
    assert_eq!((&both["count"], w.behind(both).0), (&json!(5), 5));

    // Once a record says what the channel is called, so does the row.
    let text = |s: &str| Field::Text(s.to_owned());
    let named = vec![
        ("sender_id", text(&address("eli"))),
        ("is_from_self", Field::Bool(false)),
        ("channel_id", text("C-tide")),
        ("channel_name", text("tide-watch")),
        ("thread_id", text("four")),
        ("body_text", text("All clear.")),
        ("source", text("chat")),
    ];
    w.record("message", named);
    let leads = w.leads();
    let talk = rows(&leads["should_talk"]).iter();
    let both = talk.clone().find(|l| ends(l) == ["dan", "eli"]).unwrap();
    let why = both["why"].as_str().unwrap();
    assert!(
        why.starts_with("They share the chat “tide-watch”, the file"),
        "{why}"
    );
}

/// Issue 187, point 3: a link is shared by the people who wrote it. One in your own mail
/// that both quote under a reply, and the help link of a Teams invitation, are not theirs.
#[test]
fn a_link_both_only_quote_or_invite_with_is_not_shared() {
    let w = World::new("leads-quoted", &["ann", "cal", "maya", "pia"]);
    let body = |s: &str| [("body_text", Field::Text(s.to_owned()))];
    let quoted = format!(
        "Thanks.\n\nFrom: Sam Lee <{}>\nSent: Monday, November 23, 2026 9:00 AM\n\
         Subject: Plan\n\nThe plan is at {DOC}.",
        address("sam")
    );
    let invite = "Agenda to follow.\n\n________________________________\n\
                  Microsoft Teams Need help? <https://help.example.invalid/join/teams>\n\
                  Join the meeting now";
    for (n, who) in ["ann", "cal", "maya", "pia"].into_iter().enumerate() {
        let said = if n < 2 { quoted.as_str() } else { invite };
        w.message(who, &["sam"], &format!("Note {who}"), &body(said));
    }
    assert_eq!(rows(&w.leads()["should_talk"]).len(), 0, "{}", w.leads());

    // Written by both, it is.
    for who in ["ann", "cal"] {
        w.message(
            who,
            &["sam"],
            &format!("Plan {who}"),
            &body(&format!("See {DOC}.")),
        );
    }
    let leads = w.leads();
    let talk = rows(&leads["should_talk"]);
    assert_eq!(talk.iter().map(ends).collect::<Vec<_>>(), [["ann", "cal"]]);
}

/// Issue 187, point 3: what counts as a record between two people, and for how long.
#[test]
fn a_record_between_two_people_counts_for_sixty_days() {
    let people = ["ann", "cal", "dan", "eli", "maya", "pia", "noor", "rowan"];
    let w = World::new("leads-between", &people);
    let on = |day: &str, from: &str, to: &[&str], subject: &str| {
        let to: Vec<String> = to.iter().map(|who| address(who)).collect();
        let text = |s: &str| Field::Text(s.to_owned());
        let fields = vec![
            ("sender_id", text(&address(from))),
            ("recipients", text(&json!(to).to_string())),
            ("is_from_self", Field::Bool(false)),
            ("subject", text(subject)),
            ("source", text("mail")),
        ];
        w.record_at(&format!("{day}T10:00:00Z"), "message", fields);
    };
    let pairs = || {
        let leads = w.leads();
        let mut found: Vec<String> = rows(&leads["should_talk"])
            .iter()
            .map(|l| ends(l).join(" "))
            .collect();
        found.sort();
        found
    };
    // It is December 1. A record from October 2 is 60 days old.
    for (a, b, subject) in [("dan", "eli", "Moorings"), ("maya", "pia", "Buoys")] {
        on("2026-11-20", a, &["sam"], subject);
        on("2026-11-20", b, &["sam"], subject);
    }
    on("2026-10-02", "dan", &["sam", "eli"], "Long ago");
    on("2026-10-03", "maya", &["sam", "pia"], "Not so long ago");
    // Noor wrote of it too long ago to share it now.
    on("2026-10-02", "noor", &["sam"], "Lighthouse");
    on("2026-11-20", "rowan", &["sam"], "Lighthouse");
    assert_eq!(pairs(), ["dan eli"]);

    // A chat message names only who wrote it. An answer in the same thread is still one
    // to whoever is in it, and another thread of the channel is not.
    w.chat("ann", "C-tide", "one", "Is the buoy back?");
    w.chat("cal", "C-tide", "two", "High water at noon.");
    assert_eq!(pairs(), ["ann cal", "dan eli"]);
    w.chat("cal", "C-tide", "one", "It is.");
    assert_eq!(pairs(), ["dan eli"]);
    // Some agents hand in every message of a channel under one thread, named like it.
    w.chat("ann", "C-quay", "C-quay", "An invented line.");
    w.chat("maya", "C-quay", "C-quay", "An invented line.");
    assert_eq!(pairs(), ["ann maya", "dan eli"]);

    // A calendar read today has today's date on every meeting. One held in September says
    // nothing of the last sixty days, and one still ahead brings the two together.
    let met = |start: &str| {
        let text = |s: &str| Field::Text(s.to_owned());
        let fields = vec![
            ("title", text("Tide talk")),
            ("sender_id", text(&address("ann"))),
            ("attendees", text(&json!([address("maya")]).to_string())),
            ("start", text(start)),
            ("source", text("calendar")),
        ];
        w.record_at("2026-12-01T08:00:00Z", "event", fields);
    };
    met("2026-09-20T10:00:00Z");
    assert_eq!(pairs(), ["ann maya", "dan eli"]);
    met("2026-12-05T10:00:00Z");
    assert_eq!(pairs(), ["dan eli"]);
}

/// Issue 187: what everyone is on says nothing of two of them.
#[test]
fn a_channel_with_a_crowd_in_it_makes_no_pair() {
    let ids: Vec<String> = (0..13).map(|n| format!("p{n:02}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let w = World::new("leads-crowd", &ids);
    for who in &ids[..12] {
        w.chat(who, "C-all", who, "An invented line.");
    }
    assert_eq!(w.totals()[3], 66);
    w.chat(ids[12], "C-all", "last", "An invented line.");
    assert_eq!(w.totals()[3], 0);
}

/// Adds something nobody can write to, by its name.
fn add_thing(w: &World, name: &str) -> String {
    let input = json!({"mode":"thing","name":name,"kind":"topic","sentence":"Something we do.",
        "answers":["a","b","c","d"]});
    let draft = w.act(json!({"action":"draft","input":input}));
    let done = w.act(json!({"action":"confirm","id":draft["id"]}));
    done["entity"].as_str().unwrap().to_owned()
}

/// The lines of the map, each as "from kind to · how many records".
fn lines(w: &World) -> Vec<String> {
    let view = w.view();
    let links = view["graph"]["data"]["links"].as_array().unwrap().clone();
    let text = |l: &Value, of: &str| l[of].as_str().unwrap().to_owned();
    let line = |l: &Value| {
        let (from, kind, to) = (text(l, "from"), text(l, "kind"), text(l, "to"));
        format!("{from} {kind} {to} · {}", l["records"])
    };
    let mut lines: Vec<String> = links.iter().map(line).collect();
    lines.sort();
    lines
}

/// The screen draws the first few of somebody's links. What they work on comes before the
/// people they write with, however much more those matter.
#[test]
fn a_persons_links_start_with_what_they_work_on() {
    let w = World::new("leads-work-first", &["maya", "pia", "dan"]);
    let map = add_thing(&w, "Harbor Map");
    let report = "• Harbor Map: the north pier is drawn\n• Boats: two of five are dry";
    let said = [("body_text", Field::Text(report.into()))];
    w.message("maya", &["sam"], "Weekly update", &said);
    for subject in ["Boats", "Oars", "Nets"] {
        w.message("maya", &["sam", "pia", "dan"], subject, &[]);
        w.message("pia", &["sam"], subject, &[]);
    }
    let links = |id: &str| {
        let view = w.screen_of(id);
        let links = view["overview"]["links"].as_array().unwrap().clone();
        let id = |l: &Value| l["id"].as_str().unwrap().to_owned();
        links.iter().map(id).collect::<Vec<_>>()
    };
    let nodes = w.view()["graph"]["data"]["nodes"].clone();
    let place = |id: &str| {
        let mut nodes = nodes.as_array().unwrap().iter();
        nodes.find(|n| n["id"] == id).unwrap()["place"].as_u64()
    };
    assert!(place("dan") < place(&map), "{nodes}");
    assert_eq!(links("maya"), [map.as_str(), "pia", "dan"]);
}

/// A report is its author's account of their work. It says nothing of who reads it, however
/// many those are, or of two things it lists.
#[test]
fn a_report_that_names_a_thing_links_its_author_to_it_and_no_reader() {
    let w = World::new("leads-works", &["maya", "pia", "dan"]);
    let (map, gauge) = (add_thing(&w, "Harbor Map"), add_thing(&w, "Atlas"));
    assert_eq!(lines(&w), Vec::<String>::new());
    let crew: Vec<String> = (0..12).map(|n| format!("crew-{n}")).collect();
    let mut to: Vec<&str> = crew.iter().map(String::as_str).collect();
    to.extend(["sam", "pia"]);
    let said = |text: &str| [("body_text", Field::Text(text.into()))];
    let report = "• harbor map: the north pier is drawn\n• Atlas: two of five pages are done";
    w.message("maya", &to, "Weekly update", &said(report));
    // "atlas" in a sentence is a common word, and a map of a harbor is not Harbor Map.
    w.message(
        "dan",
        &["sam"],
        "Shelf",
        &said("I'm working on an atlas and a harbor mapping."),
    );
    let mut works = vec![
        format!("maya Works on {gauge} · 1"),
        format!("maya Works on {map} · 1"),
    ];
    works.sort();
    assert_eq!(lines(&w), works);

    // A message that only says a name joins nothing.
    w.message("dan", &["sam"], "Pier", &said("Is Harbor Map open today?"));
    assert_eq!(lines(&w), works);

    // The report is on its card, and counts for its importance.
    let view = w.view();
    let nodes = view["graph"]["data"]["nodes"].as_array().unwrap().clone();
    let node = nodes.iter().find(|n| n["id"] == map.as_str()).unwrap();
    assert_eq!(node["totals"]["records"], 1, "{node}");
    assert!(node["score"].as_u64().unwrap() > 0, "{node}");

    // Every chat between two people has the same words for a name, so it is no topic.
    w.chat(
        "pia",
        "D0PIA",
        "D0PIA",
        "I'm working on Harbor Map and the pier.",
    );
    works.push(format!("pia Works on {map} · 1"));
    works.sort();
    assert_eq!(lines(&w), works);
    let links = w.view()["graph"]["data"]["links"].clone();
    let mut links = links.as_array().unwrap().iter();
    let hers = links.find(|l| l["from"] == "pia").unwrap();
    assert_eq!(hers["on"], Value::Null, "{hers}");

    // What reports list is no pair to look into, however often she writes one: the map says
    // who works on it, and nothing ties two things on one list, or a reader to either.
    for day in [17, 18, 19] {
        let report = format!("• harbor map: pier {day} is drawn\n• Atlas: page {day} is done");
        w.message_on(
            day,
            "maya",
            &["sam", "pia"],
            "Weekly update",
            &said(&report),
        );
    }
    let leads = w.leads();
    let pair = |row: &Value| [0, 1].map(|n| row["entities"][n]["id"].as_str().unwrap().to_owned());
    let pairs: Vec<[String; 2]> = rows(&leads["missing_link"]).iter().map(pair).collect();
    assert_eq!(
        pairs,
        [["maya", "pia"]],
        "only the two the mails went between"
    );
}

/// What somebody made comes with its author. It is on their card and on that of what it
/// names, with its own address, and a directory's entry says who they are.
#[test]
fn what_somebody_made_is_on_their_card_and_on_the_thing_it_names() {
    let w = World::new("leads-made", &["maya", "dan"]);
    let map = add_thing(&w, "Harbor Map");
    let made = |who: &str, what: &str, title: &str, body: &str, link: &str| {
        let text = |s: &str| Field::Text(s.to_owned());
        let to = json!({"to":[address("maya")],"cc":[]}).to_string();
        w.record(
            "document",
            vec![
                ("title", text(title)),
                ("body_text", text(body)),
                ("what", text(what)),
                ("status", text("merged")),
                ("container", text("tide/harbor-map")),
                ("link", text(link)),
                ("sender_id", text(&address(who))),
                ("sender_name", text("Pia Holm")),
                ("recipients", text(&to)),
                ("is_from_self", Field::Bool(false)),
                ("source", text("workshop")),
            ],
        );
    };
    let link = "https://code.example.invalid/12";
    made(
        "dan",
        "merge request",
        "Draw the pier",
        "For the Harbor Map.",
        link,
    );
    made(
        "pia",
        "page",
        "Harbor Map plan",
        "The pier first.",
        "javascript:alert(1)",
    );
    made(
        "dan",
        "profile",
        "Dan Ortiz",
        "Surveyor\nManager: Ann Reed",
        "",
    );
    let card = |id: &str| {
        let (code, v) = w.send("GET", &format!("/view/entity/{id}"), &Value::Null);
        assert_eq!(code, 200, "{v}");
        v["overview"].clone()
    };
    let titles = |work: &Value| -> Vec<String> {
        let items = work["items"].as_array().unwrap().iter();
        items
            .map(|m| m["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let dan = card("dan");
    assert_eq!(titles(&dan["work"]), ["Draw the pier"], "{}", dan["work"]);
    let item = &dan["work"]["items"][0];
    assert_eq!(
        (
            &item["what"],
            &item["state"],
            &item["container"],
            &item["link"]
        ),
        (
            &json!("Merge request"),
            &json!("merged"),
            &json!("tide/harbor-map"),
            &json!(link)
        )
    );
    assert_eq!(dan["profile"]["text"], "Surveyor\nManager: Ann Reed");

    // Maya was asked to look at both, and made neither.
    let maya = card("maya");
    assert_eq!(
        (&maya["work"], &maya["profile"]),
        (&Value::Null, &Value::Null)
    );

    let map = card(&map);
    assert_eq!(titles(&map["work"]), ["Harbor Map plan", "Draw the pier"]);
    assert_eq!(map["work"]["items"][0]["by"], "Pia Holm");
    assert_eq!(
        map["work"]["items"][0]["link"],
        Value::Null,
        "no script opens"
    );
    assert_eq!(map["work"]["items"][1]["by"], "dan");
}

/// A meeting's title says when people meet, and a report is about what it lists.
#[test]
fn a_meetings_title_and_a_reports_subject_are_nothing_to_add() {
    let w = World::new("leads-noise", &["maya"]);
    add_thing(&w, "Harbor Map");
    let text = |s: &str| Field::Text(s.to_owned());
    for day in [17, 18, 19] {
        w.message_on(day, "maya", &["sam"], "Weekly update", &[]);
        w.message_on(day, "maya", &["sam"], "Rope order", &[]);
        let start = format!("2026-11-{day}T09:00:00Z");
        let fields = vec![
            ("title", text("Maya / Sam 1:1")),
            ("sender_id", text(&address("maya"))),
            ("attendees", text(&json!([address("sam")]).to_string())),
            ("start", text(&start)),
            ("source", text("calendar")),
        ];
        w.record_at(&start, "event", fields);
    }
    let found = w.view()["found"]["data"].clone();
    assert_eq!(names(&found["leads"]["not_in_world"]), ["Rope order"]);
}
