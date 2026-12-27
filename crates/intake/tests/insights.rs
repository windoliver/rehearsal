//! What records add up to, as an agent hands it in: its own words, held to the records
//! behind them. Real logs and the shipped people and work packs. Everybody is invented.
use intake::Intake;
use intake::alike::Choice;
use intake::insights::{Insight, Topic};
use intake::things::{HandIn, PER_RUN, Receipt};
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, Time, Value};
use kernel::schema::{Schema, load_pack};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::Path;
use store::Db;

const DAY: i64 = 86_400;
/// The day each test reads on.
const TODAY: i64 = 100;

/// Who wrote what on which day. The last one is a machine's.
const SAID: &[(&str, i64, &str, &str)] = &[
    (
        "m1",
        90,
        "maya",
        "Send me the raw readings before you pick a bank.",
    ),
    ("m2", 92, "maya", "Where are the raw readings for the weir?"),
    (
        "m3",
        92,
        "maya",
        "No date for the ferry log until the readings match.",
    ),
    (
        "d1",
        91,
        "dan",
        "Maya checks every gauge twice. It slows us down.",
    ),
    (
        "d2",
        93,
        "dan",
        "The ferry log runs on the new gauges since today.",
    ),
    ("d4", 93, "dan", "The new gauges hold up well."),
    ("o1", 94, "orla", "Soup is at noon."),
    ("bot", 95, "maya", "The ferry log build failed."),
];

struct Folder {
    db: Db,
    dir: tempfile::TempDir,
}

impl Folder {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::create(dir.path()).unwrap();
        let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        let people = load_pack(&packs.join("people"), &[]).unwrap();
        let work = load_pack(&packs.join("work"), &[&people]).unwrap();
        let kinds = people.schema.kinds.values();
        for kind in kinds.chain(work.schema.kinds.values()) {
            db.put_kind(kind, Time(1)).unwrap();
        }
        let f = Self { db, dir };
        for (id, day, from, text) in SAID {
            f.say(id, *day, from, text, None);
        }
        for (id, name, kind, email) in [
            ("maya", "Maya", "people/person", Some("maya@example.org")),
            ("dan", "Dan", "people/person", Some("dan@example.org")),
            ("log", "Ferry log", "work/project", None),
        ] {
            f.card(id, name, kind, email);
        }
        f
    }

    fn card(&self, id: &str, name: &str, kind: &str, email: Option<&str>) {
        let keys: BTreeMap<_, _> = email.map(|e| ("email", e)).into_iter().collect();
        let card = json!({"name": name, "entity": {"id": id, "kind": kind, "keys": keys}});
        let card = serde_json::from_value(card).unwrap();
        self.on(TODAY).save_profile(card).unwrap();
    }

    fn say(&self, id: &str, day: i64, from: &str, text: &str, before: Option<&str>) {
        let sender = format!("{from}@example.org");
        let fields = [
            ("source", "chat"),
            ("sender_id", &sender),
            ("body_text", text),
        ];
        let fields = fields.map(|(k, v)| (k.to_owned(), Value::Text(v.to_owned())));
        let mut fields = BTreeMap::from(fields);
        if id == "bot" {
            fields.insert("automated".into(), Value::Bool(true));
        }
        let mut e = Event::draft("message", Time(day * DAY), vec![], fields);
        e.id = record(id).as_str().into();
        e.recorded_at = Time(TODAY * DAY);
        e.content_key = Some(id.into());
        e.supersedes = before.map(|id| record(id).as_str().into());
        self.db
            .append(LogId::Observed, e.recorded_at, &[Row::Event(e)], None)
            .unwrap();
    }

    /// The same, in a chat.
    fn said_in(&self, chat: &str, id: &str, day: i64, from: &str, text: &str) {
        let sender = format!("{from}@example.org");
        let fields = [
            ("source", "chat"),
            ("sender_id", &sender),
            ("body_text", text),
            ("channel_id", chat),
        ];
        let fields = fields.map(|(k, v)| (k.to_owned(), Value::Text(v.to_owned())));
        let mut e = Event::draft("message", Time(day * DAY), vec![], fields.into());
        e.id = record(id).as_str().into();
        e.recorded_at = Time(TODAY * DAY);
        e.content_key = Some(id.into());
        self.db
            .append(LogId::Observed, e.recorded_at, &[Row::Event(e)], None)
            .unwrap();
    }

    fn on(&self, day: i64) -> Intake<'_> {
        Intake::open(&self.db, Schema::default(), Time(day * DAY)).unwrap()
    }

    fn hand_in(&self, insights: &[Json]) -> anyhow::Result<Receipt> {
        let handed: HandIn = serde_json::from_value(json!({ "insights": insights }))?;
        self.on(TODAY).hand_in(handed)
    }

    fn standing(&self, day: i64) -> Vec<(String, Insight)> {
        let i = self.on(day);
        i.insights(&i.records().unwrap()).unwrap()
    }

    /// What stands today, as `about · says`.
    fn told(&self) -> Vec<String> {
        let all = self.standing(TODAY).into_iter();
        all.map(|(_, i)| format!("{} · {}", i.about, i.says))
            .collect()
    }

    fn kept(&self) -> String {
        let bytes: Vec<String> = self
            .db
            .read_sql(|c| {
                c.prepare("SELECT body FROM intake_insights")?
                    .query_map([], |r| r.get(0))?
                    .collect()
            })
            .unwrap();
        bytes.join("\n")
    }
}

const STYLE: &str = "Asks for the evidence before discussing a choice.";

/// The ID of a record. A real one is long, and erasing looks for no short ones in text.
fn record(id: &str) -> String {
    format!("record-{id}")
}

fn cite(id: &str, excerpt: &str) -> Json {
    json!({"record": record(id), "excerpt": excerpt})
}

/// How Maya works, from two of her messages on two days.
fn style() -> Json {
    json!({"about": "Maya", "topic": "style", "says": STYLE, "short": "evidence before opinion",
        "records": [cite("m1", "Send me the raw readings"), cite("m2", "Where are the raw readings")]})
}

/// How Dan and Maya relate, from a message of each.
fn between() -> Json {
    json!({"about": "Dan", "topic": "between", "with": "Maya",
        "says": "Dan moves the ferry log on while Maya still holds its date back.",
        "short": "waits for the checks of",
        "records": [cite("d2", "runs on the new gauges"), cite("m3", "No date for the ferry log")]})
}

fn with(mut v: Json, path: &str, to: Json) -> Json {
    *v.pointer_mut(path).unwrap() = to;
    v
}

#[test]
fn what_records_add_up_to_stands_with_its_records_and_a_new_one_takes_its_place() {
    let f = Folder::new();
    let done = f.hand_in(&[style(), between()]).unwrap();
    assert_eq!(done.insights, ["maya · style", "dan · between maya"]);
    let now = f.standing(TODAY);
    let (_, how) = now.iter().find(|(_, i)| i.topic == Topic::Style).unwrap();
    assert_eq!((&*how.about, &*how.says), ("maya", STYLE));
    assert_eq!(how.at, Time(92 * DAY), "dated by its newest record");
    let behind: Vec<_> = how.records.iter().map(|c| &*c.record).collect();
    assert_eq!(behind, ["record-m1", "record-m2"]);

    // A card has one line on each topic, however often an agent reads. The same goes for two
    // people, whichever of them it names first.
    let better = with(
        style(),
        "/says",
        json!("Wants the raw data first, then decides fast."),
    );
    let mut turned = between();
    turned["about"] = json!("Maya");
    turned["with"] = json!("Dan");
    turned["says"] = json!("Maya clears what Dan has already put to use.");
    f.hand_in(&[better, turned]).unwrap();
    let mut told = f.told();
    told.sort();
    assert_eq!(
        told,
        [
            "maya · Maya clears what Dan has already put to use.",
            "maya · Wants the raw data first, then decides fast.",
        ]
    );
}

#[test]
fn one_that_its_records_do_not_carry_refuses_the_whole_hand_in() {
    let f = Folder::new();
    let gossip = [
        cite("m1", "raw readings"),
        cite("d1", "checks every gauge twice"),
    ];
    let one_day = [
        cite("m2", "raw readings"),
        cite("m3", "until the readings match"),
    ];
    let soup = [cite("m1", "raw readings"), cite("o1", "Soup")];
    let mut nobody = between();
    nobody.as_object_mut().unwrap().remove("with");
    for (why, wrong) in [
        (
            "two or more records",
            with(style(), "/records/1", cite("m1", "before you pick")),
        ),
        (
            "not in record record-m2",
            with(style(), "/records/1", cite("m2", "I trust nobody")),
        ),
        (
            "a machine sent it",
            with(style(), "/records/1", cite("bot", "build failed")),
        ),
        ("not theirs", with(style(), "/records", json!(gossip))),
        (
            "One day does not show",
            with(style(), "/records", json!(one_day)),
        ),
        (
            "not by, to or about",
            with(
                with(style(), "/topic", json!("role")),
                "/records",
                json!(soup),
            ),
        ),
        (
            "No record you cite is by, to or about Maya",
            with(
                between(),
                "/records",
                json!([cite("d2", "ferry log"), cite("d4", "hold up well")]),
            ),
        ),
        (
            "word for word",
            with(
                style(),
                "/says",
                json!("Send me the raw readings before you pick a bank"),
            ),
        ),
        (
            "not a list",
            with(style(), "/says", json!("• Raw readings\n• The weir")),
        ),
        (
            "not a list",
            with(style(), "/says", json!("a ".repeat(130))),
        ),
        (
            "short form",
            with(
                style(),
                "/short",
                json!("evidence before any opinion, on every single day"),
            ),
        ),
        (
            "is not a topic for Maya",
            with(style(), "/topic", json!("risk")),
        ),
        (
            "is not a topic for Ferry log",
            with(style(), "/about", json!("Ferry log")),
        ),
        ("is not in World", with(style(), "/about", json!("Orla"))),
        ("Give `with`", nobody),
        ("relate to itself", with(between(), "/with", json!("dan"))),
    ] {
        // A right one beside it is not kept either.
        let e = f.hand_in(&[between(), wrong]).unwrap_err();
        assert!(format!("{e:#}").contains(why), "{why}: {e:#}");
        assert_eq!(f.kept(), "", "{why}");
    }
    assert!(f.hand_in(&vec![style(); PER_RUN + 1]).is_err());
}

#[test]
fn a_reply_counts_for_the_project_its_chat_is_about_and_never_for_a_person() {
    let f = Folder::new();
    f.said_in("dock", "c1", 94, "orla", "Is the ferry log done?");
    f.said_in("dock", "c2", 95, "orla", "Half of it. June is missing.");
    f.said_in("yard", "c3", 95, "orla", "Half of it is painted.");
    let state = |second: Json| {
        json!({"about": "Ferry log", "topic": "state", "short": "half done",
            "says": "Copied for the first months. June still has to come.",
            "records": [cite("c1", "Is the ferry log done?"), second]})
    };
    f.hand_in(&[state(cite("c2", "June is missing"))]).unwrap();
    assert_eq!(f.told().len(), 1);
    // Another chat says nothing of it.
    let e = f.hand_in(&[state(cite("c3", "Half of it"))]).unwrap_err();
    assert!(format!("{e:#}").contains("same chat or thread"), "{e:#}");
    // A person is not what a chat is about, so each record has to be theirs, to them or name them.
    f.said_in("dock", "c4", 96, "dan", "I copy June tomorrow.");
    let dan = json!({"about": "Dan", "topic": "focus", "short": "June first",
        "says": "Wants June in the log before anything else.",
        "records": [cite("c4", "I copy June"), cite("c2", "June is missing")]});
    let e = f.hand_in(&[dan]).unwrap_err();
    assert!(
        format!("{e:#}").contains("not by, to or about Dan"),
        "{e:#}"
    );
}

#[test]
fn words_you_took_back_are_not_taken_again_and_others_are() {
    let f = Folder::new();
    f.hand_in(&[style()]).unwrap();
    let id = f.standing(TODAY)[0].0.clone();
    f.on(TODAY).ignore(&id).unwrap();
    assert_eq!((f.told(), f.kept()), (vec![], String::new()));
    let again = f.hand_in(&[style()]).unwrap();
    assert_eq!((again.insights.len(), again.skipped.len()), (0, 1));
    assert_eq!(f.told(), Vec::<String>::new());
    let other = with(style(), "/says", json!("Goes over every number again."));
    f.hand_in(&[other]).unwrap();
    assert_eq!(f.told(), ["maya · Goes over every number again."]);
}

#[test]
fn it_goes_when_a_record_behind_it_changes_or_is_erased_and_when_it_is_old() {
    let f = Folder::new();
    let focus = json!({"about": "Maya", "topic": "focus", "short": "one set of readings",
        "says": "Gets every bank onto one set of numbers so the log can have a date.",
        "records": [cite("m1", "raw readings"), cite("m3", "No date for the ferry log")]});
    f.hand_in(&[style(), focus, between()]).unwrap();
    assert_eq!(f.told().len(), 3);
    // What somebody is after now is news. How they work holds for longer.
    let later = f.standing(92 + 46);
    let topics: Vec<_> = later.iter().map(|(_, i)| i.topic).collect();
    assert_eq!(topics, [Topic::Between, Topic::Style]);
    assert!(f.standing(93 + 181).is_empty());

    f.say("m2b", 96, "maya", "Never mind.", Some("m2"));
    assert!(!f.told().iter().any(|t| t.contains(STYLE)));
    let gone = privacy::erase::Subject::Records([record("m3").as_str().into()].into());
    privacy::erase::erase(&f.db, &gone, Time(TODAY * DAY)).unwrap();
    assert_eq!(f.told(), Vec::<String>::new());
    assert!(!f.kept().contains("holds its date back"), "{}", f.kept());
}

/// Dan's own message names Maya, and stays. What was concluded of her from it does not.
#[test]
fn erasing_somebody_takes_what_was_concluded_of_them_from_the_words_of_others() {
    let f = Folder::new();
    let role = json!({"about": "Maya", "topic": "role", "short": "clears every gauge",
        "says": "Nothing on the river is used before Maya has cleared it.",
        "records": [cite("d1", "checks every gauge twice"), cite("d5", "until Maya says so")]});
    f.say(
        "d5",
        94,
        "dan",
        "We hold the pump until Maya says so.",
        None,
    );
    // One is about her, and one about Dan with her at its other end.
    let waits = json!({"about": "Dan", "topic": "between", "with": "Maya", "short": "waits for",
        "says": "Starts nothing on the river before she agrees.",
        "records": [cite("d1", "checks every gauge twice"), cite("d5", "until Maya says so")]});
    f.hand_in(&[role, waits]).unwrap();
    assert_eq!(f.told().len(), 2);
    let maya = privacy::erase::Subject::Person(["maya".into()].into());
    privacy::erase::erase(&f.db, &maya, Time(TODAY * DAY)).unwrap();
    assert_eq!(f.kept(), "");
}

#[test]
fn two_cards_that_are_one_have_one_line_and_none_about_each_other() {
    let f = Folder::new();
    // Two cards with names this close come from files written by hand: adding one asks first.
    let file = "name: Ferry log files\nentity:\n  id: log-files\n  kind: work/project\n";
    std::fs::write(f.dir.path().join("kinds/log-files.yaml"), file).unwrap();
    let state = |about: &str, says: &str, records: [Json; 2]| {
        json!({"about": about, "topic": "state", "says": says, "short": "waits for a date",
            "records": records})
    };
    let mut own = between();
    own["about"] = json!("Ferry log files");
    own["with"] = json!("Ferry log");
    own["records"] = json!([cite("d2", "ferry log runs"), cite("m3", "ferry log")]);
    // Nothing names the files as such, so the one card carries what is said of both.
    let why = f.hand_in(&[own.clone()]).unwrap_err().to_string();
    assert!(why.contains("about Ferry log files"), "{why}");
    f.say(
        "d3",
        94,
        "dan",
        "The ferry log files are on the shelf.",
        None,
    );
    f.say(
        "d6",
        95,
        "dan",
        "Nobody reads the ferry log files yet.",
        None,
    );
    own["records"][0] = cite("d3", "ferry log files");
    let older = state(
        "Ferry log",
        "It runs but has no date.",
        [cite("d2", "ferry log runs"), cite("m3", "No date")],
    );
    let newer = state(
        "Ferry log files",
        "It is complete and waits.",
        [cite("d3", "on the shelf"), cite("d6", "Nobody reads")],
    );
    f.hand_in(&[own, older, newer]).unwrap();
    assert_eq!(f.told().len(), 3);

    let mut i = f.on(TODAY);
    let pairs = i.alike(&[]).unwrap();
    assert_eq!(pairs.len(), 1);
    i.settle(&pairs[0].id, Choice::Same).unwrap();
    let left = i
        .profiles
        .keys()
        .find(|id| i.merged.values().any(|m| m == *id));
    let left = left.unwrap().clone();
    let told = f.standing(TODAY);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(
        (&told[0].1.about, &*told[0].1.says),
        (&left, "It is complete and waits.")
    );
    // It can still be taken back under the ID it is shown with.
    f.on(TODAY).ignore(&told[0].0).unwrap();
    assert!(!f.told().iter().any(|t| t.contains("complete")));
}
