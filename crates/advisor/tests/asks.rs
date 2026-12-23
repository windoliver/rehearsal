//! Issue #127: an unanswered request surfaces from real mail and chat. Each test names
//! the numbered acceptance sentence of #127 it checks. Real components throughout: the
//! people pack, a data folder, the advisor's pass, commitments and delivery. The one
//! model is in this process and answers from stored replies. Every name, address and
//! text here is invented.

mod situation_support;
mod support;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use advisor::delivery::{CheckInKind, Config, Delivery, Nudge, NudgeKind, Silent};
use advisor::situations::asks::{self, ByGateway};
use advisor::situations::{Advisor, State};
use advisor::triggers;
use commitments::Commitments;
use commitments::extract::NoPeople;
use gateway::{Dialect, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier};
use jiff::tz::TimeZone;
use kernel::api::{Call, LogId, ModelError, ModelPort, Reply, Row, Store};
use kernel::engine::World;
use kernel::nouns::{EntityId, Event, EventId, Span, Time, Value};
use scoring::calendar::WorkingHours;
use serde_json::json;
use situation_support::{read_to, record, templates, world};
use store::Db;
use support::{scratch, t};

const UNANSWERED: &str = "people/unanswered_ask-v1";
const NO_REPLY: &str = "people/no_reply-v1";
const YOU: &str = "sam@example.invalid";
const MAYA: &str = "maya@example.invalid";
const TOMAS: &str = "tomas";
const DAN: &str = "dan@example.invalid";
const HOUR: Span = Span(3_600);

/// A Monday morning, two weeks after the fixtures' fortnight.
fn start() -> Time {
    t("2026-03-30T09:00:00Z")
}

/// Once the two-day window after `start` has closed.
fn closed() -> Time {
    start().plus(Span(2 * 86_400)).plus(HOUR)
}

/// A new data folder with nothing in its observed log.
fn empty(name: &str) -> Db {
    Db::create(&scratch(name)).expect("a new data folder")
}

fn advisor<'a>(db: &'a Db, world: &'a World) -> Advisor<'a> {
    Advisor::new(db, world, templates()).unwrap()
}

/// A message as a mail importer stores it, read for the account `YOU`.
fn message(
    db: &Db,
    id: &str,
    at: Time,
    from: &str,
    to: &[&str],
    thread: &str,
    body: &str,
) -> Event {
    record(
        db,
        id,
        "message",
        at,
        &[],
        &[
            ("sender_id", Value::Text(from.into())),
            (
                "recipients",
                Value::Text(json!({"to": to, "cc": []}).to_string()),
            ),
            ("thread_id", Value::Text(thread.into())),
            ("body_text", Value::Text(body.into())),
            ("is_from_self", Value::Bool(from == YOU)),
            (
                "seen_via",
                Value::Text(
                    json!([{"source": "mail", "account_id": YOU, "native_id": id}]).to_string(),
                ),
            ),
        ],
    )
}

/// A message as a chat's importer stores it: a reply under a message is in a thread that
/// has that message's id.
fn in_chat(db: &Db, id: &str, at: Time, from: &str, to: &[&str], thread: &str, body: &str) {
    let recipients = json!({"to": to, "cc": []}).to_string();
    let seen = json!([{"source": "chat", "account_id": YOU, "native_id": id}]).to_string();
    let channel = thread.split('/').next().unwrap();
    record(
        db,
        id,
        "message",
        at,
        &[],
        &[
            ("sender_id", Value::Text(from.into())),
            ("recipients", Value::Text(recipients)),
            ("thread_id", Value::Text(thread.into())),
            ("channel_id", Value::Text(channel.into())),
            ("body_text", Value::Text(body.into())),
            ("is_from_self", Value::Bool(from == YOU)),
            ("seen_via", Value::Text(seen)),
        ],
    );
}

/// The people events the app read off the records, as of `now`.
fn read_off(db: &Db, kind: &str, now: Time) -> Vec<Event> {
    let (events, _) = triggers::observed(db, now).unwrap();
    events
        .into_iter()
        .filter(|e| e.kind.as_str() == kind)
        .collect()
}

/// The record each of these events cites.
fn cited(events: &[Event]) -> Vec<String> {
    let mut out: Vec<String> = events
        .iter()
        .map(|e| {
            e.fields
                .get("record")
                .and_then(Value::as_text)
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    out.sort();
    out
}

fn names(ids: &[&str]) -> Vec<EntityId> {
    ids.iter().map(|i| EntityId::new(*i)).collect()
}

fn hours() -> WorkingHours {
    WorkingHours::office(TimeZone::UTC)
}

/// What the "You owe" list shows, in a few words each.
fn owed(db: &Db, now: Time) -> Vec<String> {
    let lists = Commitments::open(db).unwrap().lists(&hours(), now).unwrap();
    lists.you_owe.into_iter().map(|s| s.item.what).collect()
}

#[test]
fn sentence_1_the_rule_finds_an_ask_and_not_a_thank_you_a_notice_or_a_statement() {
    let ask = asks::by_rule(
        "Sam, can you send me the survey budget by Thursday? I need it for the review.",
    )
    .next()
    .expect("a request is an ask");
    assert_eq!(
        ask.sentence,
        "Sam, can you send me the survey budget by Thursday?"
    );
    assert_eq!(ask.by, asks::By::Rule);
    assert!(ask.confidence >= 0.8 && ask.confidence <= 1.0, "{ask:?}");
    assert!(
        asks::by_rule("Please send the river survey one section at a time.")
            .next()
            .is_some()
    );
    // A request needs no question mark.
    assert!(
        asks::by_rule("Could you send the cedar notes before Friday.")
            .next()
            .is_some()
    );
    assert!(
        asks::by_rule("When can we meet to go over the figures?")
            .next()
            .is_some()
    );

    for not_one in [
        "Thanks for the notes, that was really helpful.",
        "Thank you!",
        "The review moved to Friday at ten.",
        "Reminder: the building is closed on Monday. Please note the new hours.",
        "Please find the minutes attached. Let me know if you have any questions.",
        "Hope you had a good weekend! How are you?",
    ] {
        assert_eq!(asks::by_rule(not_one).next(), None, "{not_one}");
    }
    // An ask you made, quoted back in their reply, is not theirs.
    let quoted = "Done, the notes are in the folder.\n\n\
                  On Mon, 30 Mar 2026, Sam wrote:\n\
                  > Could you review the first section?";
    assert_eq!(asks::by_rule(quoted).next(), None);
    assert_eq!(
        asks::by_rule("Done.\n> Could you review the first section?").next(),
        None
    );
}

#[test]
fn sentence_1_5_and_6_an_ask_is_owed_at_once_and_raises_a_situation_when_its_window_closes() {
    let db = empty("ask-owed");
    let world = world();
    let a = advisor(&db, &world);
    let ask = message(
        &db,
        "m-ask",
        start(),
        MAYA,
        &[YOU],
        "budget",
        "Sam, can you send me the survey budget by Thursday? I need it for the review.",
    );
    message(
        &db,
        "m-thanks",
        start(),
        MAYA,
        &[YOU],
        "notes",
        "Thanks for the notes, that was really helpful.",
    );
    message(
        &db,
        "m-statement",
        start(),
        MAYA,
        &[YOU],
        "review",
        "The review moved to Friday at ten.",
    );
    message(
        &db,
        "m-notice",
        start(),
        MAYA,
        &[YOU],
        "building",
        "Reminder: the building is closed on Monday.",
    );
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    a.pass(early).unwrap();
    let asked = read_off(&db, "people/asked_you", early);
    assert_eq!(cited(&asked), ["m-ask"], "{asked:?}");
    let e = &asked[0];
    assert_eq!(e.entities, names(&["maya"]));
    assert_eq!(e.at, ask.at, "the clock starts at their ask");
    // 6: how it was recognised, and how sure, is kept with the event.
    assert_eq!(e.fields.get("how"), Some(&Value::Text("rule".into())));
    let sure = e
        .fields
        .get("confidence")
        .and_then(Value::as_number)
        .unwrap();
    assert!((0.8..=1.0).contains(&sure), "{sure}");

    // 5: listed at once as something you owe Maya, with the sentence it came from.
    let lists = Commitments::open(&db)
        .unwrap()
        .lists(&hours(), early)
        .unwrap();
    assert_eq!(lists.you_owe.len(), 1, "{lists:?}");
    let owed = &lists.you_owe[0].item;
    assert_eq!(owed.to.entity(), Some(&EntityId::new("maya")));
    assert!(owed.sentence.contains("survey budget"), "{owed:?}");
    // Issue #264: the day it names is its date, read from its text. It is still not a
    // promise of yours, so it carries no kept-by-date forecast.
    assert_eq!(
        (owed.due, owed.due_from_text, owed.p_kept),
        (Some(t("2026-04-02T23:59:59Z")), true, None),
        "an ask is not a promise of yours: its date is read from its text"
    );
    assert!(lists.maybe.is_empty(), "{lists:?}");
    // ...but no situation before the two-day window closes.
    assert!(a.situations().unwrap().is_empty());

    read_to(&db, closed(), closed());
    a.pass(closed()).unwrap();
    let all = a.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].trigger, UNANSWERED);
    assert_eq!(all[0].subject, EntityId::new("maya"));
    assert_eq!(all[0].raised_by.as_ref(), Some(&e.id));

    // Reading again adds nothing.
    a.pass(closed().plus(HOUR)).unwrap();
    assert_eq!(
        read_off(&db, "people/asked_you", closed().plus(HOUR)).len(),
        1
    );
    let lists = Commitments::open(&db)
        .unwrap()
        .lists(&hours(), closed())
        .unwrap();
    assert_eq!(lists.you_owe.len(), 1, "{lists:?}");
    assert_eq!(a.situations().unwrap().len(), 1);
}

/// Issue #200, acceptance 1 to 3: the title is kept as long as the decision is open, so
/// it states no age, and it starts with a capital letter.
#[test]
fn an_ask_from_seven_days_ago_is_not_titled_two_days_ago() {
    let db = empty("ask-week-old");
    let world = world();
    let a = advisor(&db, &world);
    message(
        &db,
        "m-ask",
        start(),
        MAYA,
        &[YOU],
        "budget",
        "Sam, can you send me the survey budget? I need it for the review.",
    );
    let now = start().plus(Span(7 * 86_400));
    read_to(&db, now, now);

    a.pass(now).unwrap();
    let all = a.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].trigger, UNANSWERED);
    assert_eq!(all[0].raised_by_at, Some(start()));
    let title = &all[0].text;
    assert!(!title.contains("two days"), "{title}");
    assert!(title.starts_with(char::is_uppercase), "{title}");
}

#[test]
fn sentence_2_your_message_in_the_conversation_answers_the_ask_and_nothing_is_raised() {
    let db = empty("ask-answered");
    let world = world();
    let a = advisor(&db, &world);
    message(
        &db,
        "m-ask",
        start(),
        MAYA,
        &[YOU],
        "budget",
        "Could you send me the survey budget?",
    );
    // A message to Maya about something else answers nothing.
    message(
        &db,
        "m-lunch",
        start().plus(HOUR),
        YOU,
        &[MAYA],
        "lunch",
        "Lunch on Friday?",
    );
    message(
        &db,
        "m-answer",
        start().plus(Span(3 * 3_600)),
        YOU,
        &[MAYA],
        "budget",
        "Here it is, attached.",
    );
    read_to(&db, closed(), closed());

    a.pass(closed()).unwrap();
    let answered = read_off(&db, "people/answered", closed());
    assert_eq!(cited(&answered), ["m-answer"], "{answered:?}");
    assert_eq!(answered[0].entities, names(&["maya"]));
    assert!(a.situations().unwrap().is_empty(), "the loop closed");
}

#[test]
fn sentence_2_what_you_send_and_their_reply_are_people_events_and_silence_raises_the_check_in() {
    let db = empty("sent-and-replied");
    let world = world();
    let a = advisor(&db, &world);
    message(
        &db,
        "m-to-tomas",
        start(),
        YOU,
        &[TOMAS],
        "draft",
        "Is the draft for Friday fine?",
    );
    message(
        &db,
        "m-to-maya",
        start(),
        YOU,
        &[MAYA],
        "notes",
        "Are my notes clear?",
    );
    message(
        &db,
        "m-maya-back",
        start().plus(HOUR),
        MAYA,
        &[YOU],
        "notes",
        "Thanks, I will read them today.",
    );
    read_to(&db, closed(), closed());

    a.pass(closed()).unwrap();
    let sent = read_off(&db, "people/message", closed());
    assert_eq!(cited(&sent), ["m-to-maya", "m-to-tomas"], "{sent:?}");
    let replied = read_off(&db, "people/replied", closed());
    assert_eq!(cited(&replied), ["m-maya-back"], "{replied:?}");
    assert_eq!(replied[0].entities, names(&["maya"]));
    // A thank-you is no ask.
    assert!(read_off(&db, "people/asked_you", closed()).is_empty());

    // The check-in trigger fires for Tomas, who did not reply, and not for Maya.
    let config = Config {
        zone: TimeZone::UTC,
        review: None,
        ..Config::default()
    };
    let d = Delivery::new(&db, &world, config).unwrap();
    d.fire_triggers(&templates(), closed()).unwrap();
    let fired: Vec<_> = d
        .check_ins()
        .unwrap()
        .into_iter()
        .filter(|c| c.kind == CheckInKind::Trigger)
        .collect();
    assert_eq!(fired.len(), 1, "{fired:?}");
    assert_eq!(fired[0].trigger.as_deref(), Some(NO_REPLY));
    assert_eq!(fired[0].subject, Some(EntityId::new("tomas")));
}

#[test]
fn sentence_3_in_a_group_an_ask_counts_only_when_it_names_or_mentions_you() {
    let db = empty("group");
    let world = world();
    let a = advisor(&db, &world);
    let group = [YOU, DAN];
    message(
        &db,
        "m-anyone",
        start(),
        MAYA,
        &group,
        "g1",
        "Can someone send the agenda?",
    );
    message(
        &db,
        "m-everyone",
        start(),
        MAYA,
        &group,
        "g2",
        "Could everyone send me their figures by Friday?",
    );
    message(
        &db,
        "m-dan",
        start(),
        MAYA,
        &group,
        "g3",
        "Dan, can you send the agenda?",
    );
    message(
        &db,
        "m-named",
        start(),
        MAYA,
        &group,
        "g4",
        "Sam, can you book the room for Thursday?",
    );
    message(
        &db,
        "m-mention",
        start(),
        MAYA,
        &group,
        "g5",
        "@sam could you check the figures?",
    );
    message(
        &db,
        "m-direct",
        start(),
        MAYA,
        &[YOU],
        "d1",
        "Can you send the agenda?",
    );
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    a.pass(early).unwrap();
    assert_eq!(
        cited(&read_off(&db, "people/asked_you", early)),
        ["m-direct", "m-mention", "m-named"]
    );
}

/// Outlook puts the earlier message under a reply with no ">" before its lines. Your own
/// question, quoted in their answer, was listed as one they ask of you.
#[test]
fn a_question_outlook_quotes_under_a_reply_is_not_asked_again() {
    let db = empty("outlook-quote");
    let world = world();
    let a = advisor(&db, &world);
    let quoted = "From: Sam Lee <sam@example.invalid>\n\
                  Sent: Monday, March 30, 2026 9:00 AM\n\
                  To: Maya Quill <maya@example.invalid>\n\
                  Subject: Survey map\n\nIs the survey map done?";
    let reply = |id: &str, said: &str| {
        let body = format!("{said}\n\nMaya\n\n________________________________\n\n{quoted}");
        message(&db, id, start(), MAYA, &[YOU], id, &body);
    };
    reply("m-answer", "Yes, it is done.");
    reply("m-asks-back", "Yes. Can you print it?");
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    a.pass(early).unwrap();
    let asked = read_off(&db, "people/asked_you", early);
    assert_eq!(cited(&asked), ["m-asks-back"]);
    assert_eq!(owed(&db, early), ["Can you print it?"]);
}

/// Outlook writes where a link leads behind its words, and that is often longer than the
/// ask: the list showed the address and not what was asked.
#[test]
fn an_ask_in_a_mail_is_listed_without_the_address_behind_its_words() {
    let db = empty("link-in-an-ask");
    let world = world();
    let a = advisor(&db, &world);
    let address = format!("https://links.example.invalid/?url={}", "x".repeat(200));
    let body = format!("Can you read the plan<{address}> and send @Dan<mailto:{DAN}> a note?");
    message(&db, "m-link", start(), MAYA, &[YOU], "plan", &body);
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    a.pass(early).unwrap();
    assert_eq!(
        owed(&db, early),
        ["Can you read the plan and send @Dan a note?"]
    );
}

/// Issue #127, sentence 3, in a chat: a hand-in names the people a channel message
/// mentions, and gives no one when it mentions no one.
#[test]
fn an_ask_a_channel_message_puts_to_no_one_by_name_is_not_yours() {
    let db = empty("channel-ask");
    let world = world();
    let a = advisor(&db, &world);
    let in_channel = |id: &str, to: &[&str], body: &str| {
        in_chat(&db, id, start(), MAYA, to, id, body);
    };
    in_channel("G0/anyone", &[], "Should we move the upload to Tuesday?");
    in_channel("G0/named", &[], "Sam, can you move the upload?");
    in_channel(
        "G0/mentioned",
        &[YOU],
        "<@sam@example.invalid> can you check the upload?",
    );
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    a.pass(early).unwrap();
    assert_eq!(
        cited(&read_off(&db, "people/asked_you", early)),
        ["G0/mentioned", "G0/named"]
    );
}

/// Issue #270: the ask closes when a record answers it. The review that closes items runs
/// once a day, so a first import listed as owed everything you had answered already.
#[test]
fn an_ask_you_have_answered_is_not_listed_as_owed_after_the_pass_that_finds_it() {
    let db = empty("answered-at-once");
    let world = world();
    let a = advisor(&db, &world);
    let ask = "Could you send me the survey budget?";
    message(&db, "m-ask", start(), MAYA, &[YOU], "budget", ask);
    message(
        &db,
        "m-answer",
        start().plus(HOUR),
        YOU,
        &[MAYA],
        "budget",
        "Here it is, attached.",
    );
    message(
        &db,
        "m-open",
        start(),
        MAYA,
        &[YOU],
        "map",
        "Is the map done?",
    );
    let later = start().plus(Span(2 * 3_600));
    read_to(&db, later, later);

    a.pass(later).unwrap();
    assert_eq!(owed(&db, later), ["Is the map done?"]);
}

/// A chat files what is written under a message in a thread of its own. An answer there
/// closed the decision about an ask and left the ask on the list.
#[test]
fn an_answer_closes_an_ask_of_the_same_chat_in_a_thread_or_out_of_it() {
    let db = empty("chat-thread");
    let world = world();
    let a = advisor(&db, &world);
    let at = |hours: i64| start().plus(Span(hours * HOUR.0));
    let budget = "Could you send me the survey budget?";
    in_chat(&db, "D0/1", at(0), MAYA, &[YOU], "D0", budget);
    in_chat(&db, "D0/2", at(1), YOU, &[MAYA], "D0/1", "Here it is.");
    in_chat(&db, "D1/1", at(0), YOU, &[TOMAS], "D1", "The plan is out.");
    in_chat(
        &db,
        "D1/2",
        at(1),
        TOMAS,
        &[YOU],
        "D1/1",
        "Can you add dates?",
    );
    in_chat(&db, "D1/3", at(2), YOU, &[TOMAS], "D1", "Added.");
    // Another chat with Maya, which you have not answered.
    in_chat(
        &db,
        "D2/1",
        at(0),
        MAYA,
        &[YOU, DAN],
        "D2",
        "Sam, is the map done?",
    );
    read_to(&db, at(3), at(3));

    a.pass(at(3)).unwrap();
    assert_eq!(read_off(&db, "people/asked_you", at(3)).len(), 3);
    assert_eq!(owed(&db, at(3)), ["Sam, is the map done?"]);
}

/// What the source holds now in place of `was`: written over at `at`, or gone.
fn changed(db: &Db, was: &Event, at: Time, body: Option<&str>, now: Time) -> Event {
    let mut fields = was.fields.clone();
    if let Some(body) = body {
        fields.insert("body_text".into(), Value::Text(body.into()));
    }
    let e = Event {
        id: EventId::new(format!("{}-again", was.id)),
        at,
        recorded_at: now,
        supersedes: Some(was.id.clone()),
        deleted: body.is_none(),
        fields,
        ..was.clone()
    };
    db.append(LogId::Observed, now, &[Row::Event(e.clone())], None)
        .unwrap();
    e
}

/// The two messages came in again with later times. Your question was then later than the
/// copy of their reply that was read first, and was taken for your answer to it.
#[test]
fn your_message_loaded_again_with_a_later_time_answers_nothing_they_said_after_it() {
    let db = empty("loaded-again");
    let world = world();
    let a = advisor(&db, &world);
    let at = |hours: i64| start().plus(Span(hours * HOUR.0));
    let first = "Could you review the first section?";
    let theirs = "Please send the river survey one section at a time.";
    let one = message(&db, "m-one", at(0), YOU, &[MAYA], "survey", first);
    let two = message(&db, "m-two", at(5), MAYA, &[YOU], "survey", theirs);
    read_to(&db, at(6), at(6));
    a.pass(at(6)).unwrap();
    assert_eq!(owed(&db, at(6)), [theirs]);

    changed(&db, &one, at(24), Some(first), at(30));
    changed(&db, &two, at(29), Some(theirs), at(30));
    read_to(&db, at(30), at(30));
    a.pass(at(30)).unwrap();
    assert_eq!(owed(&db, at(30)), [theirs]);
    a.pass(at(31)).unwrap();
    assert_eq!(owed(&db, at(31)), [theirs]);

    message(
        &db,
        "m-three",
        at(32),
        YOU,
        &[MAYA],
        "survey",
        "Here is the first.",
    );
    read_to(&db, at(33), at(33));
    a.pass(at(33)).unwrap();
    assert_eq!(owed(&db, at(33)), Vec::<String>::new());
}

/// An ask follows its message: written over, it is listed once as it reads now, and it
/// leaves the list when the message asks nothing any more or is gone.
#[test]
fn an_ask_follows_its_message_when_that_is_edited_or_deleted() {
    let world = world();
    let budget = "Could you send me the survey budget?";
    let both = "Could you send me the survey budget and the map?";
    for (name, now, left) in [
        ("edited", Some(both), vec![both]),
        ("asks-nothing", Some("I found the survey budget."), vec![]),
        ("gone", None, vec![]),
    ] {
        let db = empty(name);
        let a = advisor(&db, &world);
        let was = message(&db, "m-ask", start(), MAYA, &[YOU], "budget", budget);
        let early = start().plus(HOUR);
        read_to(&db, early, early);
        a.pass(early).unwrap();
        assert_eq!(owed(&db, early), [budget], "{name}");

        let later = early.plus(HOUR);
        changed(&db, &was, start(), now, later);
        read_to(&db, later, later);
        a.pass(later).unwrap();
        assert_eq!(owed(&db, later), left, "{name}");
    }
}

/// The list led with what was asked longest ago.
#[test]
fn the_list_leads_with_the_next_date_and_then_the_newest_ask() {
    let db = empty("newest-first");
    let world = world();
    let a = advisor(&db, &world);
    let day = |n: i64| start().plus(Span(n * 86_400));
    for (id, at, ask) in [
        ("m-old", day(0), "Could you check the old figures?"),
        ("m-new", day(2), "Could you check the new figures?"),
        ("m-dated", day(1), "Could you send the budget by Friday?"),
    ] {
        message(&db, id, at, MAYA, &[YOU], id, ask);
    }
    let now = day(2).plus(HOUR);
    read_to(&db, now, now);

    a.pass(now).unwrap();
    assert_eq!(
        owed(&db, now),
        [
            "Could you send the budget by Friday?",
            "Could you check the new figures?",
            "Could you check the old figures?"
        ]
    );
}

/// Issue #235, for what ends sooner than two weeks. A first import listed "lunch today?"
/// from last week, and what a chat had moved on from.
#[test]
fn a_first_import_leaves_out_an_ask_that_would_have_ended_by_then() {
    let db = empty("ended-by-then");
    let world = world();
    let a = advisor(&db, &world);
    let day = |n: i64| start().plus(Span(n * 86_400));
    let mail = "Could you check the figures?";
    message(&db, "m-mail", day(0), MAYA, &[YOU], "mail", mail);
    message(
        &db,
        "m-lunch",
        day(3),
        MAYA,
        &[YOU],
        "lunch",
        "Lunch today?",
    );
    in_chat(&db, "D0/1", day(0), MAYA, &[YOU], "D0", "Is the map done?");
    let plan = "Can you send the plan by Monday?";
    in_chat(&db, "D1/1", day(0), TOMAS, &[YOU], "D1", plan);
    let now = day(8);
    read_to(&db, now, now);

    a.pass(now).unwrap();
    assert_eq!(owed(&db, now), [plan, mail]);
    let mut raised_by: Vec<Option<EventId>> = a
        .situations()
        .unwrap()
        .into_iter()
        .map(|s| s.raised_by)
        .collect();
    raised_by.sort();
    let mut asked: Vec<Option<EventId>> = read_off(&db, "people/asked_you", now)
        .into_iter()
        .map(|e| Some(e.id))
        .collect();
    asked.sort();
    assert_eq!(raised_by, asked, "and nothing is raised for them");
    assert_eq!(asked.len(), 2);

    // One listed in time leaves a week after it was asked.
    let c = Commitments::open(&db).unwrap();
    in_chat(&db, "D0/2", now, MAYA, &[YOU], "D0", "Is the tent dry?");
    read_to(&db, now.plus(HOUR), now.plus(HOUR));
    a.pass(now.plus(HOUR)).unwrap();
    let listed = |at: Time| {
        c.review(None, at).unwrap();
        owed(&db, at).contains(&"Is the tent dry?".to_owned())
    };
    assert!(listed(day(14)));
    assert!(!listed(day(15).plus(HOUR)));
}

/// Until the app knows who you are, a message to one person reads as one to you.
#[test]
fn an_ask_that_was_never_yours_leaves_the_list_and_takes_its_decision_with_it() {
    let db = empty("never-yours");
    let world = world();
    let a = advisor(&db, &world);
    let budget = "Could you send me the survey budget?";
    let to = json!({"to": [DAN], "cc": []}).to_string();
    record(
        &db,
        "m-dan",
        "message",
        start(),
        &[],
        &[
            ("sender_id", Value::Text(MAYA.into())),
            ("recipients", Value::Text(to)),
            ("body_text", Value::Text(budget.into())),
            ("is_from_self", Value::Bool(false)),
        ],
    );
    read_to(&db, closed(), closed());
    a.pass(closed()).unwrap();
    assert_eq!(owed(&db, closed()), [budget]);
    assert_eq!(a.pending().unwrap().len(), 1);

    // Your first message says who you are.
    let oars = "The new oars arrived.";
    message(&db, "m-yours", closed(), YOU, &[TOMAS], "oars", oars);
    let later = closed().plus(HOUR);
    read_to(&db, later, later);
    a.pass(later).unwrap();
    assert_eq!(owed(&db, later), Vec::<String>::new());
    assert!(read_off(&db, "people/asked_you", later).is_empty());
    let all = a.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].state, State::ClosedByItself);
    // It is read once: the next pass leaves it so.
    a.pass(later.plus(HOUR)).unwrap();
    assert_eq!(a.situations().unwrap()[0].state, State::ClosedByItself);
}

/// One import gives every decision it raises the same deadline, so the day's places went
/// to any of them, and each was about the first thing a person had asked.
#[test]
fn a_first_import_puts_the_newest_asks_to_you_first() {
    for (older, newer) in [(MAYA, TOMAS), (TOMAS, MAYA)] {
        let db = empty(&format!("newest-{}", newer.split('@').next().unwrap()));
        let world = world();
        let a = advisor(&db, &world);
        let hour = |n: i64| start().plus(Span(n * HOUR.0));
        let asks = |id: &str, at: Time, from: &str, body: &str| {
            message(&db, id, at, from, &[YOU], id, body);
        };
        asks("m-first", hour(0), older, "Could you check the lamps?");
        asks("m-last", hour(2), older, "Could you check the oars?");
        asks("m-newest", hour(3), newer, "Could you check the ropes?");
        let now = t("2026-04-02T06:00:00Z");
        read_to(&db, now, now);
        a.pass(now).unwrap();
        let config = Config {
            zone: TimeZone::UTC,
            review: None,
            daily_limit: 1,
            ..Config::default()
        };
        let d = Delivery::new(&db, &world, config).unwrap();
        d.tick(&templates(), &Silent, t("2026-04-02T08:30:00Z"))
            .unwrap();
        let board = d.board(t("2026-04-02T08:30:00Z")).unwrap();
        let asked_at = |n: &Nudge| a.situation(&n.of).unwrap().raised_by_at;
        let of = |nudges: &[Nudge]| -> Vec<Option<Time>> {
            let decisions = nudges.iter().filter(|n| n.kind == NudgeKind::Situation);
            decisions.map(asked_at).collect()
        };
        assert_eq!(of(&board.today), [Some(hour(3))], "{newer} asked last");
        assert_eq!(of(&board.later), [Some(hour(2))], "{older}'s last ask");
    }
}

/// Issue #330, acceptance 2: one visible recipient does not make a notice yours.
#[test]
fn a_notice_that_greets_a_group_asks_you_nothing_unless_it_names_you() {
    let db = empty("notice");
    let world = world();
    let a = advisor(&db, &world);
    let to_you = |id: &str, body: &str| {
        message(&db, id, start(), MAYA, &[YOU], id, body);
    };
    let guests = "As you welcome guests, please keep these guidelines in mind:";
    to_you("n-residents", &format!("Dear Residents,\n\n{guests}"));
    to_you("n-all", "Hi all, can you move your bikes by Friday?");
    to_you(
        "n-headed",
        &format!("Maple Court\nHoliday notice\n\nDear Maple Court Residents:\n{guests}"),
    );
    // Yours: it names you, in the greeting or in the ask.
    to_you("y-greeting", "Hi Sam and all,\nCan you bring the keys?");
    to_you(
        "y-headed",
        "Maple Court\nDear Sam and neighbours,\nCan you bring the keys?",
    );
    to_you(
        "y-ask",
        "Dear Residents,\nPlease shut the yard gate. Sam, can you bring the keys?",
    );
    // Yours: it greets no group.
    to_you("y-plain", "Hi, all good here. Can you send the agenda?");
    to_you(
        "y-draft",
        "Can you check this before I send it?\n\nHi all,\nThe yard is shut.",
    );
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    a.pass(early).unwrap();
    assert_eq!(
        cited(&read_off(&db, "people/asked_you", early)),
        ["y-ask", "y-draft", "y-greeting", "y-headed", "y-plain"]
    );
}

/// What the stored model says to each message, by the record it is asked about.
struct Stored {
    replies: Vec<(&'static str, serde_json::Value)>,
    calls: Mutex<Vec<String>>,
    prompts: Mutex<Vec<String>>,
}

struct Shared(Arc<Stored>);

impl ModelPort for Shared {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        let (record, reply) = self
            .0
            .replies
            .iter()
            .find(|(record, _)| call.prompt.contains(&format!("record=\"{record}\"")))
            .ok_or_else(|| ModelError("no stored reply for this call".into()))?;
        self.0.calls.lock().unwrap().push((*record).to_owned());
        self.0.prompts.lock().unwrap().push(call.prompt.clone());
        Ok(Reply {
            text: reply.to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

fn stored_gateway(db: &Arc<Db>, model: &Arc<Stored>) -> Gateway {
    let models = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, "stored-model".to_owned()))
        .collect();
    let main = EndpointSettings {
        dialect: Dialect::Local,
        url: "http://stored.invalid".into(),
        key_env: None,
        approved_for_work: true,
        models,
        prices: [(
            "stored-model".to_owned(),
            Price {
                input: 0.0,
                output: 0.0,
            },
        )]
        .into(),
        batch_percent: None,
        batch_poll_ms: 10,
        timeout_secs: 10,
    };
    let settings = Settings {
        endpoints: [("main".to_owned(), main)].into(),
        sources: Default::default(),
        personal: "main".into(),
        work: None,
        budget: 100.0,
        check_every: None,
    };
    let mut registry = Registry::default();
    let prompt = asks::prompt();
    let (name, version) = (prompt.name.clone(), prompt.version);
    registry.add(prompt).unwrap();
    registry.pin(&name, version).unwrap();
    let endpoints = [(
        "main".to_owned(),
        Arc::new(Port(Shared(model.clone()))) as Arc<dyn gateway::Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db.clone(), settings, registry, endpoints).unwrap()
}

#[test]
fn sentences_4_6_and_7_an_ask_in_another_language_is_found_by_the_model_from_a_stored_reply() {
    let db = Arc::new(empty("model"));
    let world = world();
    let a = advisor(&db, &world);
    let spanish = "Por favor, mándame el presupuesto de la encuesta antes del jueves.";
    message(&db, "m-es-ask", start(), MAYA, &[YOU], "es1", spanish);
    message(
        &db,
        "m-es-thanks",
        start(),
        MAYA,
        &[YOU],
        "es2",
        "Gracias por las notas.",
    );
    message(
        &db,
        "m-en-ask",
        start(),
        MAYA,
        &[YOU],
        "en1",
        "Can you send the agenda?",
    );
    let model = Arc::new(Stored {
        replies: vec![
            (
                "m-es-ask",
                json!({"asks": [{"sentence": spanish, "what": "the survey budget", "confidence": 0.9}]}),
            ),
            ("m-es-thanks", json!({"asks": []})),
        ],
        calls: Mutex::new(Vec::new()),
        prompts: Mutex::new(Vec::new()),
    });
    let gateway = stored_gateway(&db, &model);
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    a.read_asks(Some(&ByGateway(&gateway)), early).unwrap();
    a.pass(early).unwrap();
    let asked = read_off(&db, "people/asked_you", early);
    assert_eq!(cited(&asked), ["m-en-ask", "m-es-ask"], "{asked:?}");
    let by = |record: &str, field: &str| {
        asked
            .iter()
            .find(|e| e.fields.get("record") == Some(&Value::Text(record.into())))
            .and_then(|e| e.fields.get(field).cloned())
    };
    assert_eq!(by("m-es-ask", "how"), Some(Value::Text("model".into())));
    assert_eq!(by("m-es-ask", "confidence"), Some(Value::Number(0.9)));
    assert_eq!(by("m-en-ask", "how"), Some(Value::Text("rule".into())));
    // The model reads only what the rule did not settle, once.
    let mut calls = model.calls.lock().unwrap().clone();
    calls.sort();
    assert_eq!(calls, ["m-es-ask", "m-es-thanks"]);
    a.read_asks(Some(&ByGateway(&gateway)), early.plus(HOUR))
        .unwrap();
    a.pass(early.plus(HOUR)).unwrap();
    assert_eq!(model.calls.lock().unwrap().len(), 2);
    assert_eq!(read_off(&db, "people/asked_you", early.plus(HOUR)).len(), 2);
}

/// The question of yours a reply quotes does not reach the model as the sender's words.
#[test]
fn the_model_reads_a_reply_without_the_message_it_quotes() {
    let db = Arc::new(empty("model-quoted"));
    let world = world();
    let a = advisor(&db, &world);
    message(
        &db,
        "m-es-reply",
        start(),
        MAYA,
        &[YOU],
        "es1",
        "Gracias por las notas.\n\nFrom: Sam Lee <sam@example.invalid>\n\
         Sent: Monday, March 30, 2026 9:12 AM\nSubject: Mapa\n\n¿Puedes mandar el mapa?",
    );
    let model = Arc::new(Stored {
        replies: vec![("m-es-reply", json!({"asks": []}))],
        calls: Mutex::new(Vec::new()),
        prompts: Mutex::new(Vec::new()),
    });
    let gateway = stored_gateway(&db, &model);
    let early = start().plus(HOUR);
    read_to(&db, early, early);
    a.read_asks(Some(&ByGateway(&gateway)), early).unwrap();
    let prompts = model.prompts.lock().unwrap();
    let [prompt] = prompts.as_slice() else {
        panic!("one message, one call: {prompts:?}");
    };
    assert!(prompt.contains("Gracias por las notas."), "{prompt}");
    assert!(!prompt.contains("mandar el mapa"), "{prompt}");
}

/// What a model found in a message that is then edited stays until the model has read the
/// message as it is now: the rule finds nothing in either.
#[test]
fn an_ask_a_model_found_stays_until_the_model_reads_the_edited_message() {
    let db = Arc::new(empty("model-edited"));
    let world = world();
    let a = advisor(&db, &world);
    let map = "Por favor, mándame el mapa.";
    let both = "Por favor, mándame el mapa y el plano.";
    let found = |sentence: &str, what: &str| json!({"asks": [{"sentence": sentence, "what": what, "confidence": 0.9}]});
    let model = Arc::new(Stored {
        replies: vec![
            ("m-es", found(map, "the map")),
            ("m-es-again", found(both, "the map and the plan")),
        ],
        calls: Mutex::new(Vec::new()),
        prompts: Mutex::new(Vec::new()),
    });
    let gateway = stored_gateway(&db, &model);
    let was = message(&db, "m-es", start(), MAYA, &[YOU], "es", map);
    let early = start().plus(HOUR);
    read_to(&db, early, early);
    a.read_asks(Some(&ByGateway(&gateway)), early).unwrap();
    a.pass(early).unwrap();
    assert_eq!(owed(&db, early), ["the map"]);

    let later = early.plus(HOUR);
    changed(&db, &was, start(), Some(both), later);
    read_to(&db, later, later);
    a.pass(later).unwrap();
    assert_eq!(owed(&db, later), ["the map"]);
    a.read_asks(Some(&ByGateway(&gateway)), later).unwrap();
    a.pass(later).unwrap();
    assert_eq!(owed(&db, later), ["the map and the plan"]);
}

#[test]
fn sentence_6_a_wrong_ask_can_be_dismissed_and_the_trigger_record_counts_it() {
    let db = empty("dismissed");
    let world = world();
    let a = advisor(&db, &world);
    message(
        &db,
        "m-game",
        start(),
        MAYA,
        &[YOU],
        "game",
        "Did you see the game last night?",
    );
    let early = start().plus(HOUR);
    read_to(&db, early, early);
    a.pass(early).unwrap();
    let c = Commitments::open(&db).unwrap();
    let owed = c.lists(&hours(), early).unwrap().you_owe;
    assert_eq!(owed.len(), 1, "{owed:?}");

    // Dismissed before its window closes: the ask is gone and raises nothing...
    let later = early.plus(HOUR);
    c.dismiss(&owed[0].item.id, &NoPeople, later).unwrap();
    a.pass(later).unwrap();
    assert!(read_off(&db, "people/asked_you", later).is_empty());
    read_to(&db, closed(), closed());
    a.pass(closed()).unwrap();
    assert!(a.situations().unwrap().is_empty());
    // ...and the trigger's record counts the dismissal.
    let state = |a: &Advisor<'_>, now| {
        a.triggers(now)
            .unwrap()
            .into_iter()
            .find(|s| s.trigger == UNANSWERED)
            .unwrap()
    };
    let s = state(&a, closed());
    assert_eq!((s.dismissed, s.of), (1, 1), "{s:?}");

    // Dismissed once raised: the situation it raised is dismissed with it, and counts once.
    message(
        &db,
        "m-budget",
        closed(),
        MAYA,
        &[YOU],
        "budget",
        "Can you send the budget?",
    );
    let after = closed().plus(Span(2 * 86_400)).plus(HOUR);
    read_to(&db, after, after);
    a.pass(after).unwrap();
    let raised = a.situations().unwrap();
    assert_eq!(raised.len(), 1, "{raised:?}");
    let owed = c.lists(&hours(), after).unwrap().you_owe;
    assert_eq!(owed.len(), 1, "{owed:?}");
    c.dismiss(&owed[0].item.id, &NoPeople, after.plus(HOUR))
        .unwrap();
    a.pass(after.plus(HOUR)).unwrap();
    let s = a.situation(&raised[0].id).unwrap();
    assert_eq!(s.state, State::Dismissed, "{s:?}");
    let s = state(&a, after.plus(HOUR));
    assert_eq!((s.dismissed, s.of), (2, 2), "{s:?}");
}

#[test]
fn a_deleted_message_takes_its_events_with_it() {
    let db = empty("deleted");
    let world = world();
    let a = advisor(&db, &world);
    let ask = message(
        &db,
        "m-ask",
        start(),
        MAYA,
        &[YOU],
        "budget",
        "Can you send the budget?",
    );
    let early = start().plus(HOUR);
    read_to(&db, early, early);
    a.pass(early).unwrap();
    assert_eq!(read_off(&db, "people/asked_you", early).len(), 1);

    let gone = Event {
        id: EventId::new("m-ask-deleted"),
        supersedes: Some(ask.id.clone()),
        deleted: true,
        recorded_at: early.plus(HOUR),
        ..ask
    };
    db.append(
        LogId::Observed,
        gone.recorded_at,
        &[Row::Event(gone.clone())],
        None,
    )
    .unwrap();
    a.pass(early.plus(HOUR)).unwrap();
    assert!(read_off(&db, "people/asked_you", early.plus(HOUR)).is_empty());
    read_to(&db, closed(), closed());
    a.pass(closed()).unwrap();
    assert!(a.situations().unwrap().is_empty());
}

/// Issue #128, sentence 2: a message a machine sent is not read for an ask, though it
/// comes from a person you model, until you say its sender is a person.
#[test]
fn an_automatic_reply_is_not_read_for_an_ask_until_you_say_its_sender_is_a_person() {
    let db = empty("automatic-reply");
    let world = world();
    let a = advisor(&db, &world);
    let text = |s: &str| Value::Text(s.into());
    record(
        &db,
        "m-away",
        "message",
        start(),
        &[],
        &[
            ("sender_id", text(MAYA)),
            (
                "recipients",
                Value::Text(json!({"to": [YOU], "cc": []}).to_string()),
            ),
            ("thread_id", text("away")),
            ("body_text", text("I am away. Can you send it to Dan?")),
            ("is_from_self", Value::Bool(false)),
            ("automated", Value::Bool(true)),
            ("automated_by", text("Auto-Submitted: auto-replied")),
        ],
    );
    let early = start().plus(HOUR);
    read_to(&db, early, early);

    assert_eq!(a.read_asks(None, early).unwrap(), asks::Read::default());
    a.pass(early).unwrap();
    assert!(read_off(&db, "people/asked_you", early).is_empty());

    ingest::Senders::open(&db)
        .unwrap()
        .overrule(MAYA, Some(false), early)
        .unwrap();
    a.pass(early.plus(HOUR)).unwrap();
    assert_eq!(
        cited(&read_off(&db, "people/asked_you", early.plus(HOUR))),
        ["m-away"]
    );

    // Undone and said again, the ask is back, and it raises one situation. Dismissing its
    // item dismisses that, as for any ask.
    for (hour, person, asks) in [(2, None, 0), (3, Some(false), 1)] {
        let now = early.plus(Span(hour * HOUR.0));
        ingest::Senders::open(&db)
            .unwrap()
            .overrule(MAYA, person, now)
            .unwrap();
        a.pass(now).unwrap();
        assert_eq!(read_off(&db, "people/asked_you", now).len(), asks);
    }
    read_to(&db, closed(), closed());
    a.pass(closed()).unwrap();
    let raised = a.situations().unwrap();
    assert_eq!(raised.len(), 1, "{raised:?}");
    let c = Commitments::open(&db).unwrap();
    let owed = c.lists(&hours(), closed()).unwrap().you_owe;
    assert_eq!(owed.len(), 1, "{owed:?}");
    let after = closed().plus(HOUR);
    c.dismiss(&owed[0].item.id, &NoPeople, after).unwrap();
    a.pass(after).unwrap();
    let s = a.situation(&raised[0].id).unwrap();
    assert_eq!(s.state, State::Dismissed, "{s:?}");
}

/// Issue #234, sentences 1 and 2: an automatic reply is not their reply, so your message is
/// still waiting; and yours does not answer their ask. Your word on a sender stands over
/// the mark.
#[test]
fn an_automatic_reply_is_no_reply_and_no_answer_until_you_say_its_sender_is_a_person() {
    let db = empty("automatic-reply-waits");
    let world = world();
    let a = advisor(&db, &world);
    let away = |id: &str, at: Time, from: &str, to: &str, thread: &str| {
        let text = |s: &str| Value::Text(s.into());
        record(
            &db,
            id,
            "message",
            at,
            &[],
            &[
                ("sender_id", text(from)),
                (
                    "recipients",
                    Value::Text(json!({"to": [to], "cc": []}).to_string()),
                ),
                ("thread_id", text(thread)),
                ("body_text", text("I am away until Monday.")),
                ("is_from_self", Value::Bool(from == YOU)),
                ("automated", Value::Bool(true)),
                ("automated_by", text("Auto-Submitted: auto-replied")),
            ],
        );
    };
    message(
        &db,
        "m-crates",
        start(),
        YOU,
        &[MAYA],
        "crates",
        "Is this the list of crates?",
    );
    away("m-maya-away", start().plus(HOUR), MAYA, YOU, "crates");
    message(
        &db,
        "m-tomas-asks",
        start(),
        TOMAS,
        &[YOU],
        "hall",
        "Can you book the hall?",
    );
    away("m-you-away", start().plus(HOUR), YOU, TOMAS, "hall");
    read_to(&db, closed(), closed());

    let passed = a.pass(closed()).unwrap();
    assert!(read_off(&db, "people/replied", closed()).is_empty());
    assert!(read_off(&db, "people/answered", closed()).is_empty());
    assert_eq!(
        cited(&read_off(&db, "people/message", closed())),
        ["m-crates"],
        "your automatic reply is no message you sent Tomas"
    );
    assert_eq!(passed.raised.len(), 1, "Tomas still waits: {passed:?}");

    let config = Config {
        zone: TimeZone::UTC,
        review: None,
        ..Config::default()
    };
    let d = Delivery::new(&db, &world, config).unwrap();
    d.fire_triggers(&templates(), closed()).unwrap();
    let waiting: Vec<_> = d
        .check_ins()
        .unwrap()
        .into_iter()
        .filter(|c| c.trigger.as_deref() == Some(NO_REPLY))
        .map(|c| c.subject)
        .collect();
    assert_eq!(waiting, [Some(EntityId::new("maya"))]);

    // Each time you say so: the first time, and again after you undid it. A pass that finds
    // nothing new to read leaves it as it is.
    let replied = |hour: i64, person: Option<bool>| {
        let now = closed().plus(Span(hour * HOUR.0));
        ingest::Senders::open(&db)
            .unwrap()
            .overrule(MAYA, person, now)
            .unwrap();
        a.pass(now).unwrap();
        a.pass(now.plus(Span(60))).unwrap();
        cited(&read_off(&db, "people/replied", now.plus(Span(60))))
    };
    for round in 0..3 {
        assert_eq!(
            replied(round * 2 + 1, Some(false)),
            ["m-maya-away"],
            "{round}"
        );
        assert!(replied(round * 2 + 2, None).is_empty(), "{round}");
    }
}

/// Whom a check-in says you still wait for, with the message it is about, by name.
fn waiting(db: &Db, world: &World, now: Time) -> BTreeSet<(String, String)> {
    advisor(db, world).pass(now).unwrap();
    let config = Config {
        zone: TimeZone::UTC,
        review: None,
        ..Config::default()
    };
    let d = Delivery::new(db, world, config).unwrap();
    d.tick(&templates(), &Silent, now).unwrap();
    let sent = read_off(db, "people/message", now);
    d.check_ins()
        .unwrap()
        .into_iter()
        .filter(|c| c.trigger.as_deref() == Some(NO_REPLY) && c.closed_at.is_none())
        .map(|c| {
            let raised_by = c.raised_by.expect("a message raised it");
            let from: Vec<Event> = sent.iter().filter(|e| e.id == raised_by).cloned().collect();
            let message = cited(&from).pop();
            (
                c.subject.unwrap().to_string(),
                message.unwrap_or_else(|| "a message that is gone".into()),
            )
        })
        .collect()
}

fn pairs(all: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    let pair = |(who, message): &(&str, &str)| ((*who).to_owned(), (*message).to_owned());
    all.iter().map(pair).collect()
}

/// "Thanks, got it!" raised "Your message is still awaiting a reply.", as did every message
/// of yours that nobody wrote after.
#[test]
fn only_a_message_of_yours_that_asks_something_waits_for_a_reply() {
    let db = empty("asks-nothing");
    let world = world();
    let oars = "For your information, the new oars arrived.";
    in_chat(&db, "D0/1", start(), YOU, &[MAYA], "D0", "Thanks, got it!");
    message(&db, "m-oars", start(), YOU, &[MAYA], "oars", oars);
    let plan = "Can you review the plan?";
    message(&db, "m-plan", start(), YOU, &[TOMAS], "plan", plan);
    read_to(&db, closed(), closed());
    assert_eq!(
        waiting(&db, &world, closed()),
        pairs(&[("tomas", "m-plan")])
    );
}

/// A first import raised one for the oldest message it held.
#[test]
fn a_question_that_has_ended_waits_for_no_reply_and_the_newest_one_does() {
    let db = empty("ended-question");
    let world = world();
    let day = |n: i64| start().plus(Span(n * 86_400));
    in_chat(&db, "D0/1", day(1), YOU, &[TOMAS], "D0", "Is the tent dry?");
    message(
        &db,
        "m-lunch",
        day(5),
        YOU,
        &[TOMAS],
        "lunch",
        "Lunch today?",
    );
    message(
        &db,
        "m-lamps",
        day(2),
        YOU,
        &[MAYA],
        "lamps",
        "Are the lamps in?",
    );
    message(
        &db,
        "m-ropes",
        day(7),
        YOU,
        &[MAYA],
        "ropes",
        "Are the ropes in?",
    );
    let now = day(10);
    read_to(&db, now, now);
    assert_eq!(waiting(&db, &world, now), pairs(&[("maya", "m-ropes")]));
}

/// As an ask to everyone is no one's (issue #127, sentence 3).
#[test]
fn a_question_to_several_people_waits_for_the_ones_it_names() {
    let db = empty("several-people");
    let world = world();
    let both = [MAYA, TOMAS];
    let at = |n: i64| start().plus(Span(n * HOUR.0));
    let all = "Hi all, can you send your figures?";
    message(&db, "m-all", at(0), YOU, &both, "figures", all);
    let named = "Hi Tomas,\n\nCan you print the map?";
    message(&db, "m-named", at(1), YOU, &both, "map", named);
    // In copy, Tomas is asked nothing.
    let to = json!({"to": [MAYA], "cc": [TOMAS]}).to_string();
    record(
        &db,
        "m-copied",
        "message",
        at(2),
        &[],
        &[
            ("sender_id", Value::Text(YOU.into())),
            ("recipients", Value::Text(to)),
            ("thread_id", Value::Text("tent".into())),
            ("body_text", Value::Text("Is the tent dry?".into())),
            ("is_from_self", Value::Bool(true)),
        ],
    );
    let now = closed().plus(Span(3 * HOUR.0));
    read_to(&db, now, now);
    let found = waiting(&db, &world, now);
    assert_eq!(found, pairs(&[("maya", "m-copied"), ("tomas", "m-named")]));
}

/// A check-in an earlier version raised from "Thanks, got it!" stayed for three days, and
/// one about a message you deleted did too.
#[test]
fn a_check_in_ends_once_its_message_waits_for_nothing() {
    let db = empty("waits-no-more");
    let world = world();
    let plan = "Can you review the plan?";
    let asked = message(&db, "m-plan", start(), YOU, &[TOMAS], "plan", plan);
    read_to(&db, closed(), closed());
    assert_eq!(
        waiting(&db, &world, closed()),
        pairs(&[("tomas", "m-plan")])
    );

    // You edited it: it asks nothing now.
    let later = closed().plus(HOUR);
    let mut fields = asked.fields.clone();
    let said = Value::Text("The plan needs no review.".into());
    fields.insert("body_text".into(), said);
    let edited = Event {
        id: EventId::new("m-plan-2"),
        recorded_at: later,
        supersedes: Some(asked.id.clone()),
        fields,
        ..asked
    };
    db.append(LogId::Observed, later, &[Row::Event(edited)], None)
        .unwrap();
    read_to(&db, later, later);
    assert_eq!(waiting(&db, &world, later), pairs(&[]));
}

/// Passes overlap: one that has choices to play ends after a newer one began. A message
/// that came in meanwhile is not in the log it reads, and was taken for a deleted one.
#[test]
fn a_pass_leaves_alone_what_came_in_after_it_started() {
    let db = empty("overlapping");
    let world = world();
    let a = advisor(&db, &world);
    let [started, came_in, now] = [
        closed(),
        closed().plus(HOUR),
        closed().plus(Span(2 * HOUR.0)),
    ];
    // Later than all, so the log gets the two older ones after it.
    message(
        &db,
        "m-boat",
        came_in,
        DAN,
        &[YOU],
        "boat",
        "The boat is in.",
    );
    let budget = "Could you send me the survey budget?";
    message(&db, "m-ask", start(), MAYA, &[YOU], "budget", budget);
    let plan = "Can you review the plan?";
    message(&db, "m-plan", start(), YOU, &[TOMAS], "plan", plan);
    read_to(&db, came_in, came_in);
    let open = || (owed(&db, now), a.pending().unwrap().len());

    let waits = pairs(&[("tomas", "m-plan")]);
    assert_eq!(waiting(&db, &world, now), waits);
    assert_eq!(open(), (vec![budget.to_owned()], 1));
    waiting(&db, &world, started);
    assert_eq!(open(), (vec![budget.to_owned()], 1));
    assert_eq!(waiting(&db, &world, now), waits);
    assert_eq!(open(), (vec![budget.to_owned()], 1));
}

/// Issue #235, sentences 1 and 2: a message first read once its ask would be past its
/// review date is not read for one, by the rule or the model, so old mail lists and raises
/// nothing. It stays in the log. An ask read in time is not taken back as it ages.
#[test]
fn old_mail_read_for_the_first_time_lists_and_raises_nothing() {
    let db = empty("old-mail");
    let world = world();
    let a = advisor(&db, &world);
    let day = Span(86_400);
    let ago = |days: i64| start().plus(Span(-days * day.0));
    message(
        &db,
        "m-old",
        ago(14),
        MAYA,
        &[YOU],
        "chairs",
        "Can you order the chairs?",
    );
    message(
        &db,
        "m-recent",
        ago(13),
        MAYA,
        &[YOU],
        "lamps",
        "Can you order the lamps?",
    );
    read_to(&db, start(), start());

    assert_eq!(a.read_asks(None, start()).unwrap().asks, 1);
    a.pass(start()).unwrap();
    assert_eq!(
        cited(&read_off(&db, "people/asked_you", start())),
        ["m-recent"]
    );
    let items = Commitments::open(&db).unwrap().all().unwrap();
    let cites: Vec<&str> = items.iter().map(|i| i.record.as_str()).collect();
    assert_eq!(cites, ["m-recent"]);
    assert_eq!(
        read_off(&db, "message", start()).len(),
        2,
        "both records are still there"
    );
    let found = db.search("chairs").unwrap();
    assert_eq!(found.len(), 1, "and the old one can be found: {found:?}");

    let later = start().plus(Span(5 * day.0));
    a.pass(later).unwrap();
    assert_eq!(
        cited(&read_off(&db, "people/asked_you", later)),
        ["m-recent"]
    );
}
