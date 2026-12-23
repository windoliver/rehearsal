//! What is attached to one entity, by type (issue #165), over real HTTP: every type
//! carries its total beside a capped list, in the order it states, and the rest comes in
//! pages. The world is invented: Maya, 150 projects she is linked to, 50 colleagues she
//! shares messages with, and 1,000 messages.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use commitments::extract::{Extraction, FoundKind, NoPeople};
use commitments::records::Record;
use commitments::{Commitments, Found};
use kernel::api::{LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{Forecast, Origin, Resolution, Resolved, SettledBy, SetupKey};
use kernel::nouns::{EntityId, Event, EventId, Span, Time, Value as Field};
use kernel::questions::Distribution;
use serde_json::{Value, json};
use server::context_items::ContextItems;
use server::{ServerFile, wire};
use store::Db;
use support::*;

const YOU: &str = "sam@example.com";
const MAYA: &str = "maya@example.org";
const RECORDS: i64 = 1_000;
const PROJECTS: usize = 150;
const COLLEAGUES: i64 = 50;

/// A data folder with the people pack's kinds and none of its people.
fn people(name: &str) -> PathBuf {
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap().flatten() {
            let to = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy(&entry.path(), &to);
            } else {
                fs::copy(entry.path(), to).unwrap();
            }
        }
    }
    let root = folder(name);
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    copy(&pack, &root.join("packs/people"));
    let db = Db::open(&root).unwrap();
    for kind in wire::packs(&root).unwrap()[0].schema.kinds.values() {
        db.put_kind(kind, t("2026-03-01T00:00:00Z")).unwrap();
    }
    root
}

/// Maya with five statements and 150 stated links, the projects they reach, and 50
/// colleagues known only by their address.
fn world(root: &Path) {
    let dir = root.join("kinds");
    fs::create_dir_all(&dir).unwrap();
    let put = |name: &str, text: String| fs::write(dir.join(name), text).unwrap();
    put(
        "project.yaml",
        "kind: project\nabout: A piece of work, such as the river survey\n".into(),
    );
    let mut maya = format!(
        "name: Maya\nentity: {{id: maya, kind: people/person, keys: {{email: {MAYA}}}, stated: {{load: 20}}}}\nstatements:\n"
    );
    for n in 0..5 {
        maya.push_str(&format!(
            "  - {{when: draft {n} is ready, then: asks for section {n} first}}\n"
        ));
    }
    maya.push_str("links:\n");
    for n in 0..PROJECTS {
        let strength = ["weak", "medium", "strong"][n % 3];
        maya.push_str(&format!(
            "  - {{to: project-{n}, label: Reviews, direction: up, strength: {strength}, since: 2026-11-01T00:00:00Z}}\n"
        ));
        put(
            &format!("project-{n}.yaml"),
            format!("name: Project {n}\nentity: {{id: project-{n}, kind: yours/project}}\n"),
        );
    }
    put("maya.yaml", maya);
    for n in 0..COLLEAGUES {
        put(
            &format!("colleague-{n}.yaml"),
            format!(
                "name: Colleague {n}\nentity: {{id: colleague-{n}, kind: people/person, keys: {{email: c{n}@example.org}}}}\n"
            ),
        );
    }
}

fn message(id: &str, at: Time, from: &str, to: &[String], subject: &str, body: &str) -> Event {
    let text = |s: &str| Field::Text(s.into());
    let mut e = Event::draft(
        "message",
        at,
        vec![],
        BTreeMap::from([
            ("is_from_self".into(), Field::Bool(from == YOU)),
            ("sender_id".into(), text(from)),
            (
                "recipients".into(),
                text(&json!({"to": to, "cc": []}).to_string()),
            ),
            (
                "seen_via".into(),
                text(&json!([{"source":"demo-mail","account_id":YOU,"native_id":id}]).to_string()),
            ),
            ("thread_id".into(), text(&format!("thread-{id}"))),
            ("subject".into(), text(subject)),
            ("body_text".into(), text(body)),
        ]),
    );
    e.id = EventId::new(id);
    e.recorded_at = at;
    e
}

/// A thousand messages, one a minute, the last a day before `now`. Colleague `n` is on
/// the first `n + 1` of them. Every tenth is about the venue; the rest share 30 subjects.
fn records(db: &Db, now: Time) {
    let start = now.plus(Span(-86_400 - RECORDS * 60));
    let read_at = now.plus(Span(-86_400));
    let rows: Vec<Row> = (0..RECORDS)
        .map(|n| {
            let mut to = vec![YOU.to_owned()];
            to.extend((n..COLLEAGUES).map(|c| format!("c{c}@example.org")));
            let subject = if n % 10 == 0 {
                "Venue".into()
            } else {
                format!("Section {:02}", n % 30)
            };
            let mut e = message(
                &format!("m{n}"),
                start.plus(Span(n * 60)),
                MAYA,
                &to,
                &subject,
                &format!("Note {n} on the draft."),
            );
            e.recorded_at = read_at;
            Row::Event(e)
        })
        .collect();
    db.append(LogId::Observed, read_at, &rows, None).unwrap();
}

/// Promises both ways, each found in a message between you and Maya that is not one of
/// the thousand: `due` days from now, or no date. All are confirmed but the last.
fn promises(db: &Db, now: Time) {
    let c = Commitments::open(db).unwrap();
    let said = [
        (MAYA, "send the floor plan", Some(6)),
        (YOU, "check the quote", Some(2)),
        (YOU, "book the venue", None),
        (MAYA, "share the minutes", Some(9)),
        (MAYA, "a promise still in maybe", Some(1)),
    ];
    for (n, (from, what, due)) in said.into_iter().enumerate() {
        let at = now.plus(Span(-3_600 + n as i64));
        let to = if from == YOU { MAYA } else { YOU };
        let sentence = format!("I'll {what}.");
        let e = message(
            &format!("p{n}"),
            at,
            from,
            &[to.into()],
            "Promises",
            &sentence,
        );
        db.append(LogId::Observed, at, &[Row::Event(e.clone())], None)
            .unwrap();
        let seq = db
            .read_sql(|c| {
                c.query_row(
                    "SELECT seq FROM observed WHERE id=?1",
                    [e.id.as_str()],
                    |r| r.get(0),
                )
            })
            .unwrap();
        let found = Found {
            sentence,
            what: what.into(),
            owner: "author".into(),
            to: "recipient".into(),
            due: due.map(|d| now.plus(Span(d * 86_400)).to_string()[..10].to_owned()),
            kind: FoundKind::Other,
            confidence: 0.9,
            same_as: None,
        };
        let extraction = Extraction {
            found: vec![found],
            label: String::new(),
        };
        let id = c
            .apply(&Record::of(seq, e), &extraction, &NoPeople, at)
            .unwrap()
            .items
            .remove(0);
        if n < 4 {
            c.confirm(&id, None, &NoPeople, at).unwrap();
        }
    }
}

/// Five questions about Maya, one of them dismissed, and one about a colleague.
fn questions(db: &Db, now: Time) {
    let world = wire::world(db).unwrap();
    let advisor = advisor::situations::Advisor::new(db, &world, vec![]).unwrap();
    for n in 0..5 {
        let at = now.plus(Span(-600 + n * 60));
        let words = format!("Should I ask about part {n}?");
        let s = advisor
            .describe(&words, Some(&EntityId::new("maya")), at)
            .unwrap();
        if n == 4 {
            advisor.dismiss(&s.id, now).unwrap();
        }
    }
    advisor
        .describe("Someone else?", Some(&EntityId::new("colleague-1")), now)
        .unwrap();
}

/// Six live forecasts about Maya, the newest of them settled, a backtest about her, and
/// one about a colleague. They come before the questions: a dismissal writes to the same
/// log, which keeps time order.
fn forecasts(db: &Db, now: Time) {
    let world = wire::world(db).unwrap();
    let template = world
        .schema
        .questions
        .values()
        .find(|q| q.question.as_str() == "people/replies_within-v1")
        .unwrap();
    let declared = wire::Loop::read(db).unwrap().scoring().observer_keys;
    let setup =
        SetupKey::for_template(&world.schema, &template.question, &declared, None, None).unwrap();
    for n in 0..8 {
        let at = now.plus(Span(-900 + n * 10));
        let (about, origin) = match n {
            6 => ("maya", Origin::Backtest),
            7 => ("colleague-1", Origin::Shadow),
            _ => ("maya", Origin::Shadow),
        };
        let question = template.fill(EntityId::new(about), at, vec![]);
        let frame = Frame {
            as_of: at,
            recorded_at: at,
            horizon: question.due,
            seed: n as u64,
            setup: setup.clone(),
        };
        let yes = 0.5 + n as f64 / 100.;
        let said = BTreeMap::from([("yes".into(), yes), ("no".into(), 1. - yes)]);
        let f = Forecast::new(question, frame, Distribution::Outcomes(said), origin, at);
        let answer = Resolution {
            id: format!("answer-{n}"),
            forecast: f.id.clone(),
            found: Resolved::Value(Field::Text("yes".into())),
            by: SettledBy::Rule,
            cites: vec![],
            as_of: at,
            recorded_at: at,
        };
        let mut rows = vec![Row::Forecast(f)];
        if n == 5 {
            rows.push(Row::Resolution(answer));
        }
        db.append(LogId::Ledger, at, &rows, None).unwrap();
    }
}

fn read(file: &ServerFile, path: &str) -> Value {
    let (code, v) = send_json(file, "GET", path, &Value::Null);
    assert_eq!(code, 200, "{path}: {v}");
    v
}

fn group<'a>(card: &'a Value, kind: &str) -> &'a Value {
    card["overview"]["attached"]
        .as_array()
        .expect("the card carries what is attached")
        .iter()
        .find(|g| g["type"] == kind)
        .unwrap_or_else(|| panic!("no {kind}"))
}

fn column<'a>(group: &'a Value, field: &str) -> Vec<&'a str> {
    let items = group["items"].as_array().unwrap();
    items.iter().map(|i| i[field].as_str().unwrap()).collect()
}

#[test]
fn every_type_attached_to_a_busy_entity_has_its_total_beside_a_capped_list() {
    let root = people("attached");
    world(&root);
    let clock = clock();
    let routes = vec![
        server::core_routes(),
        server::intake_routes::routes(ContextItems::Absent),
    ];
    let running = start(options(&root, &clock).routes(routes));
    let file = running.info();
    let (db, now) = (running.shared().db(), running.shared().now());
    // The first read stores the YAML world, which the other stores refer to. It was
    // added 90 days ago, so a project with no record since is quiet.
    clock.set(now.plus(Span(-90 * 86_400)));
    read(file, "/view/world");
    clock.set(now);
    records(db, now);
    promises(db, now);
    forecasts(db, now);
    questions(db, now);

    let card = read(file, "/view/entity/maya");
    let schema: Value =
        serde_json::from_str(&fs::read_to_string("../../web/schema/entity.schema.json").unwrap())
            .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    if let Some(e) = validator.iter_errors(&card).next() {
        panic!("{e} at {}", e.instance_path())
    }

    let totals: Vec<(&str, u64, usize)> = card["overview"]["attached"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["type"].as_str().unwrap(),
                g["total"].as_u64().unwrap(),
                g["items"].as_array().unwrap().len(),
            )
        })
        .collect();
    // Five promise messages beside the thousand; the load her entity states beside her five
    // statements; "Promises" beside the venue and the 27 subjects of the messages that are
    // not about it.
    assert_eq!(
        totals,
        [
            ("records", RECORDS as u64 + 5, 3),
            ("statements", 5 + 1, 3),
            ("links", PROJECTS as u64 + COLLEAGUES as u64, 3),
            ("topics", 29, 3),
            ("decisions", 4, 3),
            ("promises", 4, 3),
            ("forecasts", 5, 3),
        ]
    );

    // They are the totals of its node, here and on the whole map. A topic has none there.
    let map = read(file, "/view/world")["panels"]["graph"]["data"].clone();
    let nodes = map["nodes"].as_array().unwrap();
    let maya = nodes.iter().find(|n| n["id"] == "maya").unwrap();
    assert_eq!(*maya, card["overview"]["node"]);
    for (kind, total, shown) in totals {
        if kind != "topics" {
            assert_eq!(maya["totals"][kind], total, "{kind}");
        }
        assert_eq!(map["caps"]["attached"], shown, "{kind}");
    }

    // Each list starts where its stated order says.
    let sorted = |kind| group(&card, kind)["sorted"].as_str().unwrap().to_owned();
    assert_eq!(sorted("records"), "newest first");
    assert_eq!(
        column(group(&card, "records"), "body"),
        [
            "I'll a promise still in maybe.",
            "I'll share the minutes.",
            "I'll book the venue."
        ]
    );
    // The same list, in the same order, as the key statements beside the map.
    assert_eq!(sorted("statements"), "most confident first");
    let statements = card["overview"]["statements"].as_array().unwrap();
    assert_eq!(
        statements[..3],
        group(&card, "statements")["items"].as_array().unwrap()[..]
    );
    assert_eq!(sorted("links"), "strongest first");
    assert_eq!(
        column(group(&card, "links"), "label"),
        ["Reviews · up strong"; 3]
    );
    // #169. All 150 stronger links are quiet. Apply the filter before the window.
    let active = &group(&card, "links")["active"];
    assert_eq!(active["total"], COLLEAGUES);
    assert_eq!(column(active, "known"), ["observed"; 3]);
    assert_eq!(sorted("topics"), "most records first");
    assert_eq!(group(&card, "topics")["items"][0]["name"], "Venue");
    assert_eq!(group(&card, "topics")["items"][0]["count"], 100);
    assert_eq!(
        column(group(&card, "decisions"), "text"),
        [
            "Should I ask about part 3?",
            "Should I ask about part 2?",
            "Should I ask about part 1?"
        ]
    );
    assert_eq!(sorted("promises"), "due soonest first");
    assert_eq!(
        column(group(&card, "promises"), "what"),
        [
            "check the quote",
            "send the floor plan",
            "share the minutes"
        ]
    );
    assert_eq!(
        column(group(&card, "promises"), "way"),
        ["you_owe", "owed_to_you", "owed_to_you"]
    );
    assert_eq!(group(&card, "forecasts")["items"][0]["said"]["p"], 54.0);

    // "Show all" reads on in pages to the last item, each item once, under one total.
    let page =
        |kind: &str, n: usize| read(file, &format!("/view/entity/maya/attached/{kind}?page={n}"));
    let per = map["caps"]["page"].as_u64().unwrap() as usize;
    let last_active = page("links", 3);
    assert_eq!(last_active["active"]["total"], COLLEAGUES);
    assert_eq!(column(&last_active["active"], "known"), ["observed"; 10]);
    for (kind, key) in [("topics", "name"), ("links", "id")] {
        let total = group(&card, kind)["total"].as_u64().unwrap() as usize;
        let (mut seen, mut n) = (Vec::new(), 1);
        while seen.len() < total {
            let next = page(kind, n);
            assert_eq!(next["total"], total);
            let rows = next["items"].as_array().unwrap().clone();
            let left = total - seen.len();
            assert_eq!(rows.len(), left.min(per), "page {n} of {kind}");
            n += 1;
            seen.extend(rows);
        }
        assert_eq!(
            seen[..3],
            group(&card, kind)["items"].as_array().unwrap()[..]
        );
        let once: BTreeSet<_> = seen.iter().map(|r| r[key].to_string()).collect();
        assert_eq!((seen.len(), once.len()), (total, total), "{kind}");
        if kind == "topics" {
            assert!(seen.is_sorted_by(|a, b| a["count"].as_u64() >= b["count"].as_u64()));
        } else {
            // Every stated link by strength, then the colleagues by what they share with
            // her, those on nothing but mail to a crowd last.
            let count = |r: &Value, of: &str| r[of].as_u64().unwrap();
            let strength = |r: &Value| match r["strength"].as_str() {
                Some("strong") => (4, 0, 0),
                Some("medium") => (3, 0, 0),
                Some("weak") => (2, 0, 0),
                _ => (
                    u64::from(r["crowd"] == false),
                    count(r, "topics"),
                    count(r, "records"),
                ),
            };
            assert!(seen.is_sorted_by(|a, b| strength(a) >= strength(b)));
            let few = seen
                .iter()
                .filter(|r| r["known"] == "observed" && r["crowd"] == false);
            // Her mail went to twelve at most: you and eleven colleagues.
            assert_eq!(few.count(), 11);
        }
        assert_eq!(page(kind, n)["items"], json!([]));
    }
    // The last page of a thousand records ends with the oldest.
    let total = RECORDS as usize + 5;
    let last = page("records", total.div_ceil(per));
    let rows = last["items"].as_array().unwrap();
    assert_eq!((&last["total"], rows.len()), (&json!(total), total % per));
    assert_eq!(rows.last().unwrap()["body"], "Note 0 on the draft.");
    for wrong in ["other", "links?page=0", "links?page=two"] {
        let path = format!("/view/entity/maya/attached/{wrong}");
        assert_eq!(
            send_json(file, "GET", &path, &Value::Null).0,
            400,
            "{wrong}"
        );
    }

    // An entity with nothing attached says so, and the empty model part is not counted.
    let quiet = read(file, "/view/entity/project-1");
    let groups = quiet["overview"]["attached"].as_array().unwrap();
    assert_eq!(groups.len(), 7);
    for g in groups {
        let links = u64::from(g["type"] == "links");
        assert_eq!(g["total"], links, "{g}");
    }

    // Messages to someone else that only copy a colleague count as records, and their
    // subjects are not a topic with that colleague.
    let copied = read(file, "/view/entity/colleague-9");
    assert_eq!(group(&copied, "records")["total"], 10);
    assert_eq!(group(&copied, "topics")["total"], 0);

    // A record taken back leaves the total, as it leaves the card.
    let mut gone = message("m7", now, MAYA, &[YOU.into()], "", "");
    gone.id = EventId::new("m7-gone");
    gone.supersedes = Some(EventId::new("m7"));
    gone.deleted = true;
    db.append(LogId::Observed, now, &[Row::Event(gone)], None)
        .unwrap();
    let card = read(file, "/view/entity/maya");
    assert_eq!(group(&card, "records")["total"], RECORDS as u64 + 4);

    // Message text still never reaches an agent through the card's context.
    server::settings::set(&root, "endpoints.demo-mail", "hosted").unwrap();
    server::settings::set(&root, "endpoints.default", "hosted").unwrap();
    let (code, text) = send_json(file, "POST", "/context", &json!({"entity":"maya"}));
    assert_eq!(code, 200, "{text}");
    let text = text.as_str().unwrap();
    assert!(text.contains("asks for section 1 first"), "{text}");
    assert!(!text.contains("on the draft"), "{text}");
    running.stop();
}
