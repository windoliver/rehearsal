//! Issue 337 over real HTTP. A whole guide goes in as saved and every section is read; the
//! points you accepted are looked up wherever an answer is given, and cited with their
//! section; and two guides, or a guide and what is known about a person, that disagree are
//! shown together. The guides and the people are invented. Drafts replay a stored reply:
//! no test reaches a model.

mod support;

#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;
#[path = "../../advisor/tests/rehearse_support/mod.rs"]
mod rehearse_support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use advisor::rehearse::{Voice, Wire};
use advisor::situations::Advisor;
use fidelity_support::t0;
use gateway::{Endpoint, Gateway, Port, Registry};
use kernel::api::{Call, LogId, ModelError, ModelPort, Reply, Row, Store};
use kernel::nouns::{EntityId, Event, Span, Time, Value as Field};
use memory::{Claim, Memory};
use rehearse_support::{HOSTED, LOCAL, served};
use schedule::{Clock, ManualClock};
use serde_json::{Value, json};
use server::ServerFile;
use store::Db;
use support::{get, options, send_json, start};

/// The prompts first drafts were written with, by the folder they were for.
static PROMPTS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Writes one stored draft, and says it followed the first point it was given.
struct Drafts(String);

impl ModelPort for Drafts {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        PROMPTS
            .lock()
            .unwrap()
            .push((self.0.clone(), call.prompt.clone()));
        let mut reply = json!({"draft": "Could you send the dates by Friday?", "assumed": []});
        if call.prompt.contains("Guidance 1: ") {
            reply["used"] = json!([1, 9]);
        }
        Ok(Reply {
            text: reply.to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

/// Says that this record goes against the one thing held about Maya.
struct Contradicts(String);

impl ModelPort for Contradicts {
    fn call(&self, _: &Call) -> Result<Reply, ModelError> {
        let reply = json!({"candidates": [{
            "about": "maya", "situation": "a date slips", "behaviour": "asks for no new date",
            "evidence": [self.0], "op": "close", "target": "n1",
        }]});
        Ok(Reply {
            text: reply.to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

struct Stored;

impl Wire for Stored {
    fn voice(_: &Db) -> Option<Box<dyn Voice + '_>> {
        None
    }
    fn writer(db: &Db) -> Option<Gateway> {
        let mut registry = Registry::default();
        advisor::rehearse::register(&mut registry).unwrap();
        let port = Drafts(db.root().display().to_string());
        let endpoints: BTreeMap<String, Arc<dyn Endpoint>> =
            [("main".to_owned(), Arc::new(Port(port)) as Arc<dyn Endpoint>)].into();
        let db = Arc::new(Db::open(db.root()).unwrap());
        Some(
            Gateway::with_endpoints(db, fidelity_support::settings(), registry, endpoints).unwrap(),
        )
    }
}

/// A folder with the people pack and its people, served with every door that gives advice.
struct Folder {
    db: Db,
    clock: Arc<ManualClock>,
    running: server::Running,
}

impl Folder {
    fn new(name: &str, settings: &str) -> Folder {
        let root = served(name, settings);
        let clock = Arc::new(ManualClock::new(t0().plus(Span(3_600))));
        let running = start(options(&root, &clock).routes(vec![
            server::core_routes(),
            server::rehearse::routes::<ingest::Unwired, Stored>(),
            server::decision::routes::<Stored>(),
        ]));
        Folder {
            db: Db::open(&root).unwrap(),
            clock,
            running,
        }
    }

    fn file(&self) -> &ServerFile {
        self.running.info()
    }

    fn post(&self, path: &str, body: Value) -> Value {
        let (code, reply) = send_json(self.file(), "POST", path, &body);
        assert_eq!(code, 200, "{path} {body}: {reply}");
        reply
    }

    fn read(&self, path: &str) -> Value {
        let (code, body) = get(self.file(), path);
        assert_eq!(code, 200, "{path}: {body}");
        serde_json::from_str(&body).unwrap()
    }

    /// Draft a guide of one point and accept it where `tie` says. Its id.
    fn point(&self, guide: &str, text: &str, tie: Value) -> String {
        let draft = self.post(
            "/methods",
            json!({"name": guide, "origin": "given", "text": text}),
        );
        let id = draft["first"].as_str().unwrap().to_owned();
        self.post(
            &format!("/methods/{id}"),
            json!({"accept": true, "tie": tie}),
        );
        id
    }

    /// A decision in your own words about one person.
    fn decision(&self, text: &str, about: &str) -> String {
        let world = server::wire::world(&self.db).unwrap();
        Advisor::new(&self.db, &world, Vec::new())
            .unwrap()
            .describe(text, Some(&EntityId::new(about)), self.clock.now())
            .unwrap()
            .id
    }

    fn compare(&self, id: &str) -> Value {
        self.read(&format!("/view/compare/{id}"))
    }

    /// A message from someone, on the day `ago` days back at this hour on this machine.
    fn message(&self, from: &str, ago: i64, hour: i8) {
        let day = jiff::Timestamp::from_second(self.clock.now().0)
            .unwrap()
            .to_zoned(jiff::tz::TimeZone::system())
            .date()
            .checked_sub(jiff::Span::new().days(ago))
            .unwrap();
        let at = day
            .at(hour, 0, 0, 0)
            .to_zoned(jiff::tz::TimeZone::system())
            .unwrap();
        let at = Time(at.timestamp().as_second());
        let fields = [
            ("sender_id", Field::Text(from.to_owned())),
            ("body_text", Field::Text("Thanks, that works.".to_owned())),
            ("is_from_self", Field::Bool(false)),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .into();
        let mut e = Event::draft("message", at, vec![], fields);
        e.id = format!("{from}-{ago}-{hour}").as_str().into();
        e.recorded_at = at;
        self.db
            .append(LogId::Observed, at, &[Row::Event(e)], None)
            .unwrap();
    }

    /// The prompts drafts in this folder were written with.
    fn prompts(&self) -> Vec<String> {
        let root = self.db.root().display().to_string();
        let all = PROMPTS.lock().unwrap();
        all.iter()
            .filter(|(at, _)| *at == root)
            .map(|(_, prompt)| prompt.clone())
            .collect()
    }
}

fn person(id: &str) -> Value {
    json!({"type": "person", "id": id})
}

fn everyone() -> Value {
    json!({"type": "kind", "id": "people/person"})
}

fn ids(points: &Value) -> Vec<&str> {
    let points = points.as_array().map_or(&[][..], Vec::as_slice);
    points.iter().map(|p| p["id"].as_str().unwrap()).collect()
}

/// The guides cited on each side of a conflict.
fn cited(conflict: &Value) -> Vec<(&str, Vec<&str>)> {
    let sides = conflict["sides"].as_array().unwrap();
    sides
        .iter()
        .map(|side| {
            let voices = side["voices"].as_array().unwrap();
            let guides = voices.iter().filter_map(|v| v["guide"]["id"].as_str());
            (side["way"].as_str().unwrap(), guides.collect())
        })
        .collect()
}

// Sentences 1 and 3 of the issue: a guide with drawings goes in as saved, every section
// gives points, and what a cap leaves out is named and can be drafted.
#[test]
fn a_3_mb_guide_with_drawings_gives_points_from_every_section_to_the_last() {
    let f = Folder::new("guide-large", HOSTED);
    const CHAPTERS: usize = 12;
    const SECTIONS: usize = 5;
    let drawing = format!(
        r#"<svg viewBox="0 0 9 9"><path d="{}"/></svg>"#,
        "M0 0L9 9".repeat(6_600)
    );
    let mut page = String::from("<html><head><style>p{margin:0}</style></head><body>");
    for c in 1..=CHAPTERS {
        page.push_str(&format!("<h1>Chapter {c}</h1>"));
        for s in 1..=SECTIONS {
            page.push_str(&format!("<h2>Section {c}.{s}</h2>{drawing}"));
            for n in 1..=5 {
                page.push_str(&format!(
                    "<p>Claim: Habit {c}-{s}-{n} makes a reply more likely.</p>"
                ));
            }
        }
    }
    page.push_str("</body></html>");
    assert!(page.len() > 3_000_000, "{}", page.len());

    f.post(
        "/methods",
        json!({"name": "Long guide", "origin": "given", "text": page}),
    );
    let seen = |view: &Value| -> BTreeMap<String, usize> {
        let mut by = BTreeMap::new();
        for s in view["statements"].as_array().unwrap() {
            *by.entry(s["section"].as_str().unwrap().to_owned())
                .or_default() += 1;
        }
        by
    };
    let view = f.read("/methods");
    let drafted = seen(&view);
    assert_eq!(
        drafted.len(),
        CHAPTERS * SECTIONS,
        "every section: {drafted:?}"
    );
    assert!(drafted.contains_key("Section 12.5"), "the last one too");

    // 300 points are more than one pass drafts. The rest is named by section.
    let left = view["left"]["Long guide"].as_array().unwrap();
    let missing: u64 = left.iter().map(|l| l["points"].as_u64().unwrap()).sum();
    assert_eq!(drafted.values().sum::<usize>() + missing as usize, 300);
    assert!(missing > 0 && left[0]["section"].is_string(), "{left:?}");
    f.post("/methods/more", json!({"name": "Long guide"}));
    let view = f.read("/methods");
    assert_eq!(seen(&view).values().sum::<usize>(), 300);
    assert_eq!(view["left"], json!({}));
}

// Sentences 6 to 8 and 11: one lookup for Compare, Rehearse and the panel's tool.
#[test]
fn every_answer_cites_the_point_that_applies_and_never_the_other() {
    let f = Folder::new("guide-cited", HOSTED);
    let text = |chapter: &str, claim: &str| format!("# {chapter}\n## Dates\nClaim: {claim}");
    let first = f.point(
        "Asking well",
        &text("Before you ask", "A named date brings a faster answer."),
        person("maya"),
    );
    let second = f.point(
        "Asking well, part two",
        &text("After you ask", "A second date brings a slower answer."),
        person("tomas"),
    );
    // A draft is never cited, though it would apply to anyone.
    f.post(
        "/methods",
        json!({"name": "Unread guide", "origin": "given", "text": "Claim: Every date needs a reason."}),
    );
    let decision = f.decision("Ask Maya for the launch dates?", "maya");
    let choice = "people/person_send_now";

    let turn = f.post(
        "/rehearse",
        json!({"person": "maya", "situation": decision, "choice": choice,
               "draft": "Can we move the launch soon?"}),
    );
    let draft = f.post(
        "/rehearse/draft",
        json!({"situation": decision, "choice": choice}),
    );
    let asked = f.post(
        "/rehearse/ask",
        json!({"person": "maya", "question": "Does a named date help?"}),
    );
    let id = turn["rehearsal"].as_str().unwrap();
    let answers = [
        ("compare", f.compare(&decision)["methods"].clone()),
        ("turn", turn["guidance"]["points"].clone()),
        (
            "screen",
            f.read(&format!("/view/rehearse/maya/{id}"))["guidance"]["points"].clone(),
        ),
        ("draft", draft["guidance"]["points"].clone()),
        ("ask about", asked["guidance"]["points"].clone()),
        (
            "the tool, a person",
            f.read("/guidance?person=maya")["points"].clone(),
        ),
        (
            "the tool, a decision",
            f.read(&format!("/guidance?situation={decision}"))["points"].clone(),
        ),
    ];
    for (door, points) in &answers {
        assert_eq!(ids(points), [&*first], "{door}: {points}");
        assert_eq!(points[0]["name"], "Asking well", "{door}");
        assert_eq!(points[0]["chapter"], "Before you ask", "{door}");
        assert_eq!(points[0]["section"], "Dates", "{door}");
        assert!(
            points[0]["passage"]
                .as_str()
                .unwrap()
                .contains("A named date"),
            "{door}: {points}"
        );
    }
    // Your draft named no date, and the note beside a share says a guide does not change it.
    assert!(
        turn["guidance"]["note"]
            .as_str()
            .unwrap()
            .contains("does not change a simulated share"),
        "{turn}"
    );
    let prompts = f.prompts();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].contains("Guidance 1: A named date brings a faster answer."));
    assert!(!prompts[0].contains("A second date") && !prompts[0].contains("needs a reason"));

    // Nothing applies to Ann: every answer is as it was, with no empty heading.
    let other = f.decision("Ask Ann for the launch dates?", "ann");
    let compare = f.compare(&other);
    assert_eq!(compare["methods"], json!([]));
    let turn = f.post(
        "/rehearse",
        json!({"person": "ann", "draft": "Can we move it?"}),
    );
    let draft = f.post(
        "/rehearse/draft",
        json!({"situation": other, "choice": choice}),
    );
    let asked = f.post(
        "/rehearse/ask",
        json!({"person": "ann", "question": "Does a named date help?"}),
    );
    for answer in [&turn, &draft, &asked] {
        assert!(answer.get("guidance").is_none(), "{answer}");
    }
    assert!(compare.get("conflicts").is_none(), "{compare}");
    assert!(!f.prompts()[1].contains("Guidance"), "{}", f.prompts()[1]);
    // A question about something else is not answered from a guide.
    let asked = f.post(
        "/rehearse/ask",
        json!({"person": "maya", "question": "Who owns the budget?"}),
    );
    assert!(asked.get("guidance").is_none(), "{asked}");
    // Tomas gets his own.
    assert_eq!(ids(&f.read("/guidance?person=tomas")["points"]), [&*second]);
}

// Sentences 12, 15 and 16: two guides that point opposite ways, and how you settle it.
#[test]
fn two_guides_that_disagree_are_shown_together_until_you_settle_it() {
    let f = Folder::new("guide-conflict", HOSTED);
    let whole = f.point(
        "One message",
        "Move: Put the whole request in one message.",
        everyone(),
    );
    let steps = f.point("Two steps", "Move: Ask in two steps.", everyone());
    let decision = f.decision("Ask Maya for the launch dates?", "maya");

    let view = f.compare(&decision);
    let conflicts = view["conflicts"].as_array().unwrap();
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert_eq!(
        cited(&conflicts[0]),
        [("steps", vec![&*steps]), ("whole", vec![&*whole])]
    );
    // Nothing known about Maya favours one side, and the answer says so.
    assert_eq!(conflicts[0]["follows"], Value::Null);
    assert!(
        conflicts[0]["why"]
            .as_str()
            .unwrap()
            .contains("The guides disagree")
    );
    assert_eq!(view["methods"], json!([]), "neither is followed");

    let settle = |keep: Value| {
        let mut body = json!({"situation": decision, "person": "maya", "on": "size_of_request"});
        body.as_object_mut()
            .unwrap()
            .extend(keep.as_object().unwrap().clone());
        send_json(f.file(), "POST", "/guidance/settle", &body)
    };
    // A side that is not one of the two is refused.
    assert_ne!(settle(json!({"keep": "prefer", "side": "sideways"})).0, 200);
    assert_eq!(settle(json!({"keep": "prefer", "side": "steps"})).0, 200);
    let view = f.compare(&decision);
    assert_eq!(view["conflicts"][0]["follows"], "steps", "{view}");
    assert_eq!(view["conflicts"][0]["settled"]["keep"], "prefer");
    assert_eq!(ids(&view["methods"]), [&*steps], "the other is only named");
    assert_eq!(cited(&view["conflicts"][0]).len(), 2, "and never dropped");
    // For Maya only.
    let ann = f.decision("Ask Ann for the launch dates?", "ann");
    assert_eq!(f.compare(&ann)["conflicts"][0]["settled"], Value::Null);

    // A third guide is new evidence, so it is asked again and says what you chose.
    let third = f.point("Small steps", "Move: Ask in small steps.", everyone());
    let view = f.compare(&decision);
    let c = &view["conflicts"][0];
    assert_eq!(
        (&c["settled"], &c["follows"]),
        (&Value::Null, &Value::Null),
        "{c}"
    );
    assert_eq!(c["before"]["side"], "steps", "{c}");

    assert_eq!(settle(json!({"keep": "both"})).0, 200);
    let view = f.compare(&decision);
    let mut both = ids(&view["methods"]);
    both.sort();
    let mut all = [&*whole, &*steps, &*third];
    all.sort();
    assert_eq!(both, all, "all three apply");

    // Retiring the one point on its side ends the conflict, everywhere.
    assert_eq!(settle(json!({"keep": "retire", "side": whole})).0, 200);
    for id in [&decision, &ann] {
        let view = f.compare(id);
        assert!(view.get("conflicts").is_none(), "{view}");
        assert_eq!(ids(&view["methods"]).len(), 2);
    }
}

// Sentences 9, 13 and 15: what someone's records show comes before a guide, and the
// guide's point is named as the other side.
#[test]
fn a_persons_own_records_come_before_a_guide_and_the_guide_is_named() {
    let f = Folder::new("guide-records", HOSTED);
    for (ago, hour) in [(9, 9), (8, 10), (7, 9), (6, 11), (5, 10), (4, 18)] {
        f.message("maya@example.invalid", ago, hour);
    }
    let late = f.point(
        "Timing guide",
        "# Timing\n## The hour\nMove: Ask late in the day.",
        everyone(),
    );
    let decision = f.decision("Ask Maya for the launch dates?", "maya");
    let choice = "people/person_send_now";

    let view = f.compare(&decision);
    let c = &view["conflicts"][0];
    assert_eq!(c["follows"], "early", "{c}");
    assert!(
        c["why"]
            .as_str()
            .unwrap()
            .contains("own records come before a guide"),
        "{c}"
    );
    let sides = c["sides"].as_array().unwrap();
    let records = &sides[0]["voices"][0];
    assert_eq!(
        (&sides[0]["way"], &records["from"]),
        (&json!("early"), &json!("records"))
    );
    assert_eq!(
        records["says"], "5 of 6 messages from maya came before noon",
        "{records}"
    );
    assert_eq!(
        (&records["records"]["for"], &records["records"]["against"]),
        (&json!(5), &json!(1))
    );
    assert!(records["records"]["first"].is_string() && records["records"]["last"].is_string());
    let guide = &sides[1]["voices"][0];
    assert_eq!(
        (&guide["from"], &guide["guide"]["id"]),
        (&json!("guide"), &json!(late))
    );
    assert_eq!(guide["guide"]["section"], "The hour");
    assert_eq!(
        view["methods"],
        json!([]),
        "the guide's side is not followed"
    );

    // The draft follows the records too: the point is not in its prompt, and is named.
    let draft = f.post(
        "/rehearse/draft",
        json!({"situation": decision, "choice": choice}),
    );
    assert!(!f.prompts()[0].contains("late in the day"));
    assert_eq!(draft["guidance"]["points"], json!([]));
    assert_eq!(
        draft["guidance"]["conflicts"][0]["follows"], "early",
        "{draft}"
    );
    let turn = f.post(
        "/rehearse",
        json!({"person": "maya", "draft": "Can we move it?"}),
    );
    assert_eq!(
        turn["guidance"]["conflicts"][0]["follows"], "early",
        "{turn}"
    );

    // Nobody else's records are Maya's: for Ann the guide stands.
    let ann = f.decision("Ask Ann for the launch dates?", "ann");
    let view = f.compare(&ann);
    assert_eq!(ids(&view["methods"]), [&*late], "{view}");
    assert!(view.get("conflicts").is_none());
}

// Issue 263's rule at the new door: what is known about someone kept on this machine is
// counted for your agent and not told. Your own screen shows it.
#[test]
fn your_agent_is_not_told_what_is_kept_on_this_machine() {
    let f = Folder::new("guide-kept", LOCAL);
    for ago in (4..10).rev() {
        f.message("maya@example.invalid", ago, 9);
    }
    f.point("Timing guide", "Move: Ask late in the day.", everyone());
    let decision = f.decision("Ask Maya for the launch dates?", "maya");
    assert_eq!(f.compare(&decision)["conflicts"][0]["follows"], "early");
    let (code, told) = get(f.file(), &format!("/guidance?situation={decision}"));
    assert_eq!(code, 200, "{told}");
    assert!(
        !told.contains("messages from") && !told.contains("launch dates"),
        "{told}"
    );
    let told: Value = serde_json::from_str(&told).unwrap();
    assert_eq!(
        (&told["conflicts"], &told["withheld"]),
        (&json!([]), &json!(1))
    );
}

// Sentences 14 and 16: your statement and later records, each with its days.
#[test]
fn your_statement_and_the_later_records_against_it_are_shown_with_their_days() {
    let f = Folder::new("guide-stated", HOSTED);
    let now = f.clock.now();
    let ago = |days: i64| now.plus(Span(-days * 86_400));
    let memory = Memory::open(&f.db).unwrap();
    let claim = Claim {
        about: "maya".into(),
        situation: "a date slips".into(),
        behaviour: "asks for the new date in writing".into(),
    };
    memory.state(&claim, ago(30)).unwrap();
    // A later message of hers goes against it, read as memory reads every episode.
    let against = |days: i64| {
        let record = format!("record-{days}");
        let line = memory::Line {
            record: record.as_str().into(),
            source: "mail".into(),
            at: ago(days),
            from: "maya".into(),
            text: "No need to write the new date down.".into(),
        };
        let episode = memory::Episode {
            id: format!("episode-{days}"),
            thread: format!("thread-{days}"),
            about: vec!["maya".into()],
            lines: vec![line],
            importance: 0.3,
        };
        let mut registry = Registry::default();
        let prompt = memory::extraction_prompt();
        let (name, version) = (prompt.name.clone(), prompt.version);
        registry.add(prompt).unwrap();
        registry.pin(&name, version).unwrap();
        let port: Arc<dyn Endpoint> = Arc::new(Port(Contradicts(record)));
        let gateway = Gateway::with_endpoints(
            Arc::new(Db::open(f.db.root()).unwrap()),
            fidelity_support::settings(),
            registry,
            [("main".to_owned(), port)].into(),
        )
        .unwrap();
        let written = memory.write(&gateway, &episode, ago(days)).unwrap();
        assert_eq!(written.applied.len(), 1, "{written:?}");
    };
    let decision = f.decision("Ask Maya for the launch dates?", "maya");
    assert!(f.compare(&decision).get("conflicts").is_none());
    against(9);
    against(4);

    let view = f.compare(&decision);
    let c = &view["conflicts"][0];
    let sides = c["sides"].as_array().unwrap();
    let (you, records) = (&sides[0]["voices"][0], &sides[1]["voices"][0]);
    assert_eq!(you["from"], "you", "{c}");
    assert_eq!(you["at"], json!(ago(30)), "{c}");
    assert_eq!(records["records"]["for"], 2, "{c}");
    assert_eq!(records["records"]["first"], json!(ago(9)), "{c}");
    assert_eq!(records["records"]["last"], json!(ago(4)), "{c}");
    assert_eq!(c["follows"], "records", "{c}");

    f.post(
        "/guidance/settle",
        json!({"situation": decision, "person": "maya", "on": c["on"], "keep": "prefer", "side": "stated"}),
    );
    assert_eq!(f.compare(&decision)["conflicts"][0]["follows"], "stated");
    against(1);
    let view = f.compare(&decision);
    let c = &view["conflicts"][0];
    assert_eq!(
        (&c["settled"], &c["before"]["side"]),
        (&Value::Null, &json!("stated")),
        "{c}"
    );
}

// Sentences 4 and 5: a chapter is accepted at once, and a point keeps the source its
// passage cites, as text.
#[test]
fn a_guide_over_the_limit_is_refused_with_the_reason_and_the_limit() {
    let f = Folder::new("guide-too-large", HOSTED);
    let text = "a".repeat(intake::methods::LIMIT + 1);
    let body = json!({"name": "Too long", "origin": "given", "text": text});
    let (code, reply) = send_json(f.file(), "POST", "/methods", &body);
    assert_eq!(code, 400, "{reply}");
    let why = reply["error"].as_str().unwrap();
    assert!(why.contains("larger than 64 MB"), "{why}");
}

#[test]
fn a_chapter_is_accepted_at_once_and_a_point_keeps_the_source_it_cites() {
    let f = Folder::new("guide-chapter", HOSTED);
    let text = r##"<html><body><h1>Asking</h1><h2>Dates</h2>
        <p>Claim: A named date brings a faster answer.<sup><a href="#s1">1</a></sup></p>
        <p>Claim: A reason brings a kinder answer.</p>
        <h1>Sources</h1><ol><li id="s1"><a href="https://example.invalid/dates">A study of dates</a></li></ol>
        </body></html>"##;
    f.post(
        "/methods",
        json!({"name": "Asking well", "origin": "given", "text": text}),
    );
    let view = f.read("/methods");
    let drafts: Vec<&str> = ids(&view["statements"]);
    assert_eq!(drafts.len(), 2, "{view}");
    f.post(
        "/methods/accept",
        json!({"ids": drafts, "tie": person("maya")}),
    );
    let told = f.read("/guidance?person=maya");
    assert_eq!(told["points"].as_array().unwrap().len(), 2, "{told}");
    let dated = told["points"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["text"].as_str().unwrap().contains("named date"))
        .unwrap();
    assert_eq!(
        dated["sources"],
        json!([{"title": "A study of dates", "address": "https://example.invalid/dates"}])
    );
}
