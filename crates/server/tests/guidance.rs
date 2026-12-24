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

use std::collections::{BTreeMap, BTreeSet};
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

    // A guide you take out is cited nowhere, and the other one is as it was.
    f.post("/methods/remove", json!({"name": "Asking well"}));
    let points = |who: &str| f.read(&format!("/guidance?person={who}"))["points"].clone();
    assert!(ids(&points("maya")).is_empty(), "{}", points("maya"));
    assert_eq!(ids(&points("tomas")), [&*second]);
    assert_eq!(f.compare(&decision)["methods"], json!([]));
    let view = f.read("/methods");
    let names: Vec<_> = view["guides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| &g["name"])
        .collect();
    assert_eq!(names, ["Asking well, part two", "Unread guide"], "{view}");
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

/// Draft an invented guide of many situations and accept all of it for everyone. How many
/// points it gave.
fn many(f: &Folder) -> usize {
    let guide = include_str!("../../intake/tests/fixtures/reply-guide.html");
    f.post(
        "/methods",
        json!({"name": "Reply field guide", "origin": "given", "text": guide}),
    );
    let view = f.read("/methods");
    let drafts = ids(&view["statements"]);
    f.post("/methods/accept", json!({"ids": drafts, "tie": everyone()}));
    assert!(drafts.len() > 12, "{}", drafts.len());
    drafts.len()
}

/// The heading each point given stands under, or its chapter or guide, with why it is given.
fn given(points: &Value) -> Vec<(&str, &str)> {
    let points = points.as_array().map_or(&[][..], Vec::as_slice);
    points
        .iter()
        .map(|p| {
            let under = [&p["section"], &p["chapter"], &p["name"]];
            let under = under.iter().find_map(|v| v.as_str()).unwrap();
            let why = p["why"].as_str().unwrap_or_default();
            (under.rsplit(" / ").next().unwrap(), why)
        })
        .collect()
}

// Sentences 6 to 8: hundreds of accepted points can apply to one person. Each answer gives
// the few that fit the words at hand, with why, and says how many others there are.
#[test]
fn from_many_points_an_answer_gives_the_few_that_fit_the_words_at_hand() {
    let f = Folder::new("guide-many", HOSTED);
    let all = many(&f);
    const NO: &str = "A colleague asks you to take on a job you cannot carry";
    const AGAIN: &str = "Nobody answers your note about the pumps";
    let choice = "people/person_send_now";
    let decision = f.decision("Any news on the valves? Ask Maya once more.", "maya");

    // Before a draft: what fits the decision.
    let opened = f.read(&format!(
        "/view/rehearse/maya?situation={decision}&choice={choice}"
    ));
    let found = &opened["guidance"];
    let points = given(&found["points"]);
    assert_eq!(points[0], (AGAIN, "You follow up"), "{found}");
    assert!(points.len() <= 3, "{points:?}");
    assert_eq!(found["more"], all - points.len());
    // The draft written for you is asked to follow five at most, whole methods included.
    let draft = f.post(
        "/rehearse/draft",
        json!({"situation": decision, "choice": choice}),
    );
    let prompt = &f.prompts()[0];
    assert!(prompt.contains("Name the pump in the subject."));
    assert!(prompt.contains("Guidance 1: ") && !prompt.contains("Guidance 6: "));
    let follows = given(&draft["guidance"]["points"]);
    assert_eq!(follows[0].0, AGAIN, "{draft}");
    assert_eq!(draft["guidance"]["more"], all - follows.len(), "{draft}");
    // Compare has room for more, since you tick there what a choice used.
    let view = f.compare(&decision);
    let ticked = given(&view["methods"]);
    assert_eq!(ticked[0].0, AGAIN, "{ticked:?}");
    assert!(ticked.len() <= 8, "{ticked:?}");
    assert_eq!(view["moreMethods"], all - ticked.len());
    // How to ask again is no way to do nothing, and asking what they think is another
    // thing to do: each choice has its own points, on both pages.
    let asking = "people/person_ask_them";
    let open = f.point(
        "Question guide",
        "<html><body><h1>Ask a good question</h1><p>Move: Ask which step worries them.</p>\
         </body></html>",
        everyone(),
    );
    let view = f.compare(&decision);
    for p in view["methods"].as_array().unwrap() {
        let of = if p["id"] == *open { asking } else { choice };
        assert_eq!(p["choices"], json!([of]), "{p}");
    }
    let opened = f.read(&format!(
        "/view/rehearse/maya?situation={decision}&choice={asking}"
    ));
    let points = &opened["guidance"]["points"];
    assert_eq!(ids(points), [&*open], "{points}");
    assert_eq!(points[0]["why"], "You ask what they think");
    // One point can fit two choices, for a reason of each. It is still one point.
    let plain = f.decision("Should I ask Maya about the lamps?", "maya");
    let view = f.compare(&plain);
    let methods = view["methods"].as_array().unwrap();
    let same = methods.iter().filter(|p| p["id"] == *open);
    let whys: Vec<_> = same.map(|p| json!([p["choices"], p["why"]])).collect();
    let sends = json!([[choice], "You ask for something"]);
    let asks = json!([[asking], "You ask what they think"]);
    assert_eq!(whys, [asks, sends], "{view}");
    let unlike: BTreeSet<_> = methods.iter().map(|p| p["id"].to_string()).collect();
    assert_eq!(view["moreMethods"], all + 1 - unlike.len());
    // To do nothing is that in your words too, so it takes no point on how to ask.
    let tight = f.decision(
        "Should I ask Maya about the lamps now, or sit tight?",
        "maya",
    );
    let view = f.compare(&tight);
    assert!(view.to_string().contains("Sit tight"), "{view}");
    let taken = view["methods"].as_array().unwrap().iter();
    let taken: BTreeSet<_> = taken.map(|p| p["choices"].to_string()).collect();
    assert!(!taken.is_empty(), "{view}");
    assert!(!taken.iter().any(|c| c.contains("do_nothing")), "{taken:?}");

    // Once you have written, what fits your words, and first what they go against.
    let turn = f.post(
        "/rehearse",
        json!({"person": "maya", "situation": decision, "choice": choice,
               "draft": "I can't take this on this month."}),
    );
    let points = given(&turn["guidance"]["points"]);
    assert_eq!(points[0], (NO, "You say no"), "{points:?}");
    assert!(points.len() <= 4, "{points:?}");
    let practise = || {
        let draft = "I can't take this on. Can you send the map? Could you also book the boat?";
        f.post("/rehearse", json!({"person": "maya", "draft": draft}))
    };
    // A point under the heading of another occasion is no measure for this draft.
    let elsewhere = "<html><body><h1>Winter work</h1><h2>The crew has met three times about \
                     one lamp</h2><p>Move: Ask in two steps.</p></body></html>";
    f.point("Crew guide", elsewhere, everyone());
    let turn = practise();
    let points = &turn["guidance"]["points"];
    assert_eq!(given(points)[0], (NO, "You say no"), "{points}");
    assert!(
        points
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p.get("draft").is_none()),
        "{points}"
    );
    // One under no heading is for every draft.
    let steps = f.point("Two steps", "Move: Ask in two steps.", everyone());
    let turn = practise();
    let points = &turn["guidance"]["points"];
    assert_eq!(points[0]["id"], *steps, "{points}");
    assert_eq!(points[0]["draft"]["fits"], false);
    assert_eq!(given(points)[1], (NO, "You say no"), "{points}");

    // A question about someone.
    let asked = f.post(
        "/rehearse/ask",
        json!({"person": "maya", "question": "Does a second message help when nobody answers a note?"}),
    );
    let points = &asked["guidance"]["points"];
    assert!(points.as_array().unwrap().len() <= 3, "{asked}");
    assert!(
        given(points).iter().any(|(under, _)| *under == AGAIN),
        "{asked}"
    );
}

// Your agent gives the words it answers or is about to send. Without them it learns how
// many points there are, and not which fit words that may be kept on this machine.
#[test]
fn your_agent_gets_the_points_that_fit_the_words_it_gives() {
    let f = Folder::new("guide-agent", LOCAL);
    let all = many(&f);
    let decision = f.decision("I can't take this on this month.", "maya");
    let told = f.read(&format!("/guidance?situation={decision}"));
    assert_eq!((&told["points"], &told["more"]), (&json!([]), &json!(all)));

    let ask = |body: Value| f.post("/guidance", body);
    let told = ask(json!({"person": "maya", "message": "When will the valves be ready?"}));
    let points = given(&told["points"]);
    assert_eq!(points[0].1, "They ask when it will be done", "{points:?}");
    assert!(points.len() <= 5, "{points:?}");
    assert_eq!(told["more"], all - points.len());
    // Most messages say it in words that the rule does not know. So every chapter that
    // applies is named, and one of them is given whole.
    let chapters = told["chapters"]["Reply field guide"].as_array().unwrap();
    assert_eq!(chapters.len(), 3, "{told}");
    let title = chapters[1].as_str().unwrap();
    let whole = ask(json!({"person": "maya", "chapter": title.to_uppercase()}));
    let points = whole["points"].as_array().unwrap();
    assert!(!points.is_empty(), "{whole}");
    assert!(points.iter().all(|p| p["chapter"] == title), "{whole}");
    assert_eq!(whole["more"], all - points.len());
    assert!(whole.get("chapters").is_none(), "{whole}");
    for wrong in [
        json!({"person": "maya", "chapter": "Boats"}),
        json!({"person": "maya", "situation": decision, "message": "When?"}),
        json!({}),
    ] {
        let (code, refused) = send_json(f.file(), "POST", "/guidance", &wrong);
        assert_eq!(code, 400, "{wrong}: {refused}");
    }
    // Of a whole mail, only what its author wrote.
    let mail = "Thanks, that was all.\n\nOn Mon, 30 Nov 2026 at 09:12, Sam wrote:\n\
                > When will the valves be ready?";
    let told = ask(json!({"person": "maya", "message": mail}));
    assert_eq!(told["points"], json!([]), "{told}");
    let told = ask(
        json!({"situation": decision, "message": "Can you take this on?",
                          "draft": "I can't take this on this month."}),
    );
    assert_eq!(given(&told["points"])[0].1, "You say no", "{told}");

    // A point you tied to this very person is for every message to them.
    let hers = f.point(
        "Notes",
        "Move: Write to Maya in the morning.",
        person("maya"),
    );
    let told = f.read("/guidance?person=maya");
    assert_eq!(ids(&told["points"]), [&*hers]);

    // Asked about someone you did not name, the guides still answer, without that point.
    let told = ask(json!({"message": "When will the valves be ready?"}));
    assert_eq!(told["about"], "people in general", "{told}");
    let points = given(&told["points"]);
    assert_eq!(points[0].1, "They ask when it will be done", "{points:?}");
    assert_eq!(told["more"], all - points.len(), "{told}");
    let whole = ask(json!({"chapter": title}));
    assert!(
        whole["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["chapter"] == title)
    );
}

// Sentence 12 with many points: a side is heard in a few voices, the ones given here
// first, and the others are counted.
#[test]
fn a_side_of_a_conflict_with_many_points_is_heard_in_a_few_voices() {
    let f = Folder::new("guide-voices", HOSTED);
    for n in 0..6 {
        f.point(
            &format!("Steps {n}"),
            &format!("Move: Ask in two steps, and wait {n} days between them."),
            everyone(),
        );
    }
    let whole = f.point(
        "One message",
        "Move: Put the whole request in one message.",
        everyone(),
    );
    let turn = |draft: &str| {
        let turn = f.post("/rehearse", json!({"person": "maya", "draft": draft}));
        turn["guidance"].clone()
    };
    let found = turn("Can you send the map? Could you also book the boat?");
    let sides = cited(&found["conflicts"][0]);
    assert_eq!(
        sides
            .iter()
            .map(|(way, guides)| (*way, guides.len()))
            .collect::<Vec<_>>(),
        [("steps", 3), ("whole", 1)],
        "{found}"
    );
    assert_eq!(found["conflicts"][0]["sides"][0]["more"], 3, "{found}");
    assert_eq!(sides[1].1, [&*whole]);
    // A draft that does nothing they speak of does not bring it up.
    assert_eq!(turn("Good morning."), Value::Null);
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
