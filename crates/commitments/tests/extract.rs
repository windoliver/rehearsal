//! Finding promises (Builds 1, 2 and 8; Done when 1): extraction through the gateway, its
//! model replaced by stored replies. One item per promise, in both directions; a
//! restatement adds a mention; a newly agreed date moves the item, and done by the moved
//! date is kept, not broken.

mod support;

use commitments::extract::{ByGateway, NoPeople};
use commitments::records::Texts;
use commitments::{Party, Reader, State, kept};
use judge::Judge;
use kernel::nouns::EventId;
use support::*;

const THREAD: &str = "venue";

#[test]
fn one_item_per_promise_in_both_directions_and_a_restatement_is_a_mention() {
    let folder = Folder::graduated("extract-one");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let c = folder.commitments();

    let theirs = "I'll send the venue shortlist by Friday.";
    let yours = "I'll book the train by Wednesday.";
    let m1 = message(
        "m1",
        start(),
        MAIL,
        MAYA,
        &[YOU],
        THREAD,
        &format!("Thanks. {theirs} Can you book the train?"),
    );
    let m2 = message(
        "m2",
        start().plus(hours(1)),
        MAIL,
        YOU,
        &[MAYA],
        THREAD,
        &format!("Sure. {yours}"),
    );
    model.finds(
        "m1",
        &[promise(
            theirs,
            "send the venue shortlist",
            "author",
            "recipient",
            Some("2026-01-09"),
            0.9,
        )],
    );
    model.finds(
        "m2",
        &[promise(
            yours,
            "book the train",
            "author",
            "recipient",
            Some("2026-01-07"),
            0.9,
        )],
    );
    put(&folder, &m1, start());
    put(&folder, &m2, start().plus(hours(1)));

    let done = c
        .extract(&ByGateway(&gateway), &NoPeople, start().plus(hours(2)))
        .unwrap();
    assert_eq!((done.records, done.items, done.failed), (2, 2, 0));
    let items = c.all().unwrap();
    let owed = items
        .iter()
        .find(|i| i.record == EventId::new("m1"))
        .unwrap();
    let owe = items
        .iter()
        .find(|i| i.record == EventId::new("m2"))
        .unwrap();
    let maya = Party::Person {
        handle: MAYA.into(),
        entity: None,
    };
    assert_eq!((&owed.owner, &owed.to), (&maya, &Party::You), "owed to you");
    assert_eq!((&owe.owner, &owe.to), (&Party::You, &maya), "you owe");
    assert_eq!(
        owed.sentence, theirs,
        "the item keeps the sentence it came from"
    );
    assert_eq!(owed.thread.as_deref(), Some(THREAD));
    assert_eq!(owed.what, "send the venue shortlist");
    assert_eq!(owed.due, Some(t("2026-01-09T23:59:59Z")));
    assert_eq!(owed.state, State::Open);

    // Maya says it again in other words, and the model names the item it restates.
    let m3 = message(
        "m3",
        start().plus(days(1)),
        MAIL,
        MAYA,
        &[YOU],
        THREAD,
        "The list of venues still comes Friday.",
    );
    model.finds(
        "m3",
        &[commitments::Found {
            same_as: Some(owed.id.clone()),
            ..promise(
                "The list of venues still comes Friday.",
                "send the list of venues",
                "author",
                "recipient",
                Some("2026-01-09"),
                0.85,
            )
        }],
    );
    // Then once more, without naming it: the same owner, person, thread and what.
    let m4 = message(
        "m4",
        start().plus(days(2)),
        MAIL,
        MAYA,
        &[YOU],
        THREAD,
        "Shortlist on Friday, as said.",
    );
    model.finds(
        "m4",
        &[promise(
            "Shortlist on Friday, as said.",
            "Send the venue shortlist",
            "author",
            "recipient",
            Some("2026-01-09"),
            0.9,
        )],
    );
    put(&folder, &m3, start().plus(days(1)));
    put(&folder, &m4, start().plus(days(2)));
    let done = c
        .extract(&ByGateway(&gateway), &NoPeople, start().plus(days(2)))
        .unwrap();
    assert_eq!((done.records, done.items, done.mentions), (2, 0, 2));

    let items = c.all().unwrap();
    assert_eq!(
        items
            .iter()
            .filter(|i| i.thread.as_deref() == Some(THREAD))
            .count(),
        2
    );
    let owed = c.item(&owed.id).unwrap().unwrap();
    assert_eq!(owed.mentions, 3);
    assert_eq!(
        owed.sentence, theirs,
        "a mention does not replace the sentence"
    );
    assert_eq!(owed.due, Some(t("2026-01-09T23:59:59Z")));

    // The model was shown the thread's open items when it read the restatement.
    let calls = model.calls();
    let m3_call = calls
        .iter()
        .find(|call| first_record(&call.prompt) == Some("m3"))
        .unwrap();
    assert!(m3_call.prompt.contains(&format!("Open item {}", owed.id)));
}

#[test]
fn a_newly_agreed_date_moves_the_item_and_done_by_it_is_kept_not_broken() {
    let folder = Folder::graduated("extract-move");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let c = folder.commitments();
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let extract = |now| c.extract(&ByGateway(&gateway), &NoPeople, now).unwrap();

    let said = "I'll send the contract by Friday.";
    model.finds(
        "m1",
        &[promise(
            said,
            "send the contract",
            "author",
            "recipient",
            Some("2026-01-09"),
            0.9,
        )],
    );
    put(
        &folder,
        &message("m1", start(), MAIL, MAYA, &[YOU], THREAD, said),
        start(),
    );
    extract(start());
    let id = c
        .all()
        .unwrap()
        .into_iter()
        .find(|i| i.thread.as_deref() == Some(THREAD))
        .unwrap()
        .id;

    // You agree Monday instead.
    let at = t("2026-01-08T10:00:00Z");
    model.finds(
        "m2",
        &[promise(
            "Monday is fine for the contract.",
            "send the contract",
            "recipient",
            "author",
            Some("2026-01-12"),
            0.9,
        )],
    );
    put(
        &folder,
        &message(
            "m2",
            at,
            MAIL,
            YOU,
            &[MAYA],
            THREAD,
            "Monday is fine for the contract.",
        ),
        at,
    );
    let done = extract(at);
    assert_eq!((done.items, done.moved), (0, 1));
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!(
        item.due,
        Some(t("2026-01-12T23:59:59Z")),
        "moved, not a second item"
    );
    assert_eq!(item.state, State::Open);

    // Friday is said again: it was stated before, so it does not move the item back.
    let at = t("2026-01-08T11:00:00Z");
    model.finds(
        "m3",
        &[promise(
            "Not Friday, then.",
            "send the contract",
            "author",
            "recipient",
            Some("2026-01-09"),
            0.8,
        )],
    );
    put(
        &folder,
        &message("m3", at, MAIL, MAYA, &[YOU], THREAD, "Not Friday, then."),
        at,
    );
    assert_eq!(extract(at).moved, 0);
    assert_eq!(
        c.item(&id).unwrap().unwrap().due,
        Some(t("2026-01-12T23:59:59Z"))
    );

    // Past the first date and its grace, before the moved one, Maya sends it.
    let at = t("2026-01-12T09:00:00Z");
    model.finds("m4", &[]);
    model.judges("m4", "done");
    put(
        &folder,
        &message(
            "m4",
            at,
            MAIL,
            MAYA,
            &[YOU],
            THREAD,
            "The contract is attached.",
        ),
        at,
    );
    extract(at);
    c.review(Some(reader), at.plus(hours(1))).unwrap();
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!(
        (item.state, item.kept),
        (State::Done, Some(true)),
        "done by the moved date is kept"
    );
    assert_eq!(
        c.all()
            .unwrap()
            .iter()
            .filter(|i| i.thread.as_deref() == Some(THREAD))
            .count(),
        1
    );
}

#[test]
fn a_promise_between_two_others_or_one_below_half_sure_is_no_item() {
    let folder = Folder::graduated("extract-none");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let c = folder.commitments();
    model.finds(
        "m1",
        &[
            promise(
                "Dan will bring the slides.",
                "bring the slides",
                "dan@example.org",
                "author",
                None,
                0.95,
            ),
            promise(
                "Maybe I could look at it.",
                "look at it",
                "author",
                "recipient",
                None,
                0.4,
            ),
        ],
    );
    put(
        &folder,
        &message(
            "m1",
            start(),
            MAIL,
            MAYA,
            &[YOU],
            THREAD,
            "Dan will bring the slides. Maybe I could look at it.",
        ),
        start(),
    );
    let done = c.extract(&ByGateway(&gateway), &NoPeople, start()).unwrap();
    assert_eq!((done.records, done.items), (1, 0));
}

#[test]
fn a_record_the_model_cannot_read_is_counted_and_not_read_again() {
    let folder = Folder::graduated("extract-failed");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let c = folder.commitments();
    put(
        &folder,
        &message(
            "m1",
            start(),
            MAIL,
            MAYA,
            &[YOU],
            THREAD,
            "An invented note.",
        ),
        start(),
    );
    let done = c.extract(&ByGateway(&gateway), &NoPeople, start()).unwrap();
    assert_eq!((done.records, done.failed, done.items), (1, 1, 0));
    let again = c.extract(&ByGateway(&gateway), &NoPeople, start()).unwrap();
    assert_eq!(again.records, 0);
}

/// Says one handle is the entity `person/maya`.
struct Maya;

impl commitments::People for Maya {
    fn entity(&self, handle: &str) -> Option<kernel::nouns::EntityId> {
        (handle == MAYA).then(|| kernel::nouns::EntityId::new("person/maya"))
    }
}

#[test]
fn the_promises_between_you_and_an_entity_are_found_by_its_handles() {
    let folder = Folder::graduated("extract-between");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let c = folder.commitments();
    model.finds(
        "m1",
        &[promise(
            "I'll send the deck.",
            "send the deck",
            "author",
            "recipient",
            None,
            0.9,
        )],
    );
    model.finds(
        "m2",
        &[promise(
            "I'll read it.",
            "read the deck",
            "author",
            "recipient",
            None,
            0.9,
        )],
    );
    put(
        &folder,
        &message(
            "m1",
            start(),
            MAIL,
            MAYA,
            &[YOU],
            THREAD,
            "I'll send the deck.",
        ),
        start(),
    );
    put(
        &folder,
        &message(
            "m2",
            start().plus(hours(1)),
            MAIL,
            YOU,
            &[MAYA],
            THREAD,
            "I'll read it.",
        ),
        start().plus(hours(1)),
    );
    c.extract(&ByGateway(&gateway), &NoPeople, start().plus(hours(1)))
        .unwrap();

    let maya = kernel::nouns::EntityId::new("person/maya");
    let found = c.between(&maya, &Maya).unwrap();
    let ways: Vec<_> = found.iter().map(|b| (b.way, b.sentence.as_str())).collect();
    use commitments::view::Way;
    assert_eq!(
        ways,
        vec![
            (Way::OwedToYou, "I'll send the deck."),
            (Way::YouOwe, "I'll read it.")
        ]
    );
    assert!(
        c.between(&maya, &NoPeople).unwrap().is_empty(),
        "no one said the handle is hers"
    );
}

/// A promise of yours that a reply quotes is not read again as the sender's.
#[test]
fn the_model_reads_a_reply_without_the_message_it_quotes() {
    let folder = Folder::graduated("extract-quoted");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let reply = message(
        "m1",
        start(),
        MAIL,
        MAYA,
        &[YOU],
        THREAD,
        "Thanks, that works.\n\nFrom: Sam Lee <sam@example.invalid>\n\
         Sent: Monday, January 5, 2026 9:12 AM\nSubject: Train\n\nI'll book the train.",
    );
    model.finds("m1", &[]);
    put(&folder, &reply, start());
    let c = folder.commitments();
    c.extract(&ByGateway(&gateway), &NoPeople, start().plus(hours(2)))
        .unwrap();
    let calls = model.calls();
    let [call] = calls.as_slice() else {
        panic!("one message, one call: {}", calls.len());
    };
    assert!(call.prompt.contains("that works"), "{}", call.prompt);
    assert!(!call.prompt.contains("book the train"), "{}", call.prompt);
}

/// Issue #128, sentence 2: a message a machine sent is passed over without a model call,
/// and is kept as passed over, so the next pass does not read it either.
#[test]
fn a_message_a_machine_sent_costs_no_model_call() {
    let folder = Folder::graduated("extract-automated");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let c = folder.commitments();
    let mut notice = message(
        "n1",
        start(),
        MAIL,
        "builds@code.test",
        &[YOU],
        "build-41",
        "Pipeline 41 passed. I will retry the job by Friday.",
    );
    notice
        .fields
        .insert("automated".into(), kernel::nouns::Value::Bool(true));
    let person = message(
        "m1",
        start().plus(hours(1)),
        MAIL,
        MAYA,
        &[YOU],
        THREAD,
        "Thanks.",
    );
    model.finds("m1", &[]);
    put(&folder, &notice, start());
    put(&folder, &person, start().plus(hours(1)));

    let done = c
        .extract(&ByGateway(&gateway), &NoPeople, start().plus(hours(2)))
        .unwrap();
    assert_eq!((done.records, done.automated, done.failed), (1, 1, 0));
    let read: Vec<String> = model
        .calls()
        .iter()
        .filter_map(|call| support::first_record(&call.prompt).map(str::to_owned))
        .collect();
    assert_eq!(read, ["m1"], "only the person's message reaches the model");

    let again = c
        .extract(&ByGateway(&gateway), &NoPeople, start().plus(hours(3)))
        .unwrap();
    assert_eq!((again.records, again.automated), (0, 0));
    assert_eq!(model.calls().len(), 1);
}
