//! Issue #127: an unanswered request surfaces from real mail and chat. Each test names
//! the numbered acceptance sentence of #127 it checks. Real components throughout: the
//! people pack, a data folder, the advisor's pass, commitments and delivery. The one
//! model is in this process and answers from stored replies. Every name, address and
//! text here is invented.

mod situation_support;
mod support;

use std::sync::{Arc, Mutex};

use advisor::delivery::{CheckInKind, Config, Delivery};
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
        "Sam, can you send me the survey budget by Thursday? I need it for the review.",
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
        "Here is the draft for Friday.",
    );
    message(
        &db,
        "m-to-maya",
        start(),
        YOU,
        &[MAYA],
        "notes",
        "Here are my notes.",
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
        "Here is the list of crates.",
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
