//! Issue #232: a draft you confirmed, and the message that carries it out (design §11
//! "Sending a draft you confirmed"). Each test names the numbered sentence of the
//! issue's acceptance it checks. Real components throughout: the people pack, a data
//! folder, and the advisor's pass over mail as an importer stores it. Nothing here calls
//! a model. Every name, address and text is invented.

mod situation_support;
mod support;

use std::cell::RefCell;

use advisor::situations::{
    Advisor, By, Classified, Classify, Drafted, Error, Fc, Situation, State,
};
use kernel::api::{Cut, LogId, Store};
use kernel::engine::World;
use kernel::nouns::{ChoiceTemplateId, EntityId, Event, Span, Time, Value};
use serde_json::json;
use situation_support::{read_to, record, situation_events, templates, world};
use store::Db;
use support::{scratch, t};

const YOU: &str = "sam@example.invalid";
const MAYA: &str = "Maya@example.invalid";
const DAN: &str = "dan@example.invalid";
const SEND: &str = "people/person_send_now";
const ASK: &str = "people/person_ask_them";
const NOTHING: &str = "people/person_do_nothing";
const DRAFT: &str = "Hi Maya,\n\nThe survey budget is 40 crates.\nI will send the sheet on Friday.";

fn choice(id: &str) -> ChoiceTemplateId {
    ChoiceTemplateId::new(id)
}

/// An hour or more after the two-day window of Maya's ask has closed.
fn after(hours: i64) -> Time {
    t("2026-04-01T09:00:00Z").plus(Span(hours * 3_600))
}

/// A message as a mail importer stores it, read for the account `YOU`.
fn message(db: &Db, id: &str, at: Time, from: &str, to: &str, thread: &str, body: &str) -> Event {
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
                Value::Text(json!({"to": [to], "cc": []}).to_string()),
            ),
            ("thread_id", Value::Text(thread.into())),
            ("subject", Value::Text("Survey budget".into())),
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

/// Sorts every message as something not listed, and keeps what it was given.
#[derive(Default)]
struct Other(RefCell<Vec<String>>);

impl Classify for &Other {
    fn classify(&self, message: &Event, choices: &[Drafted]) -> Result<Classified, String> {
        self.0.borrow_mut().push(message.id.to_string());
        Ok(Classified {
            choices: vec![0.0; choices.len()],
            other: 0.0,
        })
    }
}

/// A folder in which Maya's ask, in the thread "budget", has waited past its window.
fn asked(name: &str) -> (Db, World) {
    let db = Db::create(&scratch(name)).expect("a new data folder");
    message(
        &db,
        "m-ask",
        t("2026-03-30T09:00:00Z"),
        MAYA,
        YOU,
        "budget",
        "Sam, can you send me the survey budget by Thursday? I need it for the review.",
    );
    read_to(&db, after(1), after(1));
    (db, world())
}

/// The situation the ask raised, shown.
fn raised(a: &Advisor<'_>) -> Situation {
    a.pass(after(1)).unwrap();
    a.simulate(after(1)).unwrap();
    a.pass(after(1)).unwrap();
    let all = a.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].state, State::Shown, "{all:?}");
    all.into_iter().next().unwrap()
}

fn advisor<'a>(db: &'a Db, world: &'a World, other: &'a Other) -> Advisor<'a> {
    Advisor::new(db, world, templates())
        .unwrap()
        .with_runs(situation_support::runs())
        .with_classifier(other)
}

fn ledger_rows(db: &Db) -> usize {
    let cut = Cut {
        recorded_at: Time(i64::MAX / 4),
    };
    db.read(LogId::Ledger, &cut).unwrap().rows.len()
}

/// Sentence 1: confirming fixes the text, the channel, the recipient, the thread, the
/// situation and the choice, is stored as your action, and commits no forecast.
#[test]
fn confirming_fixes_the_draft_and_where_it_goes_and_commits_nothing() {
    let (db, world) = asked("confirmed-fixed");
    let other = Other::default();
    let a = advisor(&db, &world, &other);
    let s = raised(&a);
    let before = ledger_rows(&db);
    assert!(a.confirmed_draft(&s.id, after(2)).unwrap().is_none());

    let d = a
        .confirm_draft(&s.id, &choice(SEND), DRAFT, after(2))
        .unwrap();
    assert_eq!(a.confirmed_draft(&s.id, after(2)).unwrap(), Some(d.clone()));
    assert_eq!(
        serde_json::to_value(&d).unwrap(),
        json!({
            "situation": s.id,
            "choice": SEND,
            "text": DRAFT,
            "channel": "mail",
            "recipient": MAYA,
            "thread": "budget",
            "confirmed_at": after(2),
            "deadline": s.deadline,
        })
    );
    // Your action, from the app. It names the choice and holds none of the words.
    let events = situation_events(&db, &s.id);
    let event = events.last().unwrap();
    assert_eq!(event.kind.as_str(), "advisor/confirmed_draft");
    let fields = situation_support::fields(event);
    assert_eq!(fields["source"], "you, in the app");
    assert_eq!(fields["choice"], SEND);
    assert!(!format!("{event:?}").contains("crates"), "{event:?}");
    // Nothing is taken and nothing is committed.
    let now = a.situation(&s.id).unwrap();
    assert_eq!((now.state, &now.taken), (State::Shown, &None));
    assert!(now.forecasts.values().all(|f| *f == Fc::Open), "{now:?}");
    assert_eq!(ledger_rows(&db), before);
}

/// Sentence 2: a draft with no cited thread, or with a bracketed placeholder left, cannot
/// be confirmed; nor can one for a choice that writes to no one, or for a situation that
/// is over.
#[test]
fn a_draft_with_no_thread_or_a_placeholder_left_cannot_be_confirmed() {
    let (db, world) = asked("confirmed-refused");
    let other = Other::default();
    let a = advisor(&db, &world, &other);
    let s = raised(&a);
    let refused =
        |id: &str, c: &str, text: &str, now: Time| match a.confirm_draft(id, &choice(c), text, now)
        {
            Err(Error::Refused(why) | Error::Invalid(why)) => why,
            other => panic!("{other:?}"),
        };
    let why = refused(
        &s.id,
        SEND,
        "It comes on [the date you can send it].",
        after(2),
    );
    assert!(why.contains("[the date you can send it]"), "{why}");
    assert!(refused(&s.id, SEND, "  \n", after(2)).contains("no words"));
    let why = refused(&s.id, NOTHING, DRAFT, after(2));
    assert!(why.contains("sends them"), "{why}");
    refused(&s.id, "people/no_such_choice", DRAFT, after(2));

    // Described in your words: no message, so no thread.
    let told = a
        .describe(
            "Maya wants the budget",
            Some(&EntityId::new("maya")),
            after(2),
        )
        .unwrap();
    let why = refused(&told.id, SEND, DRAFT, after(3));
    assert!(why.contains("no message thread"), "{why}");
    assert!(a.draft_goes(&told.id, &choice(SEND), after(3)).is_err());
    let to = a.draft_goes(&s.id, &choice(SEND), after(3)).unwrap();
    assert_eq!(to.about.as_deref(), Some("Survey budget"));

    // Past its deadline, or dismissed.
    refused(&s.id, SEND, DRAFT, s.deadline.plus(Span(1)));
    a.dismiss(&s.id, after(3)).unwrap();
    refused(&s.id, SEND, DRAFT, after(4));
    assert!(
        situation_events(&db, &s.id)
            .iter()
            .all(|e| e.kind.as_str() != "advisor/confirmed_draft")
    );
}

/// Sentence 4: your message in that thread, to that recipient, by the deadline, that
/// begins with the confirmed words carries out the draft's choice, and no classifier is
/// asked. What follows the words is not read. The draft then lapses.
#[test]
fn a_message_that_begins_with_the_confirmed_words_carries_out_the_choice() {
    let (db, world) = asked("confirmed-sent");
    let other = Other::default();
    let a = advisor(&db, &world, &other);
    let s = raised(&a);
    a.confirm_draft(&s.id, &choice(ASK), DRAFT, after(2))
        .unwrap();
    let sent = message(
        &db,
        "m-sent",
        after(3),
        YOU,
        "maya@example.invalid",
        "budget",
        "Hi Maya,\r\n\r\nThe survey budget  is 40 crates.\r\nI will send the sheet on Friday.\r\n\r\n\
         Sam\r\n\r\n> Sam, can you send me the survey budget by Thursday?",
    );
    let passed = a.pass(after(4)).unwrap();
    assert_eq!(passed.acted, [s.id.clone()], "{passed:?}");
    let taken = a.situation(&s.id).unwrap().taken.unwrap();
    assert_eq!(taken.choice, Some(choice(ASK)));
    assert_eq!((taken.by, taken.record), (By::Message, Some(sent.id)));
    assert!(other.0.borrow().is_empty(), "{other:?}", other = other.0);
    assert!(a.confirmed_draft(&s.id, after(4)).unwrap().is_none());
}

/// Sentence 4: an edited text, another thread or another recipient, and a message sent
/// before you confirmed or after you withdrew, go to the classifier as before.
#[test]
fn anything_else_you_send_goes_to_the_classifier() {
    let sent = |name: &str, at: Time, to: &str, thread: &str, body: &str| {
        let (db, world) = asked(name);
        let other = Other::default();
        let a = advisor(&db, &world, &other);
        let s = raised(&a);
        a.confirm_draft(&s.id, &choice(SEND), "See you on Friday", after(3))
            .unwrap();
        a.withdraw_draft(&s.id, after(6)).unwrap();
        message(&db, "m-sent", at, YOU, to, thread, body);
        let found = a.detect(after(8)).unwrap();
        (found.acted.len(), other.0.borrow().len())
    };
    let words = "See you on Friday. Sam";
    // "Friday." is not the word "Friday" that was confirmed.
    assert_eq!(sent("not-word", after(4), MAYA, "budget", words), (0, 1));
    let words = "See you on Friday\nSam";
    assert_eq!(sent("is-it", after(4), MAYA, "budget", words), (1, 0));
    assert_eq!(
        sent("not-text", after(4), MAYA, "budget", "See you"),
        (0, 1)
    );
    assert_eq!(sent("not-before", after(2), MAYA, "budget", words), (0, 1));
    assert_eq!(
        sent("not-withdrawn", after(7), MAYA, "budget", words),
        (0, 1)
    );
    assert_eq!(sent("not-thread", after(4), MAYA, "lunch", words), (0, 1));
    // To someone else it is not about her at all, so it is read for nothing.
    assert_eq!(sent("not-to-her", after(4), DAN, "budget", words), (0, 0));
}

/// Sentence 4: by the deadline. A message sent a second after it takes nothing, even when
/// the pass that reads it is the first one since.
#[test]
fn a_message_sent_after_the_deadline_does_not_carry_out_the_draft() {
    for (name, late, acted) in [("by-deadline", 0, 1), ("past-deadline", 1, 0)] {
        let (db, world) = asked(name);
        let other = Other::default();
        let a = advisor(&db, &world, &other);
        let s = raised(&a);
        a.confirm_draft(&s.id, &choice(SEND), DRAFT, after(2))
            .unwrap();
        let at = s.deadline.plus(Span(late));
        message(&db, "m-sent", at, YOU, MAYA, "budget", DRAFT);
        let found = a.detect(at.plus(Span(60))).unwrap();
        assert_eq!(found.acted.len(), acted, "{name}: {found:?}");
    }
}

/// Sentence 1: one confirmed draft at a time. Confirming another replaces it, and it
/// lapses when the situation is dismissed, when another choice is taken and at the
/// deadline. Taking its own choice keeps it until the message is read.
#[test]
fn a_confirmed_draft_is_replaced_withdrawn_or_lapses() {
    let start = |name: &str| {
        let (db, world) = asked(name);
        (db, world, Other::default())
    };
    {
        let (db, world, other) = start("confirmed-replaced");
        let a = advisor(&db, &world, &other);
        let s = raised(&a);
        let standing = |now| a.confirmed_draft(&s.id, now).unwrap().map(|d| d.text);
        a.confirm_draft(&s.id, &choice(SEND), DRAFT, after(2))
            .unwrap();
        a.confirm_draft(&s.id, &choice(ASK), "By when?", after(3))
            .unwrap();
        assert_eq!(standing(after(3)).as_deref(), Some("By when?"));
        assert!(standing(s.deadline).is_some());
        assert!(standing(s.deadline.plus(Span(1))).is_none(), "its deadline");
        a.withdraw_draft(&s.id, after(4)).unwrap();
        assert!(standing(after(4)).is_none(), "the first does not come back");
        a.withdraw_draft(&s.id, after(4)).unwrap();
        let withdrew = situation_events(&db, &s.id);
        let withdrew = withdrew
            .iter()
            .filter(|e| e.kind.as_str() == "advisor/withdrew_draft");
        assert_eq!(withdrew.count(), 1, "there was nothing left to withdraw");
    }
    {
        let (db, world, other) = start("confirmed-dismissed");
        let a = advisor(&db, &world, &other);
        let s = raised(&a);
        a.confirm_draft(&s.id, &choice(SEND), DRAFT, after(2))
            .unwrap();
        a.dismiss(&s.id, after(3)).unwrap();
        assert!(a.confirmed_draft(&s.id, after(3)).unwrap().is_none());
    }
    {
        let (db, world, other) = start("confirmed-other-choice");
        let a = advisor(&db, &world, &other);
        let s = raised(&a);
        a.confirm_draft(&s.id, &choice(SEND), DRAFT, after(2))
            .unwrap();
        a.take(&s.id, ASK, after(3)).unwrap();
        assert!(a.confirmed_draft(&s.id, after(3)).unwrap().is_none());
    }
    let (db, world, other) = start("confirmed-own-choice");
    let a = advisor(&db, &world, &other);
    let s = raised(&a);
    a.confirm_draft(&s.id, &choice(SEND), DRAFT, after(2))
        .unwrap();
    a.take(&s.id, SEND, after(3)).unwrap();
    assert!(a.confirmed_draft(&s.id, after(3)).unwrap().is_some());
    message(&db, "m-sent", after(4), YOU, MAYA, "budget", DRAFT);
    assert!(a.confirmed_draft(&s.id, after(5)).unwrap().is_none());
}
