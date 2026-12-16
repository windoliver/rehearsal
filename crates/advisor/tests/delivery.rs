//! Check-ins and delivery (package 4.6) on a real data folder, the people pack's invented
//! world, and the real advisor and commitments. Time zone UTC unless a test says
//! otherwise. No test calls a model, and nothing is sent anywhere: the notifier records
//! what it would show.

mod situation_support;
mod support;

use std::cell::RefCell;

use advisor::delivery::links::{ITEM_DUE, item_templates};
use advisor::delivery::{
    CheckIn, CheckInKind, CheckInState, Config, Delivery, Note, Notify, NudgeKind, NudgeState,
    Silent, clock,
};
use advisor::situations::{APP_SOURCE, Advisor, Cue, Situation, State, Stop, UNDO_FOR};
use commitments::extract::FoundKind;
use commitments::records::{Author, Record};
use commitments::{Commitments, Extraction, Found, Party, People, State as ItemState};
use jiff::tz::TimeZone;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::{Resolved, SettledBy};
use kernel::nouns::{EntityId, Event, Span, Time, Value};
use kernel::questions::VoidReason;
use scoring::calendar::WorkingHours;
use scoring::ledger::Ledger;
use situation_support::*;
use store::Db;
use support::t;

const HOUR: Span = Span(3_600);

fn utc() -> Config {
    Config {
        zone: TimeZone::UTC,
        review: None,
        ..Config::default()
    }
}

/// Records each note it would show.
#[derive(Default)]
struct Recorded(RefCell<Vec<Note>>);

impl Notify for Recorded {
    fn send(&self, note: &Note) -> Result<(), String> {
        self.0.borrow_mut().push(note.clone());
        Ok(())
    }
}

fn situation_nudges(d: &Delivery<'_>, state: NudgeState) -> Vec<String> {
    d.nudges()
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NudgeKind::Situation && n.state == state)
        .map(|n| n.of)
        .collect()
}

fn of_kind(d: &Delivery<'_>, kind: CheckInKind) -> Vec<CheckIn> {
    d.check_ins()
        .unwrap()
        .into_iter()
        .filter(|c| c.kind == kind)
        .collect()
}

fn ledger_rows(db: &Db, now: Time) -> Vec<Row> {
    db.read(LogId::Ledger, &Cut { recorded_at: now })
        .unwrap()
        .rows
}

fn observed(db: &Db, now: Time) -> Vec<Event> {
    db.read(LogId::Observed, &Cut { recorded_at: now })
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Event(e) => Some(e),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Done when 2: the daily limit

/// Done when 2. With four situations due on one day, three are delivered and the fourth
/// waits in "later". A check-in due that day is delivered as well.
#[test]
fn of_four_situations_due_on_one_day_three_go_out_and_the_fourth_waits_in_later() {
    let db = fresh("four-on-one-day");
    let world = world();
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    let now = raised();
    let mut raised_ids = Vec::new();
    for who in ["maya", "tomas", "storage", "planning"] {
        let s = advisor
            .describe(&format!("waiting on {who}"), Some(&EntityId::new(who)), now)
            .unwrap();
        raised_ids.push(s.id);
    }
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let batch_time = t("2026-03-13T13:00:00Z");
    let ticked = d.tick(&templates(), &Silent, batch_time).unwrap();
    let batch = ticked.delivered.batch.expect("13:00 is a batch time");

    let delivered = situation_nudges(&d, NudgeState::Delivered);
    let waiting = situation_nudges(&d, NudgeState::Waiting);
    assert_eq!(delivered.len(), 3, "{batch:?}");
    assert_eq!(waiting.len(), 1, "{batch:?}");
    let board = d.board(batch_time).unwrap();
    assert_eq!(
        board.later.iter().map(|n| n.of.clone()).collect::<Vec<_>>(),
        waiting,
        "the fourth waits in later"
    );
    // The fourth is the one due last: "later" is ordered by due time.
    let due = |id: &str| advisor.situation(id).unwrap().deadline;
    assert!(delivered.iter().all(|id| due(id) <= due(&waiting[0])));

    let check_ins: Vec<_> = d
        .nudges()
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NudgeKind::CheckIn)
        .collect();
    assert!(!check_ins.is_empty(), "a check-in is due that day");
    assert!(
        check_ins.iter().all(|n| n.state == NudgeState::Delivered),
        "check-ins do not count toward the limit: {check_ins:?}"
    );
    assert!(
        raised_ids
            .iter()
            .all(|id| delivered.contains(id) || waiting.contains(id))
    );
}

/// Anything due today or tomorrow comes anyway, as one grouped line, and does not use
/// up the limit.
#[test]
fn what_is_due_within_a_day_bypasses_the_limit_as_one_grouped_line() {
    let db = Db::create(&support::scratch("grouped")).unwrap();
    let world = world();
    let d = Delivery::new(
        &db,
        &world,
        Config {
            daily_limit: 1,
            ..utc()
        },
    )
    .unwrap();
    let now = t("2026-03-09T07:00:00Z");
    let far = t("2026-03-20T12:00:00Z");
    let tomorrow = t("2026-03-10T15:00:00Z");
    d.queue(NudgeKind::Situation, "far-1", now, far, true, now)
        .unwrap();
    d.queue(NudgeKind::Situation, "far-2", now, far, true, now)
        .unwrap();
    d.queue(NudgeKind::Situation, "soon-1", now, tomorrow, true, now)
        .unwrap();
    d.queue(NudgeKind::Situation, "soon-2", now, tomorrow, true, now)
        .unwrap();

    let batch = d
        .deliver(&Silent, t("2026-03-09T08:30:00Z"))
        .unwrap()
        .batch
        .unwrap();
    assert_eq!(batch.grouped, vec!["situation:soon-1", "situation:soon-2"]);
    assert_eq!(batch.delivered, vec!["situation:far-1"]);
    assert_eq!(batch.later, vec!["situation:far-2"]);
}

// ---------------------------------------------------------------------------
// Build 5: nothing after its date

/// Build 5. Nothing is delivered after its date. What was not delivered in time is
/// listed as missed.
#[test]
fn a_server_off_past_a_date_lists_it_as_missed_and_never_delivers_it_late() {
    let db = Db::create(&support::scratch("missed")).unwrap();
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let monday = t("2026-03-09T07:00:00Z");
    d.queue(
        NudgeKind::Situation,
        "survey",
        monday,
        t("2026-03-10T12:00:00Z"),
        true,
        monday,
    )
    .unwrap();
    d.queue(
        NudgeKind::CheckIn,
        "the-day-before",
        monday,
        t("2026-03-10T00:00:00Z"),
        false,
        monday,
    )
    .unwrap();

    // The server was off from Monday morning to Wednesday.
    let back = d.deliver(&Silent, t("2026-03-11T09:00:00Z")).unwrap();
    assert_eq!(
        back.missed,
        vec!["check_in:the-day-before", "situation:survey"]
    );
    let batch = back.batch.expect("one catch-up batch");
    assert!(batch.delivered.is_empty() && batch.grouped.is_empty());
    assert_eq!(
        d.board(t("2026-03-11T09:00:00Z"))
            .unwrap()
            .missed
            .iter()
            .map(|n| n.of.as_str())
            .collect::<Vec<_>>(),
        ["the-day-before", "survey"]
    );
}

// ---------------------------------------------------------------------------
// Build 6: batches and catch-up

/// Build 6. Batches run at 08:30, 13:00 and 17:30 in the machine's time zone; a server
/// that was down runs one batch, not one per time it missed.
#[test]
fn batches_run_at_the_batch_times_in_the_zone_and_catch_up_once() {
    let zone = TimeZone::get("America/New_York").unwrap();
    let db = Db::create(&support::scratch("zone")).unwrap();
    let world = world();
    let d = Delivery::new(
        &db,
        &world,
        Config {
            zone: zone.clone(),
            ..utc()
        },
    )
    .unwrap();
    let monday = jiff::civil::date(2026, 3, 9);
    let start = clock::at(&zone, monday, 6 * 60);
    // The first start catches up on Sunday's last batch.
    let first = d.deliver(&Silent, start).unwrap().batch.unwrap();
    assert_eq!(
        first.slot,
        clock::at(&zone, jiff::civil::date(2026, 3, 8), 17 * 60 + 30)
    );
    d.queue(
        NudgeKind::Situation,
        "a",
        start,
        t("2026-03-25T12:00:00Z"),
        true,
        start,
    )
    .unwrap();

    let half_past_eight = clock::at(&zone, monday, 8 * 60 + 30);
    assert_eq!(
        half_past_eight,
        t("2026-03-09T12:30:00Z"),
        "08:30 in New York"
    );
    assert!(
        d.deliver(&Silent, Time(half_past_eight.0 - 60))
            .unwrap()
            .batch
            .is_none()
    );
    let batch = d.deliver(&Silent, half_past_eight).unwrap().batch.unwrap();
    assert_eq!(batch.slot, half_past_eight);
    assert_eq!(batch.delivered, vec!["situation:a"]);

    // Down from Monday 08:31 to Tuesday 18:00: four batch times missed, one batch run.
    let tuesday_evening = clock::at(&zone, jiff::civil::date(2026, 3, 10), 18 * 60);
    let caught_up = d.deliver(&Silent, tuesday_evening).unwrap().batch.unwrap();
    assert_eq!(
        caught_up.slot,
        clock::at(&zone, jiff::civil::date(2026, 3, 10), 17 * 60 + 30)
    );
    assert!(
        d.deliver(&Silent, Time(tuesday_evening.0 + 60))
            .unwrap()
            .batch
            .is_none()
    );
}

// ---------------------------------------------------------------------------
// Done when 5: notifications

/// Done when 5. With notifications off, nothing is sent to the operating system. On,
/// one note per batch, with counts and nothing from a record.
#[test]
fn with_notifications_off_nothing_is_sent_to_the_operating_system() {
    for on in [false, true] {
        let db = Db::create(&support::scratch("notify")).unwrap();
        let world = world();
        let d = Delivery::new(
            &db,
            &world,
            Config {
                notifications: on,
                ..utc()
            },
        )
        .unwrap();
        let now = t("2026-03-09T07:00:00Z");
        d.queue(
            NudgeKind::Situation,
            "secret-plan",
            now,
            t("2026-03-09T20:00:00Z"),
            true,
            now,
        )
        .unwrap();
        let shown = Recorded::default();
        let batch = d
            .deliver(&shown, t("2026-03-09T08:30:00Z"))
            .unwrap()
            .batch
            .unwrap();
        assert_eq!(batch.grouped.len(), 1);
        let notes = shown.0.borrow();
        if on {
            assert_eq!(notes.len(), 1, "on: one note");
            assert!(!notes[0].body.contains("secret"), "{:?}", notes[0]);
        } else {
            assert!(notes.is_empty(), "off: nothing is sent: {notes:?}");
            assert!(!batch.notified);
        }
    }
}

// ---------------------------------------------------------------------------
// Builds 1 to 3, 9: check-ins, the question, the answer

/// Tomas's situation, a choice taken at `at`, and the check-in that comes back when its
/// forecasts are due.
fn after_a_choice(name: &str, choice: &str) -> (Db, Situation, Time) {
    let db = shown(name);
    let world = world();
    let took = raised().plus(HOUR);
    let s = {
        let advisor = Advisor::new(&db, &world, templates()).unwrap();
        let s = the_situation(&advisor);
        advisor.take(&s.id, choice, took).unwrap()
    };
    (db, s, took)
}

fn committed_due(db: &Db, s: &Situation, now: Time) -> Time {
    let ledger = Ledger::read(db, now).unwrap();
    s.committed
        .iter()
        .map(|id| {
            ledger
                .forecasts()
                .iter()
                .find(|f| &f.id == id)
                .unwrap()
                .question
                .due
        })
        .max()
        .unwrap()
}

/// Builds 1 and 2. After a choice you took, the app comes back when the forecast window
/// closes, shows what it forecast beside what happened, and asks one question with
/// fixed answers about the forecast no record settled.
#[test]
fn after_a_choice_it_comes_back_when_the_window_closes_and_asks_what_no_record_shows() {
    let (db, s, took) = after_a_choice("after-choice", "people/person_send_now");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let closes = committed_due(&db, &s, took);

    d.tick(&[], &Silent, Time(closes.0 - 60)).unwrap();
    assert!(
        of_kind(&d, CheckInKind::AfterChoice).is_empty(),
        "not before the window closes"
    );

    d.tick(&[], &Silent, closes.plus(Span(60))).unwrap();
    let [c] = of_kind(&d, CheckInKind::AfterChoice).try_into().unwrap();
    assert_eq!(c.fires_at, closes);
    assert_eq!(c.situation.as_deref(), Some(s.id.as_str()));
    assert_eq!(
        c.compared.len(),
        s.committed.len(),
        "every committed forecast"
    );
    assert!(
        c.compared
            .iter()
            .all(|x| !x.said.is_empty() && x.happened.is_none())
    );
    let q = c.question.expect("no record shows a result, so it asks");
    assert!(q.forecast.as_ref().is_some_and(|f| s.committed.contains(f)));
    assert!(q.answers.len() >= 2, "fixed answers: {:?}", q.answers);
}

/// Done when 3. A check-in question left unanswered voids its forecast after 3 days,
/// with the reason "unanswered", and nothing else changes.
#[test]
fn a_question_left_unanswered_three_days_voids_its_forecast_and_nothing_else() {
    let (db, s, took) = after_a_choice("unanswered", "people/person_send_now");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let asked = committed_due(&db, &s, took).plus(Span(60));
    d.tick(&[], &Silent, asked).unwrap();
    let [c] = of_kind(&d, CheckInKind::AfterChoice).try_into().unwrap();
    let forecast = c.question.as_ref().unwrap().forecast.clone().unwrap();

    let before = Time(asked.0 + 3 * 86_400 - 60);
    d.tick(&[], &Silent, before).unwrap();
    assert_eq!(d.check_in(&c.id).unwrap().state, CheckInState::Open);
    let rows_before = ledger_rows(&db, before);
    let situation_before = Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .situation(&s.id)
        .unwrap();

    let after = Time(asked.0 + 3 * 86_400 + 60);
    d.tick(&[], &Silent, after).unwrap();
    let c = d.check_in(&c.id).unwrap();
    assert_eq!(c.state, CheckInState::Void);
    assert_eq!(c.note.as_deref(), Some("unanswered"));
    let ledger = Ledger::read(&db, after).unwrap();
    let settled = ledger.current(&forecast).expect("the forecast is settled");
    assert_eq!(settled.found, Resolved::Void(VoidReason::Unanswered));
    assert_eq!(
        scoring::ledger::void_named(&VoidReason::Unanswered),
        "unanswered"
    );

    // Nothing else changes: one row more, for that forecast; the situation as it was.
    let rows_after = ledger_rows(&db, after);
    assert_eq!(rows_after.len(), rows_before.len() + 1);
    assert!(matches!(rows_after.last(), Some(Row::Resolution(r)) if r.forecast == forecast));
    for other in s.committed.iter().filter(|f| **f != forecast) {
        assert!(ledger.current(other).is_none(), "{other} is untouched");
    }
    let situation_after = Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .situation(&s.id)
        .unwrap();
    assert_eq!(situation_after, situation_before);
}

/// Builds 2 and 9. `answer` takes one of the fixed answers. The answer is stored as an
/// observed event from "you, in the app", and it settles the forecast, by you, scored.
#[test]
fn an_answer_is_an_observed_event_from_you_in_the_app_and_settles_the_forecast() {
    let (db, s, took) = after_a_choice("answer", "people/person_send_now");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let asked = committed_due(&db, &s, took).plus(Span(60));
    d.tick(&[], &Silent, asked).unwrap();
    let [c] = d.questions(asked).unwrap().try_into().unwrap();
    let q = c.question.clone().unwrap();
    let forecast = q.forecast.clone().unwrap();

    let now = asked.plus(HOUR);
    assert!(
        d.answer(&c.id, "perhaps", now).is_err(),
        "only a fixed answer"
    );
    let answer = q.answers[0].clone();
    let done = d.answer(&c.id, &answer, now).unwrap();
    assert_eq!(done.state, CheckInState::Answered);
    assert!(d.answer(&c.id, &answer, now).is_err(), "answered once");

    let event = observed(&db, now)
        .into_iter()
        .find(|e| Some(&e.id) == done.answer_event.as_ref())
        .expect("the answer is in the observed log");
    assert_eq!(event.kind.as_str(), advisor::delivery::checkins::ANSWERED);
    assert_eq!(event.fields["source"], Value::Text(APP_SOURCE.into()));
    assert_eq!(event.fields["answer"], Value::Text(answer.clone()));
    assert_eq!(event.entities, vec![s.subject.clone()]);

    let ledger = Ledger::read(&db, now).unwrap();
    let settled = ledger.current(&forecast).unwrap();
    assert_eq!(settled.found, Resolved::Value(Value::Text(answer)));
    assert_eq!(settled.by, SettledBy::You);
    assert_eq!(settled.cites, vec![event.id]);
    assert!(ledger.score_of(&settled.id).is_some(), "scored");
}

/// Build 1. Before a date: the comparison, or a rehearsal, offered one working day
/// ahead; too late once the date's day begins.
#[test]
fn before_a_date_it_is_offered_one_working_day_ahead() {
    let zone = TimeZone::UTC;
    let working = Config::default().working_days;
    // Due Monday 16 March: offered from Friday, the working day before.
    let (fires, cutoff) = clock::before_date(&zone, &working, t("2026-03-16T10:00:00Z"));
    assert_eq!(fires, t("2026-03-13T00:00:00Z"));
    assert_eq!(cutoff, t("2026-03-16T00:00:00Z"));

    let db = fresh("before-date");
    let world = world();
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    let s = advisor
        .describe("waiting on maya", Some(&EntityId::new("maya")), raised())
        .unwrap();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    d.tick(&[], &Silent, raised()).unwrap();
    let [c] = of_kind(&d, CheckInKind::BeforeDate).try_into().unwrap();
    let (fires, cutoff) = clock::before_date(&zone, &working, s.deadline);
    assert_eq!(
        (c.fires_at.max(s.raised_at), c.due),
        (fires.max(s.raised_at), cutoff)
    );
    assert_eq!(c.situation, Some(s.id));
}

/// Build 3. A plan record fires its check-in at its cue, and lapses at its expiry.
#[test]
fn a_plan_fires_at_its_cue_and_lapses_at_its_expiry() {
    let (db, s, took) = after_a_choice("plan", "people/person_ask_them");
    let world = world();
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    let expires = took.plus(Span(3 * 86_400));
    let plan = advisor
        .plan(
            &s.id,
            Cue::After(Span(86_400)),
            "did Tomas say when?",
            expires,
            took,
        )
        .unwrap();
    let d = Delivery::new(&db, &world, utc()).unwrap();

    d.tick(&[], &Silent, Time(plan.when.0 - 60)).unwrap();
    assert!(
        of_kind(&d, CheckInKind::Plan).is_empty(),
        "not before its cue"
    );
    d.tick(&[], &Silent, plan.when.plus(Span(60))).unwrap();
    let [c] = of_kind(&d, CheckInKind::Plan).try_into().unwrap();
    assert_eq!((c.fires_at, c.due), (plan.when, plan.expires));
    assert_eq!(c.text, "did Tomas say when?");
    assert_eq!(c.question.as_ref().unwrap().answers, ["yes", "no"]);

    d.tick(&[], &Silent, expires.plus(Span(60))).unwrap();
    assert_eq!(d.check_in(&c.id).unwrap().state, CheckInState::Lapsed);
}

/// Issue #255, sentences 2 and 5: on the day a stop line names, the plan check-in asks it
/// once, and none is asked before. Your answer is saved on that check-in, which names the
/// decision and the stop line it asks.
#[test]
fn a_stop_line_is_asked_once_on_its_day_and_not_before() {
    let db = shown("stop");
    let world = world();
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    let s = the_situation(&advisor);
    let took = raised().plus(HOUR);
    let on =
        clock::start_of(&TimeZone::UTC, clock::date(&TimeZone::UTC, took)).plus(Span(2 * 86_400));
    let stop = Stop {
        line: "Tomas has not replied by Friday".into(),
        on,
    };
    advisor
        .take_with(&s.id, "people/person_ask_them", Some(&stop), took)
        .unwrap();
    let d = Delivery::new(&db, &world, utc()).unwrap();

    d.tick(&[], &Silent, took.plus(HOUR)).unwrap();
    d.tick(&[], &Silent, Time(on.0 - 60)).unwrap();
    assert!(
        of_kind(&d, CheckInKind::Plan).is_empty(),
        "none before its day"
    );
    d.tick(&[], &Silent, on.plus(Span(60))).unwrap();
    d.tick(&[], &Silent, on.plus(HOUR)).unwrap();
    let [c] = of_kind(&d, CheckInKind::Plan).try_into().unwrap();
    assert_eq!(c.fires_at, on);
    assert_eq!(c.situation.as_deref(), Some(s.id.as_str()));
    let q = c.question.clone().unwrap();
    assert!(
        q.text.contains("Tomas has not replied by Friday"),
        "{}",
        q.text
    );
    assert_eq!(q.answers, ["yes", "no"]);
    assert!(d.questions(on.plus(HOUR)).unwrap().contains(&c), "asked");

    let done = d.answer(&c.id, "yes", on.plus(HOUR)).unwrap();
    assert_eq!(
        (done.state, done.answer.as_deref()),
        (CheckInState::Answered, Some("yes"))
    );
    let [kept] = advisor.plans().unwrap().try_into().unwrap();
    assert!(kept.is_stop());
    assert_eq!(done.plan.as_deref(), Some(kept.id.as_str()));
    assert_eq!(advisor.decisions().unwrap()[0].stop, Some(stop));
    let event = observed(&db, on.plus(HOUR))
        .into_iter()
        .find(|e| Some(&e.id) == done.answer_event.as_ref())
        .expect("the answer is in the observed log");
    assert_eq!(event.fields["answer"], Value::Text("yes".into()));
}

/// Issue #255: a stop line is not asked in the ten minutes its choice can be undone, and
/// it goes with the choice when undone.
#[test]
fn a_stop_line_waits_out_the_undo_window_and_goes_with_an_undone_choice() {
    let db = shown("stop-undo");
    let world = world();
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    let s = the_situation(&advisor);
    let took = raised().plus(HOUR);
    let today = clock::start_of(&TimeZone::UTC, clock::date(&TimeZone::UTC, took));
    let stop = Stop {
        line: "Tomas has not replied by tonight".into(),
        on: today,
    };
    let d = Delivery::new(&db, &world, utc()).unwrap();
    advisor
        .take_with(&s.id, "people/person_ask_them", Some(&stop), took)
        .unwrap();
    d.tick(&[], &Silent, took.plus(Span(5 * 60))).unwrap();
    assert!(
        of_kind(&d, CheckInKind::Plan).is_empty(),
        "it can still be undone"
    );
    advisor.undo(&s.id, took.plus(Span(9 * 60))).unwrap();
    d.tick(&[], &Silent, took.plus(UNDO_FOR).plus(HOUR))
        .unwrap();
    assert!(
        of_kind(&d, CheckInKind::Plan).is_empty(),
        "undone with its choice"
    );

    let again = took.plus(HOUR).plus(HOUR);
    advisor
        .take_with(&s.id, "people/person_ask_them", Some(&stop), again)
        .unwrap();
    d.tick(&[], &Silent, again.plus(UNDO_FOR).plus(Span(60)))
        .unwrap();
    let [c] = of_kind(&d, CheckInKind::Plan).try_into().unwrap();
    assert_eq!(c.fires_at, again.plus(UNDO_FOR));
}

/// Build 7. The weekly review runs Monday at 09:00 unless moved or switched off, in a
/// fixed order: what was forecast, what happened, what changes, with the week's one
/// proposal, which you approve or decline.
#[test]
fn the_weekly_review_runs_in_its_fixed_order_with_the_weeks_proposal() {
    let db = shown("review");
    let world = world();
    let monday = t("2026-03-16T09:00:00Z");
    let learn = learn::Learn::open(&db).unwrap();
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO learn_proposals
                 (id, week, change, reason, state, current, candidate, accepted_on, at)
             VALUES ('wp-1', ?1, '{\"to\": \"card_fields\", \"fields\": [\"load\"]}',
                     'replies run late when load is high', 'proposed', 0.21, 0.18, 12, ?2)",
            [scoring::calibrate::week_of(monday).0, monday.0 - 3_600],
        )
    })
    .unwrap();

    let off = Delivery::new(
        &db,
        &world,
        Config {
            review: None,
            ..utc()
        },
    )
    .unwrap();
    off.tick(&[], &Silent, monday.plus(Span(60))).unwrap();
    assert!(
        of_kind(&off, CheckInKind::Review).is_empty(),
        "switched off"
    );

    let d = Delivery::new(
        &db,
        &world,
        Config {
            review: Some((0, 9 * 60)),
            ..utc()
        },
    )
    .unwrap();
    d.tick(&[], &Silent, Time(monday.0 - 60)).unwrap();
    let last_week: Vec<_> = of_kind(&d, CheckInKind::Review);
    assert!(last_week.iter().all(|c| c.fires_at < monday));
    d.tick(&[], &Silent, monday.plus(Span(60))).unwrap();
    let c = of_kind(&d, CheckInKind::Review)
        .into_iter()
        .find(|c| c.fires_at == monday)
        .expect("Monday 09:00");
    let review = c.review.clone().unwrap();
    assert!(!review.forecast.is_empty(), "the week's forecasts");
    let text = review.text();
    let order =
        ["What was forecast", "What happened", "What changes"].map(|h| text.find(h).unwrap());
    assert!(order[0] < order[1] && order[1] < order[2], "{text}");
    assert_eq!(review.changes.as_ref().unwrap().id, "wp-1");
    assert_eq!(c.question.as_ref().unwrap().answers, ["approve", "decline"]);

    d.answer(&c.id, "decline", monday.plus(HOUR)).unwrap();
    assert_eq!(
        learn.weekly_proposal(monday).unwrap().unwrap().state,
        learn::proposal::State::Declined
    );

    // Moved to Wednesday at 10:00.
    let moved = Delivery::new(
        &db,
        &world,
        Config {
            review: Some((2, 10 * 60)),
            ..utc()
        },
    )
    .unwrap();
    moved.tick(&[], &Silent, t("2026-03-18T10:01:00Z")).unwrap();
    assert!(
        of_kind(&moved, CheckInKind::Review)
            .iter()
            .any(|c| c.fires_at == t("2026-03-18T10:00:00Z"))
    );
}

// ---------------------------------------------------------------------------
// Build 8 and Done when 4: items and situations

/// The people a world knows, by entity id.
struct Known;

impl People for Known {
    fn entity(&self, handle: &str) -> Option<EntityId> {
        ["tomas", "maya"]
            .contains(&handle)
            .then(|| EntityId::new(handle))
    }
}

/// Build 8. The first step of a choice you took becomes an action item; "do nothing"
/// has none. Issue #268: not while the choice can still be undone.
#[test]
fn the_first_step_of_a_choice_you_took_becomes_an_action_item() {
    for (choice, makes) in [
        ("people/person_send_now", true),
        ("people/person_do_nothing", false),
    ] {
        let (db, s, took) = after_a_choice("first-step", choice);
        let world = world();
        let d = Delivery::new(&db, &world, utc()).unwrap();
        let hours = WorkingHours::office(TimeZone::UTC);
        let early = d.link(&templates(), &hours, took.plus(Span(60))).unwrap();
        assert!(early.items.is_empty(), "{choice} can still be undone");
        let now = took.plus(UNDO_FOR).plus(Span(60));
        let linked = d.link(&templates(), &hours, now).unwrap();
        assert_eq!(linked.items.len(), usize::from(makes), "{choice}");
        let again = d.link(&templates(), &hours, now.plus(Span(300))).unwrap();
        assert!(again.items.is_empty(), "once");
        if !makes {
            continue;
        }
        let item = Commitments::open(&db)
            .unwrap()
            .all()
            .unwrap()
            .into_iter()
            .find(|i| i.id == linked.items[0])
            .unwrap();
        assert_eq!(item.owner, Party::You);
        assert_eq!(item.to.entity(), Some(&s.subject));
        assert_eq!(item.state, ItemState::Open, "you said so in the app");
        assert_eq!(item.due, Some(s.deadline));
        let about = &world.schema.choices[&kernel::nouns::ChoiceTemplateId::new(choice)].about;
        assert_eq!(&item.what, about);
    }
}

/// An open action item you owe Tomas, due Monday 16 March.
fn an_item_for_tomas(db: &Db, now: Time) -> String {
    let message = sent_to_tomas(
        db,
        "m-deck",
        t("2026-03-12T10:00:00Z"),
        "I'll send the deck by Monday",
    );
    let record = Record {
        seq: 1,
        event: message,
        source: "mail".into(),
        thread: None,
        author: Author::You,
        to: vec!["tomas".into()],
        text: "I'll send the deck by Monday".into(),
    };
    let found = Found {
        sentence: "I'll send the deck by Monday".into(),
        what: "send the deck".into(),
        owner: "author".into(),
        to: "recipient".into(),
        due: Some("2026-03-16".into()),
        kind: FoundKind::Other,
        confidence: 0.95,
        same_as: None,
    };
    let c = Commitments::open(db).unwrap();
    let applied = c
        .apply(
            &record,
            &Extraction {
                found: vec![found],
                label: "test".into(),
            },
            &Known,
            now,
        )
        .unwrap();
    let id = applied.items[0].clone();
    c.confirm(&id, None, &Known, now).unwrap();
    id
}

fn item_situations(db: &Db, world: &kernel::engine::World) -> Vec<Situation> {
    Advisor::new(db, world, Vec::new())
        .unwrap()
        .situations()
        .unwrap()
        .into_iter()
        .filter(|s| s.trigger.starts_with(ITEM_DUE))
        .collect()
}

/// Done when 4 and Build 8. A late item raises one situation, not one per sync, and
/// none again once that one is decided.
#[test]
fn a_late_item_raises_one_situation_not_one_per_sync() {
    let db = fresh("late-item");
    let world = world();
    let hours = WorkingHours::office(TimeZone::UTC);
    an_item_for_tomas(&db, t("2026-03-12T10:05:00Z"));
    let d = Delivery::new(&db, &world, utc()).unwrap();
    assert!(
        item_templates(&templates())
            .iter()
            .any(|t| t.about.as_str() == "people/person")
    );

    // Late from Tuesday: one sync every 5 minutes.
    let mut now = t("2026-03-17T09:00:00Z");
    let sync = |now: Time| {
        read_to(&db, now, now);
        d.link(&templates(), &hours, now).unwrap()
    };
    for _ in 0..4 {
        sync(now);
        now = now.plus(Span(300));
    }
    let [s] = item_situations(&db, &world).try_into().unwrap();
    assert_eq!(s.subject, EntityId::new("tomas"));
    assert!(s.state.pending());

    Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .take(&s.id, "people/person_send_now", now)
        .unwrap();
    for _ in 0..4 {
        now = now.plus(Span(300));
        sync(now);
    }
    let all = item_situations(&db, &world);
    assert_eq!(all.len(), 1, "one situation, not one per sync: {all:#?}");
    assert_eq!(all[0].state, State::Acted);
}

#[test]
fn first_launch_does_not_deliver_a_week_before_the_folder_existed() {
    let db = fresh("no-backdated-review");
    let world = world();
    let d = Delivery::new(
        &db,
        &world,
        Config {
            review: Some((0, 540)),
            ..utc()
        },
    )
    .unwrap();
    d.tick(&[], &Silent, t("2026-03-15T13:00:00Z")).unwrap();
    assert!(of_kind(&d, CheckInKind::Review).is_empty());
}
