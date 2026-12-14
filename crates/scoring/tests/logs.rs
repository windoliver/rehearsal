//! Issue #151, acceptance 3 and 7: a sync reads both logs once and keeps them up, and
//! settles only what a new record can change. That has to give what reading the whole log
//! after every record gives. Random logs on the real store, checked against a reading of
//! the whole log written here: messages in threads that join late, edits, deletions, dated
//! events, records out of order or dated ahead, and sources read at different speeds.

mod support;

use std::cell::RefCell;
use std::collections::BTreeMap;

use kernel::api::{Cursor, Cut, LogId, Row, Store};
use kernel::engine::{self, Frame, World};
use kernel::ledger::Resolved;
use kernel::nouns::{Event, EventId, EventType, ForecastId, QuestionTemplateId, Span, Time, Value};
use kernel::questions::{
    AnswerShape, Distribution, Log, Predicate, Quantile, Question, QuestionTemplate, Reading,
    VoidIf,
};
use scoring::calendar::{Calendars, Window, WorkingHours};
use scoring::ledger::Ledger;
use scoring::{Logs, OpenRule, Predictor, Scoring, Seen};
use support::*;

const REPLIED: &str = "test/replied";
const AWAY: &str = "test/away";
const SOURCES: [&str; 3] = ["chat", "mail", "clock"];

/// Answers in whatever shape it is asked for.
struct Any;

impl Predictor for Any {
    fn predict(&self, q: &Question, _: &Frame, _: &Seen) -> Result<Option<Distribution>, String> {
        Ok(Some(match &q.answer {
            AnswerShape::Outcomes(_) => yes_no(0.5),
            AnswerShape::Number { unit } => Distribution::Quantiles {
                unit: unit.clone(),
                points: vec![Quantile {
                    level: 0.5,
                    value: 1.0,
                }],
            },
        }))
    }
}

/// The people of the other tests, with a question of each kind a message can open: by the
/// reply itself, by the pack's own event, a count and a latest value.
fn mixed_world() -> World {
    let mut world = people_world(hours(6), days(2));
    let number = AnswerShape::Number {
        unit: "hours".into(),
    };
    let event = EventType::new(REPLIED);
    for (name, answer, settle) in [
        (
            "test/within-v1",
            AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
            Predicate::EventBy {
                event: event.clone(),
            },
        ),
        (
            "test/after-v1",
            number.clone(),
            Predicate::TimeTo {
                event: event.clone(),
            },
        ),
        (
            "test/count-v1",
            number.clone(),
            Predicate::Count {
                event: event.clone(),
            },
        ),
        (
            "test/latest-v1",
            number,
            Predicate::Latest {
                event,
                field: "load".into(),
            },
        ),
    ] {
        let template = QuestionTemplate {
            answer,
            settle: Some(settle),
            observer: None,
            void_if: vec![VoidIf {
                event: EventType::new(AWAY),
            }],
            ..reply_template(name, hours(6), days(2))
        };
        world
            .schema
            .questions
            .insert(template.question.clone(), template);
    }
    world
}

/// Every message you send opens every question, the two of the pack's reply both ways.
fn mixed(world: &World) -> Scoring<'_> {
    let open = |opens: &str, plays: Option<&str>| OpenRule {
        on: EventType::new("message"),
        when: BTreeMap::from([("is_from_self".to_owned(), Value::Bool(true))]),
        via: Vec::new(),
        opens: QuestionTemplateId::new(opens),
        window: Window::Horizon,
        plays: plays.map(EventType::new),
    };
    Scoring::new(
        world,
        vec![
            open(CLOCK_REPLY, None),
            open("test/within-v1", Some("test/message")),
            open("test/after-v1", Some("test/message")),
            open("test/count-v1", None),
            open("test/latest-v1", None),
        ],
        Calendars::only(WorkingHours::office(jiff::tz::TimeZone::UTC)),
    )
}

/// A small seeded generator, so a failure names the log that failed.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 11) % n
    }

    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len() as u64) as usize]
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

/// The next record, dated by `around`, given those already made.
fn record(draw: &mut Draw, n: usize, around: Time, made: &[Event]) -> Event {
    let id = format!("r{n}");
    // Mostly in order; some long late, some dated ahead.
    let at = match draw.below(12) {
        0 => around.plus(Span(-(draw.below(60) as i64) * 3_600)),
        1 => around.plus(Span(draw.below(4) as i64 * 3_600)),
        _ => around.plus(Span(-(draw.below(90) as i64) * 60)),
    };
    let who = *draw.one(&[MAYA, DAN, PRIYA]);
    let source = *draw.one(&SOURCES);
    if !made.is_empty() && draw.one_in(6) {
        let of = draw.one(made).clone();
        let mut e = of.clone();
        e.id = EventId::new(&id);
        e.content_key = Some(format!("key:{id}"));
        e.supersedes = Some(of.id.clone());
        e.at = *draw.one(&[of.at, at.max(of.at)]);
        if draw.one_in(3) {
            e.deleted = true;
            e.fields.remove("sender_id");
            e.fields.remove("thread_id");
            e.entities.clear();
        } else if draw.one_in(3) {
            e.fields
                .insert("thread_id".into(), Value::Text("t0".into()));
        }
        return e;
    }
    let mut e = match draw.below(8) {
        0..3 => sent(&id, at, source, who),
        3..6 => received(&id, at, source, who),
        _ => {
            let kind = *draw.one(&[REPLIED, REPLIED, AWAY]);
            let load = Value::Number(draw.below(9) as f64);
            let mut e = Event::draft(
                kind,
                at,
                vec![kernel::nouns::EntityId::new(who)],
                BTreeMap::from([("load".to_owned(), load)]),
            );
            e.id = EventId::new(&id);
            return e;
        }
    };
    // A thread of its own name, the id of any record, stored or not yet, or none.
    match draw.below(8) {
        0 => {
            e.fields.remove("thread_id");
        }
        1..4 => {
            let above = format!("r{}", draw.below(n as u64 + 4));
            e.fields.insert("thread_id".into(), Value::Text(above));
        }
        _ => {
            let thread = format!("t{}", draw.below(3));
            e.fields.insert("thread_id".into(), Value::Text(thread));
        }
    }
    e
}

/// What each forecast stands at by a reading of the whole log, by the kernel's rule: the
/// first reading stands until a later one finds another value.
#[derive(Default)]
struct Whole(BTreeMap<ForecastId, (Resolved, Vec<EventId>)>);

impl Whole {
    fn settle(&mut self, db: &Folder, scoring: &Scoring, now: Time) {
        let cut = Cut { recorded_at: now };
        let observed = db.read(LogId::Observed, &cut).unwrap();
        let events: Vec<Event> = observed
            .rows
            .into_iter()
            .filter_map(|r| match r {
                Row::Event(e) => Some(e),
                _ => None,
            })
            .collect();
        let marks = observed.watermarks;
        let events = engine::history(&events, now.plus(Span(1)), now);
        let observers = scoring.observers();
        for f in forecasts(db) {
            let q = &f.question;
            let read_to = if q.carriers.is_empty() {
                marks.values().min().copied()
            } else {
                let of = |s| marks.get(s).copied().unwrap_or(Time::EARLIEST);
                q.carriers.iter().map(of).min()
            };
            let reading = observers(q).unwrap().read(&Log {
                events: events.clone(),
                read_to: read_to.unwrap_or(Time::EARLIEST),
                now,
            });
            match reading {
                Reading::NotYet => {}
                Reading::Void(why) => {
                    self.0
                        .entry(f.id)
                        .or_insert((Resolved::Void(why), Vec::new()));
                }
                Reading::Value { value, cites } => {
                    let by_reply = q.settle.is_none();
                    let found = Resolved::Value(value);
                    let was = self.0.get(&f.id);
                    if was.is_none_or(|(was, _)| *was != found) || (by_reply && !cites.is_empty()) {
                        self.0.insert(f.id, (found, cites));
                    }
                }
            }
        }
    }
}

fn stands(logs: &Logs) -> BTreeMap<ForecastId, (Resolved, Vec<EventId>)> {
    let ledger = logs.ledger();
    ledger
        .forecasts()
        .iter()
        .filter_map(|f| {
            let s = ledger.current(&f.id)?;
            Some((f.id.clone(), (s.found.clone(), s.cites.clone())))
        })
        .collect()
}

fn store(db: &Folder, logs: &RefCell<Logs>, s: &Scoring, e: &Event, cursor: Option<&Cursor>) {
    let now = logs.borrow().now();
    let mut e = e.clone();
    e.recorded_at = now;
    let rows = [Row::Event(e)];
    db.append(LogId::Observed, now, &rows, cursor).unwrap();
    logs.borrow_mut().stored(rows, cursor, s.handles());
}

#[test]
fn kept_logs_settle_after_every_record_as_the_whole_log_does() {
    let world = mixed_world();
    let (mut values, mut voids, mut corrected) = (0, 0, 0);
    for seed in 1..=10_u64 {
        let s = mixed(&world);
        let db = Folder::new("kept");
        let mut draw = Draw(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut whole = Whole::default();
        let mut made: Vec<Event> = Vec::new();
        let mut now = mon("09:00");
        // Five syncs of a dozen steps, each over logs read at its start.
        for sync in 0..5 {
            now = now.plus(hours(*draw.one(&[1, 5, 30])));
            let logs = RefCell::new(Logs::read(&*db, now, s.handles()).unwrap());
            for step in 0..12 {
                let cursor = draw
                    .one_in(3)
                    .then(|| cursor(draw.one(&SOURCES), now.plus(hours(-(draw.below(8) as i64)))));
                if draw.one_in(8) {
                    db.append(LogId::Observed, now, &[], cursor.as_ref())
                        .unwrap();
                    logs.borrow_mut().stored([], cursor.as_ref(), s.handles());
                } else {
                    let e = record(&mut draw, made.len(), now, &made);
                    mixed(&world)
                        .with_logs(&logs)
                        .open(&*db, &e, now, &Any)
                        .unwrap();
                    store(&db, &logs, &s, &e, cursor.as_ref());
                    made.push(e);
                }
                s.settle_from(&*db, &mut logs.borrow_mut(), None).unwrap();
                whole.settle(&db, &s, now);
                let at = format!("log {seed}, sync {sync}, step {step}");
                let logs = logs.borrow();
                assert_eq!(stands(&logs), whole.0, "{at}");
                // What is kept is what the store holds.
                let stored = Ledger::read(&*db, now).unwrap();
                assert_eq!(logs.ledger().rows(), stored.rows(), "{at}");
            }
        }
        for (found, _) in whole.0.values() {
            match found {
                Resolved::Value(_) => values += 1,
                Resolved::Void(_) => voids += 1,
            }
        }
        corrected += Ledger::read(&*db, now).unwrap().corrections().len();
    }
    // The logs reach every kind of end, or the comparison says little.
    println!("{values} values, {voids} voids, {corrected} corrections");
    assert!(
        values > 100 && voids > 100 && corrected > 10,
        "{values} values, {voids} voids, {corrected} corrections"
    );
}

#[test]
fn a_late_record_about_someone_else_that_joins_two_threads_settles_the_reply_between_them() {
    let world = mixed_world();
    let s = mixed(&world);
    let db = Folder::new("joined");
    let now = mon("15:00");
    let logs = RefCell::new(Logs::read(&*db, now, s.handles()).unwrap());
    let in_thread = |mut e: Event, thread: &str| {
        let thread = Value::Text(thread.into());
        e.fields.insert("thread_id".into(), thread);
        e
    };
    // You write to Maya; Dan answers in the thread, and Maya answers Dan. Dan's message,
    // which is about nobody but Dan, comes in last.
    let request = in_thread(sent("request", mon("10:00"), "mail", MAYA), "boats");
    let dans = in_thread(received("dans", mon("11:00"), "mail", DAN), "boats");
    let answer = in_thread(received("answer", mon("12:00"), "mail", MAYA), "dans");
    let mut found = Vec::new();
    for e in [request, answer, dans] {
        mixed(&world)
            .with_logs(&logs)
            .open(&*db, &e, now, &Any)
            .unwrap();
        store(&db, &logs, &s, &e, None);
        s.settle_from(&*db, &mut logs.borrow_mut(), None).unwrap();
        let logs = logs.borrow();
        let by_reply = |f: &&kernel::ledger::Forecast| f.question.settle.is_none();
        let forecasts = logs.ledger().forecasts().iter().filter(by_reply);
        found.push(
            forecasts
                .filter_map(|f| logs.ledger().current(&f.id).map(|s| s.cites.clone()))
                .collect::<Vec<_>>(),
        );
    }
    let answered = vec![vec![EventId::new("answer")]; 3];
    assert_eq!(found, [vec![], vec![], answered]);
}

#[test]
fn a_read_in_progress_ends_where_the_whole_log_does_and_corrects_nothing_on_the_way() {
    let world = mixed_world();
    let mut settled = 0;
    for seed in 1..=15_u64 {
        let s = mixed(&world);
        let db = Folder::new("coming");
        let mut draw = Draw(seed.wrapping_mul(0xD1B5_4A32_D192_ED03));
        // Every source was read past all of it before this old mail turned up.
        let now = mon("09:00").plus(days(60));
        for source in SOURCES {
            read_to(&db, source, now, now);
        }
        let mut batch: Vec<Event> = Vec::new();
        for n in 0..40 {
            let around = mon("09:00").plus(hours(2 * n as i64));
            let e = record(&mut draw, n, around, &[]);
            batch.push(e);
        }
        batch.sort_by_key(|e| e.at);
        // No message answers one dated after it. If a wrong clock says so, nothing joins
        // the two until the later one is read, and what it changes is corrected then.
        let dates: BTreeMap<String, Time> =
            batch.iter().map(|e| (e.id.to_string(), e.at)).collect();
        for e in &mut batch {
            if let Some(Value::Text(thread)) = e.fields.get("thread_id")
                && dates.get(thread).is_some_and(|&above| above > e.at)
            {
                e.fields.remove("thread_id");
            }
        }
        let logs = RefCell::new(Logs::read(&*db, now, s.handles()).unwrap());
        for (i, e) in batch.iter().enumerate() {
            mixed(&world)
                .with_logs(&logs)
                .open(&*db, e, now, &Any)
                .unwrap();
            store(&db, &logs, &s, e, None);
            let coming = batch.get(i + 1).map(|e| e.at);
            s.settle_from(&*db, &mut logs.borrow_mut(), coming).unwrap();
        }
        let logs = logs.into_inner();
        let mut whole = Whole::default();
        whole.settle(&db, &s, now);
        assert_eq!(stands(&logs), whole.0, "log {seed}");
        assert_eq!(logs.ledger().corrections(), vec![], "log {seed}");
        settled += whole.0.len();
    }
    println!("{settled} settled");
    assert!(settled > 400, "{settled} settled");
}
