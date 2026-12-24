//! Issue #49: a pack behaviour reacts to the message you send and emits the reply, so the
//! engine's reply forecast is the behaviour's rate, not 0%. The issue's own reproduction:
//! an invented pack with one kind keyed by email and one reply question settled by
//! `scoring/reply`, two people, and one message from you to both, forecast by the
//! kernel's engine with the shipped forms.
//!
//! Issue #151: the same with the shipped people pack, whose behaviours answer its own
//! `people/message` and whose questions settle on its own `people/replied`.
//!
//! Someone who has answered your messages before is played at their own record, not at the
//! chance and the delay the pack starts from ([`Answers`]).

mod support;

use std::collections::BTreeMap;
use std::path::Path;

use jiff::tz::TimeZone;
use kernel::engine::World;
use kernel::nouns::{Entity, EntityId, Event, EventType, KindId, QuestionTemplateId, Span, Value};
use kernel::questions::Distribution;
use kernel::schema::load_pack;
use scoring::calendar::{Calendars, Window, WorkingHours};
use scoring::own::Answers;
use scoring::{Engine, OpenRule, Predictor, Scoring, Seen};
use support::*;

fn fx_person(id: &str) -> (EntityId, Entity) {
    let entity = Entity {
        id: EntityId::new(id),
        kind: KindId::new("fx/person"),
        keys: BTreeMap::from([("email".to_owned(), address(id))]),
        stated: BTreeMap::new(),
    };
    (entity.id.clone(), entity)
}

#[test]
fn a_pack_behaviour_that_answers_a_message_gives_the_reply_forecast_its_rate() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fx");
    let pack = load_pack(&dir, &[]).unwrap_or_else(|e| panic!("the fx pack does not load: {e}"));
    let world = World {
        schema: pack.full,
        entities: [YOU, MAYA, DAN].into_iter().map(fx_person).collect(),
        relations: Vec::new(),
    };
    let rules = vec![OpenRule {
        on: EventType::new("message"),
        when: BTreeMap::from([("is_from_self".to_owned(), Value::Bool(true))]),
        via: Vec::new(),
        opens: QuestionTemplateId::new("fx/replies-v1"),
        window: Window::Horizon,
        plays: None,
    }];
    let mut s = Scoring::new(
        &world,
        rules,
        Calendars::only(WorkingHours::office(TimeZone::UTC)),
    );
    s.you = Some(EntityId::new(YOU));
    let forms = forms::all();
    let observers = s.observers();
    let engine = Engine {
        world: &world,
        forms: &forms,
        observers: &*observers,
        runs: 400,
        threads: 2,
    };
    let db = Folder::new("engine-reply");
    let at = mon("13:54");
    let (opened, _) = deliver(
        &db,
        &s,
        &engine,
        &sent_to("m1", at, "mail", &[MAYA, DAN]),
        at,
    );

    let mut said: Vec<(String, f64)> = opened
        .iter()
        .map(|o| {
            (
                o.forecast.question.subject.to_string(),
                p_yes(&o.forecast.distribution),
            )
        })
        .collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        said.iter().map(|(who, _)| who.as_str()).collect::<Vec<_>>(),
        [DAN, MAYA],
        "one forecast for each person the message went to"
    );
    // The behaviour answers six times in ten, an hour later, well inside the day.
    for (who, p) in &said {
        assert!((0.5..0.7).contains(p), "{who}: p(yes) = {p}");
    }
}

/// The shipped people pack over two people, you among them, answered with `chance`.
fn people_pack(chance: f64) -> World {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    let mut schema = load_pack(&dir, &[]).expect("the people pack loads").full;
    let assumed = schema
        .behaviours
        .values_mut()
        .find(|b| b.behaviour.as_str() == "people/reply_assumed-v1")
        .expect("the active behaviour");
    assumed
        .params
        .insert("chance".into(), Value::Number(chance));
    let person = |id: &str| {
        let (id, entity) = fx_person(id);
        let kind = KindId::new("people/person");
        (id, Entity { kind, ..entity })
    };
    World {
        schema,
        entities: [YOU, MAYA].into_iter().map(person).collect(),
        relations: Vec::new(),
    }
}

/// What a message to Maya with a copy to yourself opens: each question, about whom.
fn opens_with(chance: f64) -> Vec<(String, String)> {
    let world = people_pack(chance);
    let rules = ["people/replies_within-v1", "people/reply_after-v1"].map(|q| OpenRule {
        on: EventType::new("message"),
        when: BTreeMap::from([("is_from_self".to_owned(), Value::Bool(true))]),
        via: Vec::new(),
        opens: QuestionTemplateId::new(q),
        window: Window::WorkingDays(2),
        plays: Some(EventType::new("people/message")),
    });
    // As the app runs it: nobody told it which person is you.
    let s = Scoring::new(
        &world,
        rules.to_vec(),
        Calendars::only(WorkingHours::office(TimeZone::UTC)),
    );
    let forms = forms::all();
    let observers = s.observers();
    let engine = Engine {
        world: &world,
        forms: &forms,
        observers: &*observers,
        runs: 40,
        threads: 1,
    };
    let db = Folder::new("engine-people");
    let at = mon("10:00");
    let message = sent_to("m1", at, "mail", &[MAYA, YOU]);
    let (opened, _) = deliver(&db, &s, &engine, &message, at);
    opened
        .iter()
        .map(|o| {
            let q = &o.forecast.question;
            (q.template.to_string(), q.subject.to_string())
        })
        .collect()
}

#[test]
fn a_copy_to_yourself_opens_nothing_about_you() {
    assert_eq!(
        opens_with(0.5),
        [
            ("people/replies_within-v1".to_owned(), MAYA.to_owned()),
            ("people/reply_after-v1".to_owned(), MAYA.to_owned()),
        ]
    );
}

#[test]
fn when_no_run_sees_a_reply_there_is_no_delay_to_forecast_and_the_message_still_comes_in() {
    assert_eq!(
        opens_with(0.0),
        [("people/replies_within-v1".to_owned(), MAYA.to_owned())]
    );
}

/// The pack's own event about Maya, `minutes` after Monday at ten.
fn about_maya(kind: &str, minutes: i64) -> Event {
    let at = mon("10:00").plus(Span(minutes * 60));
    let mut e = Event::draft(kind, at, vec![EntityId::new(MAYA)], BTreeMap::new());
    e.recorded_at = at;
    e
}

/// Six messages to Maya, two hours apart, the first five answered within `minutes`.
fn five_of_six(minutes: i64) -> Vec<Event> {
    let sent = (0..6).map(|n| about_maya("people/message", n * 120));
    let answered = (0..5).map(|n| about_maya("people/replied", n * 120 + minutes));
    let mut all: Vec<Event> = sent.chain(answered).collect();
    all.sort_by_key(|e| e.at);
    all
}

const DAY: i64 = 24 * 60;

#[test]
fn what_someone_answered_takes_the_place_of_the_starting_chance_and_delay() {
    let world = people_pack(0.5);
    let maya = EntityId::new(MAYA);
    let read = |minutes: i64| mon("10:00").plus(Span(minutes * 60));

    // The sixth was never answered. Two days on, that is known.
    let found = Answers::count(&world, &maya, &five_of_six(2), None, read(3 * DAY)).unwrap();
    assert_eq!((found.asks, found.replies), (6, 5));
    // Five of six, pulled towards one in two by three.
    assert!((found.chance - 6.5 / 9.0).abs() < 1e-9, "{found:?}");
    let delay = found.delay.as_ref().unwrap();
    assert!((delay.best - 2.0 / 60.0).abs() < 1e-9, "{delay:?}");

    // While the sixth still has time, it is no silence. Nor do answers count before the
    // silences of the same days can: that would leave only the answered.
    let early =
        Answers::count(&world, &maya, &five_of_six(2), None, read(2 * DAY + 9 * 60)).unwrap();
    assert_eq!((early.asks, early.replies), (5, 5));
    assert_eq!(
        Answers::count(&world, &maya, &five_of_six(2), None, read(DAY)),
        None
    );

    // Away after the sixth message: the question lapsed, and does not count against them.
    let mut away = five_of_six(2);
    away.push(about_maya("people/away", 10 * 60 + 30));
    let away = Answers::count(&world, &maya, &away, None, read(3 * DAY)).unwrap();
    assert_eq!((away.asks, away.replies), (5, 5));

    // An answer after the two days is none inside them.
    let mut late = vec![about_maya("people/message", 0)];
    late.push(about_maya("people/replied", 2 * DAY + 1));
    late.extend((5..7).flat_map(|n| {
        [
            about_maya("people/message", n * DAY),
            about_maya("people/replied", n * DAY + 3),
        ]
    }));
    let late = Answers::count(&world, &maya, &late, None, read(30 * DAY)).unwrap();
    assert_eq!((late.asks, late.replies), (3, 2));
    assert_eq!(late.delay, None, "two answers say too little of how long");

    // Two asks say too little of anything, and nobody else's answers are Maya's.
    let two = &five_of_six(2)[..4];
    assert_eq!(
        Answers::count(&world, &maya, two, None, read(3 * DAY)),
        None
    );
    let you = EntityId::new(YOU);
    assert_eq!(
        Answers::count(&world, &you, &five_of_six(2), None, read(3 * DAY)),
        None
    );
}

#[test]
fn a_reply_that_names_the_asks_it_answers_answers_no_other() {
    let world = people_pack(0.5);
    let mut history = Vec::new();
    for n in 0..4 {
        let mut ask = about_maya("people/message", n * 7 * DAY);
        ask.id = kernel::nouns::EventId::new(format!("ask-{n}~1"));
        let mut reply = about_maya("people/replied", n * 7 * DAY + 5);
        // Each reply names the first ask only, by the id it had before it was added again.
        let named = Value::Text(r#"["ask-0"]"#.into());
        reply.fields.insert(scoring::own::ANSWERS.into(), named);
        history.extend([ask, reply]);
    }
    let read = mon("10:00").plus(Span(60 * DAY * 60));
    let found = Answers::count(&world, &EntityId::new(MAYA), &history, None, read).unwrap();
    assert_eq!((found.asks, found.replies), (4, 1));
}

/// The forecast a message opens and the comparison about the same person give one figure.
#[test]
fn a_forecast_on_a_message_plays_their_own_record() {
    let world = people_pack(0.5);
    let forms = forms::all();
    let s = Scoring::new(
        &world,
        Vec::new(),
        Calendars::only(WorkingHours::office(TimeZone::UTC)),
    );
    let observers = s.observers();
    let engine = Engine {
        world: &world,
        forms: &forms,
        observers: &*observers,
        runs: 400,
        threads: 2,
    };
    let at = mon("10:00").plus(Span(5 * DAY * 60));
    let maya = EntityId::new(MAYA);
    let says = |history: &[Event], question: &str| {
        let template = &world.schema.questions[&QuestionTemplateId::new(question)];
        let asked = template.fill(maya.clone(), at, Vec::new());
        let frame = kernel::engine::Frame {
            as_of: at,
            recorded_at: at,
            horizon: asked.due,
            seed: 7,
            setup: kernel::ledger::SetupKey::for_template(
                &world.schema,
                &template.question,
                &[],
                None,
                None,
            )
            .unwrap(),
        };
        let mut sent = about_maya("people/message", 5 * DAY);
        sent.id = kernel::nouns::EventId::new("now");
        let view = kernel::engine::view_of(&world, &maya, at, history, &[]).unwrap();
        let seen = Seen {
            stimulus: &sent,
            history,
            view: &view,
        };
        engine.predict(&asked, &frame, &seen).unwrap().unwrap()
    };
    let before = p_yes(&says(&[], "people/replies_within-v1"));
    assert!((0.42..0.58).contains(&before), "the pack's: {before}");
    let theirs = p_yes(&says(&five_of_six(2), "people/replies_within-v1"));
    assert!((0.66..0.79).contains(&theirs), "Maya's: {theirs}");
    let median = |d: &Distribution| match d {
        Distribution::Quantiles { points, .. } => {
            let mut middle = points.iter().filter(|p| (p.level - 0.5).abs() < 1e-9);
            middle.next().expect("a median").value
        }
        other => panic!("a time, not {other:?}"),
    };
    let hours = median(&says(&five_of_six(2), "people/reply_after-v1"));
    assert!(hours < 0.1, "two minutes, not an hour: {hours}");
}
