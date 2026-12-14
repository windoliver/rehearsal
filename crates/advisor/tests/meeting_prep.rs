//! Before a meeting on your calendar (#136): a check-in lists, for each person in it you
//! have records with, their asks you have not answered, open promises in both
//! directions, and open situations where raising it at the meeting is a choice.
//!
//! On the people pack's invented world and fortnight, an invented calendar and invented
//! mail, with the real advisor, commitments and delivery. Time zone UTC, batches at
//! 08:30, 13:00 and 17:30. No test calls a model: the promises are the findings a stored
//! extraction would give.

mod situation_support;
mod support;

use advisor::delivery::{
    CheckIn, CheckInKind, CheckInState, Config, Delivery, Nudge, NudgeKind, NudgeState, Silent,
};
use advisor::situations::Advisor;
use commitments::extract::FoundKind;
use commitments::records::Record;
use commitments::{Commitments, Extraction, Found};
use jiff::tz::TimeZone;
use kernel::api::{LogId, Row, Store};
use kernel::engine::World;
use kernel::nouns::{EntityId, Event, EventId, EventType, Span, Time, Value};
use scoring::observe::Handles;
use situation_support::*;
use store::Db;
use support::t;

const YOU: &str = "sam@example.com";
const MAYA: &str = "maya@example.invalid";
const TOMAS: &str = "tomas@example.invalid";
/// Someone on the invite you have no records with.
const LEE: &str = "lee@example.invalid";

fn utc() -> Config {
    Config {
        zone: TimeZone::UTC,
        review: None,
        ..Config::default()
    }
}

/// The people pack's invented world, with the address an invite names Tomas by.
fn people() -> World {
    let mut w = world();
    w.entities
        .get_mut(&tomas())
        .unwrap()
        .keys
        .insert("email".into(), TOMAS.into());
    w
}

/// Monday 16 March at 10:00.
fn monday_ten() -> Time {
    t("2026-03-16T10:00:00Z")
}

/// The batch before it: Monday at 08:30.
fn its_batch() -> Time {
    t("2026-03-16T08:30:00Z")
}

/// Store an event in the observed log, no earlier than the last thing stored.
fn store(db: &Db, mut e: Event) -> Event {
    let last: i64 = db
        .read_sql(|c| {
            c.query_row(
                "SELECT max(coalesce((SELECT max(recorded_at) FROM observed), 0),
                            coalesce((SELECT max(recorded_at) FROM cursors), 0))",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    e.recorded_at = Time(e.at.0.max(last));
    db.append(
        LogId::Observed,
        e.recorded_at,
        &[Row::Event(e.clone())],
        None,
    )
    .unwrap();
    e
}

/// A meeting on the invented calendar, as an importer stores it (§10, type `event`),
/// last changed at `changed`.
fn meeting(
    db: &Db,
    id: &str,
    title: &str,
    start: Time,
    organiser: &str,
    attendees: &[&str],
    changed: Time,
) -> Event {
    let text = |s: &str| Value::Text(s.to_owned());
    store(
        db,
        Event {
            id: EventId::new(id),
            kind: EventType::new("event"),
            at: changed,
            recorded_at: changed,
            entities: Vec::new(),
            fields: [
                ("sender_id", text(organiser)),
                ("title", text(title)),
                ("start", text(&start.to_string())),
                ("end", text(&start.plus(Span(3_600)).to_string())),
                ("all_day", Value::Bool(false)),
                ("attendees", text(&serde_json::json!(attendees).to_string())),
                ("responses", text("{}")),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            content_key: None,
            supersedes: None,
            deleted: false,
            erased: false,
        },
    )
}

/// A new version of a calendar record with `status`, as a changed invite is stored.
fn with_status(db: &Db, of: &Event, id: &str, status: &str, at: Time) -> Event {
    let mut e = of.clone();
    e.id = EventId::new(id);
    e.at = at;
    e.supersedes = Some(of.id.clone());
    e.fields
        .insert("status".into(), Value::Text(status.to_owned()));
    store(db, e)
}

/// The record deleted at its source.
fn deleted(db: &Db, of: &Event, id: &str, at: Time) -> Event {
    let mut e = of.clone();
    e.id = EventId::new(id);
    e.at = at;
    e.supersedes = Some(of.id.clone());
    e.deleted = true;
    store(db, e)
}

/// A message in the invented mailbox.
fn mail(db: &Db, id: &str, from: &str, to: &str, at: Time, body: &str) -> Event {
    let text = |s: &str| Value::Text(s.to_owned());
    store(
        db,
        Event {
            id: EventId::new(id),
            kind: EventType::new("message"),
            at,
            recorded_at: at,
            entities: Vec::new(),
            fields: [
                ("sender_id", text(from)),
                (
                    "recipients",
                    text(&serde_json::json!({"to": [to], "cc": []}).to_string()),
                ),
                ("body_text", text(body)),
                ("is_from_self", Value::Bool(from == YOU)),
                ("thread_id", text(id)),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            content_key: None,
            supersedes: None,
            deleted: false,
            erased: false,
        },
    )
}

/// A promise a stored extraction finds, made by its author to its recipient.
fn found(sentence: &str, what: &str, due: Option<&str>) -> Found {
    Found {
        sentence: sentence.into(),
        what: what.into(),
        owner: "author".into(),
        to: "recipient".into(),
        due: due.map(str::to_owned),
        kind: FoundKind::Other,
        confidence: 0.95,
        same_as: None,
    }
}

/// Keep what a stored extraction found in `message`, and confirm the first `confirmed`
/// of the items; the rest stay in "maybe".
fn promises(db: &Db, world: &World, message: &Event, found: Vec<Found>, confirmed: usize) {
    let people = Handles::of_world(world);
    let c = Commitments::open(db).unwrap();
    let applied = c
        .apply(
            &Record::of(1, message.clone()),
            &Extraction {
                found,
                label: "test".into(),
            },
            &people,
            message.at,
        )
        .unwrap();
    for id in applied.items.iter().take(confirmed) {
        c.confirm(id, None, &people, message.at).unwrap();
    }
}

fn before_meetings(d: &Delivery<'_>) -> Vec<CheckIn> {
    d.check_ins()
        .unwrap()
        .into_iter()
        .filter(|c| c.kind == CheckInKind::BeforeMeeting)
        .collect()
}

/// The nudges that deliver a check-in before a meeting.
fn meeting_nudges(d: &Delivery<'_>) -> Vec<Nudge> {
    let ids: Vec<String> = before_meetings(d).into_iter().map(|c| c.id).collect();
    d.nudges()
        .unwrap()
        .into_iter()
        .filter(|n| n.kind == NudgeKind::CheckIn && ids.contains(&n.of))
        .collect()
}

fn titled<'a>(all: &'a [CheckIn], title: &str) -> Vec<&'a CheckIn> {
    all.iter()
        .filter(|c| c.meeting.as_ref().is_some_and(|m| m.title == title))
        .collect()
}

/// Sentence 1. Before the weekly planning meeting, one check-in lists Maya, its
/// organiser: what you owe her and what she owes you; and Tomas: his ask of 3 March,
/// unanswered. Lee, with no records, is left out; so are Maya's answered ask, a promise
/// still in "maybe", and her situation, whose choices do not include raising it at the
/// meeting. The situation about the meeting itself, which can be raised there, is listed.
#[test]
fn before_a_meeting_a_check_in_lists_what_is_open_with_each_person_in_it() {
    let db = fresh("meeting-lists");
    let world = people();
    let now = raised();
    let to_maya = mail(
        &db,
        "m-venue",
        YOU,
        MAYA,
        now,
        "I'll send you the venue list by Wednesday.",
    );
    let from_maya = mail(
        &db,
        "m-plan",
        MAYA,
        YOU,
        now.plus(Span(60)),
        "I'll review the rollout plan, and maybe the budget too.",
    );
    promises(
        &db,
        &world,
        &to_maya,
        vec![found(
            "I'll send you the venue list by Wednesday.",
            "send the venue list",
            Some("2026-03-18"),
        )],
        1,
    );
    promises(
        &db,
        &world,
        &from_maya,
        vec![
            found(
                "I'll review the rollout plan",
                "review the rollout plan",
                None,
            ),
            found("and maybe the budget too", "review the budget", None),
        ],
        1,
    );
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    let cutover = advisor
        .describe(
            "should the storage cutover move a week",
            Some(&EntityId::new("planning")),
            now,
        )
        .unwrap();
    advisor
        .describe("waiting on maya", Some(&EntityId::new("maya")), now)
        .unwrap();
    meeting(
        &db,
        "cal-planning",
        "Weekly planning",
        monday_ten(),
        MAYA,
        &[YOU, TOMAS, LEE],
        now,
    );

    let d = Delivery::new(&db, &world, utc()).unwrap();
    d.tick(&templates(), &Silent, its_batch()).unwrap();
    let all = before_meetings(&d);
    let [c] = all.as_slice() else {
        panic!("one check-in for the one meeting: {all:#?}");
    };
    let m = c.meeting.as_ref().expect("it carries the meeting");
    assert_eq!(m.event.as_str(), "cal-planning");
    assert_eq!(
        (m.title.as_str(), m.start),
        ("Weekly planning", monday_ten())
    );
    assert_eq!(m.series, Some(EntityId::new("planning")));
    assert_eq!((c.fires_at, c.due), (its_batch(), monday_ten()));

    let who: Vec<&str> = m.people.iter().map(|p| p.entity.as_str()).collect();
    assert_eq!(who, ["maya", "tomas"], "{m:#?}");
    let what = |list: &[advisor::delivery::Promise]| -> Vec<String> {
        list.iter().map(|p| p.what.clone()).collect()
    };
    let maya = &m.people[0];
    assert!(maya.asks.is_empty(), "her ask was answered: {maya:#?}");
    assert_eq!(what(&maya.you_owe), ["send the venue list"]);
    assert_eq!(maya.you_owe[0].due, Some(t("2026-03-18T23:59:59Z")));
    assert_eq!(
        what(&maya.owed_to_you),
        ["review the rollout plan"],
        "one in \"maybe\" is not open"
    );
    assert!(
        maya.to_raise.is_empty(),
        "her situation offers no choice to raise it at the meeting: {maya:#?}"
    );
    let tomas = &m.people[1];
    let asks: Vec<&str> = tomas.asks.iter().map(|a| a.event.as_str()).collect();
    assert_eq!(asks, ["ev-06"], "his ask of 3 March, unanswered");
    assert!(tomas.you_owe.is_empty() && tomas.owed_to_you.is_empty());

    let raise: Vec<(&str, &str)> = m
        .to_raise
        .iter()
        .map(|r| (r.situation.as_str(), r.choice.as_str()))
        .collect();
    assert_eq!(raise, [(cutover.id.as_str(), "people/meeting_raise")]);

    for said in [
        "Weekly planning",
        "send the venue list",
        "review the rollout plan",
        "should the storage cutover move a week",
    ] {
        assert!(c.text.contains(said), "{said:?} in {:?}", c.text);
    }
    for left_out in ["lee", "review the budget", "waiting on maya"] {
        assert!(!c.text.contains(left_out), "{left_out:?} in {:?}", c.text);
    }
}

/// Sentence 1. An ask read off a message (#127) is both an event and an item you owe. It
/// is listed once, as her ask, with what she asked for; a promise you made stays under
/// what you owe.
#[test]
fn an_ask_read_off_a_message_is_listed_once_with_what_was_asked() {
    let db = fresh("meeting-ask");
    let world = people();
    let now = raised();
    let to_maya = mail(
        &db,
        "m-venue",
        YOU,
        MAYA,
        now,
        "I'll send you the venue list by Wednesday.",
    );
    promises(
        &db,
        &world,
        &to_maya,
        vec![found(
            "I'll send you the venue list by Wednesday.",
            "send the venue list",
            Some("2026-03-18"),
        )],
        1,
    );
    let asked_at = now.plus(Span(60));
    mail(
        &db,
        "m-ask",
        MAYA,
        YOU,
        asked_at,
        "Could you send me the cedar survey notes?",
    );
    Advisor::new(&db, &world, templates())
        .unwrap()
        .pass(asked_at.plus(Span(60)))
        .unwrap();
    let item = Commitments::open(&db)
        .unwrap()
        .all()
        .unwrap()
        .into_iter()
        .find(|i| i.record.as_str() == "m-ask")
        .expect("the pass keeps her ask as an item you owe");
    meeting(
        &db,
        "cal-planning",
        "Weekly planning",
        monday_ten(),
        MAYA,
        &[YOU],
        asked_at,
    );

    let d = Delivery::new(&db, &world, utc()).unwrap();
    d.tick(&templates(), &Silent, its_batch()).unwrap();
    let [c] = before_meetings(&d).try_into().unwrap();
    let maya = &c.meeting.as_ref().unwrap().people[0];
    let asks: Vec<(Time, Option<&str>)> = maya
        .asks
        .iter()
        .map(|a| (a.at, a.what.as_deref()))
        .collect();
    assert_eq!(asks, [(asked_at, Some(item.what.as_str()))], "{maya:#?}");
    let owed: Vec<&str> = maya.you_owe.iter().map(|p| p.what.as_str()).collect();
    assert_eq!(owed, ["send the venue list"], "her ask is not listed twice");
    assert_eq!(c.text.matches(&item.what).count(), 1, "{:?}", c.text);
}

/// Sentence 3. It goes out in the batch before the meeting, not before, and once. It is
/// a check-in: of four situations raised that morning, the daily limit still lets three
/// out, and the check-in goes out besides.
#[test]
fn it_goes_out_in_the_batch_before_the_meeting_and_takes_no_place_in_the_daily_limit() {
    let db = fresh("meeting-batch");
    let world = people();
    meeting(
        &db,
        "cal-planning",
        "Weekly planning",
        monday_ten(),
        MAYA,
        &[YOU, TOMAS],
        raised(),
    );
    let d = Delivery::new(&db, &world, utc()).unwrap();

    // Sunday's last batch: Monday's meeting is not prepared yet.
    let sunday = t("2026-03-15T17:30:00Z");
    d.tick(&templates(), &Silent, sunday).unwrap();
    assert!(before_meetings(&d).is_empty(), "too early on Sunday");

    let morning = t("2026-03-16T08:00:00Z");
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    for who in ["maya", "tomas", "storage", "planning"] {
        advisor
            .describe(
                &format!("waiting on {who}"),
                Some(&EntityId::new(who)),
                morning,
            )
            .unwrap();
    }
    let ticked = d.tick(&templates(), &Silent, morning).unwrap();
    assert!(
        ticked.delivered.batch.is_none(),
        "08:00 is not a batch time"
    );
    assert!(before_meetings(&d).is_empty(), "not before its batch");

    let ticked = d.tick(&templates(), &Silent, its_batch()).unwrap();
    let batch = ticked.delivered.batch.expect("08:30 is a batch time");
    let [c] = before_meetings(&d).try_into().unwrap();
    let n = d.nudge(NudgeKind::CheckIn, &c.id).unwrap().unwrap();
    assert_eq!(n.state, NudgeState::Delivered, "{batch:?}");
    assert_eq!(n.batch, Some(its_batch()));
    assert!(!n.counts, "a check-in takes no place in the daily limit");
    let situations = |state: NudgeState| {
        d.nudges()
            .unwrap()
            .into_iter()
            .filter(|n| n.kind == NudgeKind::Situation && n.state == state)
            .count()
    };
    assert_eq!(
        (
            situations(NudgeState::Delivered),
            situations(NudgeState::Waiting)
        ),
        (3, 1),
        "{batch:?}"
    );
    let board = d.board(its_batch()).unwrap();
    assert!(board.check_ins.iter().any(|b| b.id == c.id), "{board:?}");

    d.tick(&templates(), &Silent, its_batch().plus(Span(300)))
        .unwrap();
    assert_eq!(before_meetings(&d).len(), 1, "once");
}

/// Sentence 2. When nothing is open with anyone in a meeting, no check-in is made, and
/// nothing is delivered. Someone in a meeting with nothing open is left out of its list.
#[test]
fn with_nothing_open_no_check_in_is_made_and_no_one_empty_is_listed() {
    let db = fresh("meeting-nothing-open");
    let world = people();
    // Maya's one ask was answered, and nothing else is open with her; Lee has no records.
    meeting(
        &db,
        "cal-maya",
        "Maya and Sam",
        monday_ten(),
        MAYA,
        &[YOU, LEE],
        raised(),
    );
    meeting(
        &db,
        "cal-storage",
        "Storage catch-up",
        t("2026-03-16T11:00:00Z"),
        MAYA,
        &[YOU, TOMAS],
        raised(),
    );
    let d = Delivery::new(&db, &world, utc()).unwrap();
    d.tick(&templates(), &Silent, its_batch()).unwrap();

    let all = before_meetings(&d);
    assert!(titled(&all, "Maya and Sam").is_empty(), "{all:#?}");
    let [c] = titled(&all, "Storage catch-up").try_into().unwrap();
    let who: Vec<&str> = c
        .meeting
        .as_ref()
        .unwrap()
        .people
        .iter()
        .map(|p| p.entity.as_str())
        .collect();
    assert_eq!(who, ["tomas"], "Maya, with nothing open, is left out");
    let delivered: Vec<String> = meeting_nudges(&d).into_iter().map(|n| n.of).collect();
    assert_eq!(
        delivered,
        std::slice::from_ref(&c.id),
        "nothing for the meeting with nothing open"
    );
}

/// Sentence 3. A cancelled meeting delivers nothing: one stored as cancelled, one
/// deleted at its source and one cancelled by a later version before its batch make no
/// check-in. One cancelled after its check-in went out closes it, and it leaves the
/// check-ins on Today.
#[test]
fn a_cancelled_meeting_delivers_nothing() {
    let db = fresh("meeting-cancelled");
    let world = people();
    let before = t("2026-03-16T07:00:00Z");
    let sync = meeting(
        &db,
        "cal-sync",
        "Storage sync",
        monday_ten(),
        TOMAS,
        &[YOU],
        raised(),
    );
    with_status(
        &db,
        &sync,
        "cal-sync-2",
        "cancelled",
        raised().plus(Span(60)),
    );
    let planning = meeting(
        &db,
        "cal-planning",
        "Weekly planning",
        monday_ten(),
        MAYA,
        &[YOU, TOMAS],
        raised(),
    );
    deleted(&db, &planning, "cal-planning-gone", before);
    let cutover = meeting(
        &db,
        "cal-cutover",
        "Cutover review",
        t("2026-03-16T11:00:00Z"),
        TOMAS,
        &[YOU],
        raised(),
    );
    with_status(&db, &cutover, "cal-cutover-2", "CANCELLED", before);
    let budget = meeting(
        &db,
        "cal-budget",
        "Budget review",
        t("2026-03-16T15:00:00Z"),
        TOMAS,
        &[YOU],
        raised(),
    );

    let d = Delivery::new(&db, &world, utc()).unwrap();
    d.tick(&templates(), &Silent, its_batch()).unwrap();
    assert!(before_meetings(&d).is_empty(), "{:#?}", before_meetings(&d));
    assert!(
        meeting_nudges(&d).is_empty(),
        "nothing of a cancelled meeting is delivered"
    );

    // Budget review at 15:00 goes out at 13:00, and is cancelled at 13:30.
    let one = t("2026-03-16T13:00:00Z");
    d.tick(&templates(), &Silent, one).unwrap();
    let [c] = before_meetings(&d).try_into().unwrap();
    assert_eq!(c.meeting.as_ref().unwrap().event, budget.id);
    assert_eq!(
        d.nudge(NudgeKind::CheckIn, &c.id).unwrap().unwrap().state,
        NudgeState::Delivered
    );
    with_status(
        &db,
        &budget,
        "cal-budget-2",
        "cancelled",
        one.plus(Span(1_800)),
    );
    let later = one.plus(Span(2_100));
    d.tick(&templates(), &Silent, later).unwrap();
    let c = d.check_in(&c.id).unwrap();
    assert_eq!(c.state, CheckInState::Closed, "{c:#?}");
    assert_eq!(
        c.note.as_deref(),
        Some("the meeting was cancelled or moved")
    );
    let board = d.board(later).unwrap();
    assert!(
        board.check_ins.iter().all(|b| b.id != c.id),
        "it leaves the check-ins on Today: {board:?}"
    );
}
