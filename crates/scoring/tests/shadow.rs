//! Sentences 1, 2 and 9 of the issue, and "done when" 6: a forecast opens on a message
//! you send, or on a dated event a pack declares, never on the reply; it sees only
//! records dated before the stimulus and stored by its commit; a late or backfilled
//! record opens forecasts in the backtest ledger only, and adds nothing to the live track
//! record.

mod support;

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kernel::ledger::Origin;
use kernel::nouns::{EntityId, Event, EventId, EventType, QuestionTemplateId, Value};
use scoring::calendar::{Calendars, Window, WorkingHours};
use scoring::ledger::{Ledger, Status};
use scoring::{Engine, OpenRule, Scoring};
use support::*;

fn ledger(db: &Folder) -> Ledger {
    Ledger::read(&db.db, kernel::nouns::Time::LATEST).unwrap()
}

#[test]
fn a_message_you_send_opens_a_forecast_and_the_reply_opens_none() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("send-opens");
    let stub = Stub::saying(0.7);

    // Someone the world does not model opens nothing.
    let (opened, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m0", mon("09:30"), "chat", "stranger"),
        mon("09:30"),
    );
    assert!(opened.is_empty());

    let (opened, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    assert_eq!(opened.len(), 1);
    let o = &opened[0];
    assert!(o.live);
    assert_eq!(o.forecast.origin, Origin::Shadow);
    assert_eq!(o.forecast.question.template.as_str(), CHAT_REPLY);
    assert_eq!(o.forecast.question.subject.as_str(), MAYA);
    assert_eq!(o.forecast.question.opened, mon("10:00"));
    assert_eq!(o.forecast.question.due, mon("14:00"), "4 working hours");
    assert_eq!(o.forecast.committed_at, mon("10:00"));

    // Her reply opens nothing, and answers the forecast.
    let (opened, settled) = deliver(
        &db,
        &s,
        &stub,
        &received("r1", mon("11:30"), "chat", MAYA),
        mon("11:30"),
    );
    assert!(opened.is_empty(), "never on the reply");
    assert_eq!(settled.resolved, 1);
    let l = ledger(&db);
    assert_eq!(l.forecasts().len(), 1);
    let row = &l.rows()[0];
    assert_eq!(row.status, Status::Value(Value::Text("yes".into())));
    assert_eq!(row.cites, vec![EventId::new("r1")]);
}

#[test]
fn the_same_record_twice_opens_one_forecast() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("twice");
    let stub = Stub::saying(0.7);
    let m1 = sent("m1", mon("10:00"), "chat", MAYA);
    assert_eq!(deliver(&db, &s, &stub, &m1, mon("10:00")).0.len(), 1);
    assert!(deliver(&db, &s, &stub, &m1, mon("10:05")).0.is_empty());
    assert_eq!(forecasts(&db).len(), 1);
}

#[test]
fn a_dated_event_a_pack_declares_opens_its_question_and_the_engine_forecasts_it() {
    let (_pack, world) = toy();
    let forms = toy_forms();
    let rules = vec![OpenRule {
        on: EventType::new("_toy/fill_request"),
        when: BTreeMap::new(),
        via: Vec::new(),
        opens: QuestionTemplateId::new("_toy/filled_by-v1"),
        window: Window::Horizon,
        plays: None,
    }];
    let s = Scoring::new(
        &world,
        rules,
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
    let db = Folder::new("pack-event");
    let at = mon("09:00");
    let request = Event {
        id: EventId::new("req-1"),
        kind: EventType::new("_toy/fill_request"),
        at,
        recorded_at: at,
        entities: vec![EntityId::new("pump-1")],
        fields: BTreeMap::from([(
            "seen_via".to_owned(),
            Value::Text(r#"[{"source":"plant","account_id":"a","native_id":"req-1"}]"#.into()),
        )]),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    };
    let (opened, _) = deliver(&db, &s, &engine, &request, at);
    assert_eq!(opened.len(), 1);
    let f = &opened[0].forecast;
    assert_eq!(f.question.subject.as_str(), "pump-1");
    assert_eq!(f.question.due, mon("15:00"), "the template's six hours");
    // The pump starts four times in five, after one to eight hours: about 0.57 within six.
    let p = p_yes(&f.distribution);
    assert!((0.45..0.70).contains(&p), "p(yes) = {p}");
}

#[test]
fn a_forecast_sees_only_records_dated_before_the_stimulus_and_beliefs_as_they_stood() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("hindsight");

    deliver(
        &db,
        &s,
        &Stub::saying(0.5),
        &received("r-before", mon("08:00"), "chat", MAYA),
        mon("08:00"),
    );
    belief(&db, 1, MAYA, "as it stood", mon("08:00"), mon("08:30"));
    deliver(
        &db,
        &s,
        &Stub::saying(0.5),
        &received("r-after", mon("10:30"), "chat", MAYA),
        mon("10:30"),
    );
    // Written after the stimulus, though it claims to hold from 08:00.
    belief(&db, 2, MAYA, "written later", mon("08:00"), mon("10:45"));

    // The message you sent at 10:00 is synced at 11:00.
    let stub = Stub::saying(0.6);
    let (opened, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("11:00"),
    );
    let shown = stub.shown.borrow();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].records, vec![EventId::new("r-before")]);
    assert_eq!(shown[0].beliefs, vec![Value::Text("as it stood".into())]);
    assert_eq!(shown[0].frame.as_of, mon("10:00"));
    assert_eq!(shown[0].frame.recorded_at, mon("11:00"));
    assert_eq!(opened[0].forecast.committed_at, mon("11:00"));
}

#[test]
fn a_late_or_backfilled_record_opens_in_the_backtest_ledger_and_adds_nothing_live() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("backfill");
    let stub = Stub::saying(0.3);

    let (live, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m-live", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    assert!(live[0].live);

    // Last month's import: its window closed long ago.
    let (old, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m-old", t("2026-02-02T10:00:00Z"), "chat", DAN),
        mon("10:05"),
    );
    assert!(!old[0].live);
    assert_eq!(old[0].forecast.origin, Origin::Backtest);

    // Synced late: Priya's reply is already stored when your message comes in.
    deliver(
        &db,
        &s,
        &stub,
        &received("p-reply", mon("10:40"), "chat", PRIYA),
        mon("10:40"),
    );
    let (late, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m-late", mon("10:20"), "chat", PRIYA),
        mon("10:50"),
    );
    assert!(!late[0].live);
    assert_eq!(late[0].forecast.origin, Origin::Backtest);

    // Synced late, with no answer yet: a later message to Dan is already stored.
    deliver(
        &db,
        &s,
        &stub,
        &sent("d-later", mon("11:00"), "chat", DAN),
        mon("11:00"),
    );
    let (behind, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("d-earlier", mon("10:30"), "chat", DAN),
        mon("11:05"),
    );
    assert!(!behind[0].live);
    assert_eq!(behind[0].forecast.origin, Origin::Backtest);

    read_to(&db, "chat", mon("16:00"), mon("16:00"));
    s.settle(&db.db, mon("16:00")).unwrap();

    let l = ledger(&db);
    assert!(
        l.rows().iter().all(|r| r.score.is_some()),
        "backtests are scored too"
    );
    // Only the two sent and stored in order count: Maya's, and the later one to Dan.
    let record = l
        .track_record(&live[0].forecast.frame.setup.digest())
        .unwrap();
    assert_eq!((record.forecasts, record.scored), (2, 2));
    assert_eq!(l.summary(mon("16:00"), 7).scored, 2);
}
