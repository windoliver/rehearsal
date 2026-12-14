//! Issue #132: a first draft of a reply. Each test names the numbered sentence of the
//! issue's acceptance it checks. Real components throughout: the people pack's world, a
//! data folder, the situations of package 4.2, and the gateway with its cache and call
//! log. Drafts replay stored responses; no test calls a model. Every name and text here
//! is invented.

#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;
mod rehearse_support;
mod situation_support;
mod support;

use std::sync::{Arc, Mutex};

use advisor::rehearse::{Channel, Error, Rehearse, SUGGESTION, WRITES};
use advisor::situations::{Advisor, Situation};
use fidelity_support::{SOURCE, e, t0};
use kernel::api::{Cut, LogId, Store};
use kernel::engine::World;
use kernel::nouns::{ChoiceTemplateId, Time, Value};
use rehearse_support::{
    ASK_DRAFT, ASSUMED, SEND_DRAFT, first_draft_log, folder, leaks, world, writer,
};
use situation_support::{raised, read_to, runs, templates, the_situation};
use store::Db;

/// What Tomas asked you, in the record that raised his situation.
const TOMAS_ASK: &str =
    "Could you send me the launch dates by Thursday? I need them for the review.";

const SEND_NOW: &str = "people/person_send_now";
const ASK_THEM: &str = "people/person_ask_them";
const NOTHING: &str = "people/person_do_nothing";

fn choice(id: &str) -> ChoiceTemplateId {
    ChoiceTemplateId::new(id)
}

/// A folder in which Tomas's unanswered ask, with its words, from `source`, raised a
/// situation about him.
fn asked(name: &str, source: &str) -> (Db, World, Situation) {
    let db = Db::create(&support::scratch(name)).expect("a new data folder");
    let (world, mut events) = support::people();
    let ask = events
        .iter_mut()
        .find(|e| e.id.as_str() == "ev-06")
        .expect("Tomas's ask in the fixtures");
    ask.fields
        .insert("body_text".into(), Value::Text(TOMAS_ASK.into()));
    ask.fields.insert(
        "seen_via".into(),
        Value::Text(serde_json::json!([{ "source": source }]).to_string()),
    );
    support::observe(&db, &events);
    read_to(&db, raised(), raised());
    let s = {
        let advisor = Advisor::new(&db, &world, templates())
            .unwrap()
            .with_runs(runs());
        advisor.pass(raised()).unwrap();
        the_situation(&advisor)
    };
    assert_eq!(s.raised_by.as_ref().map(|e| e.as_str()), Some("ev-06"));
    (db, world, s)
}

fn rows(db: &Db, log: LogId) -> usize {
    db.read(
        log,
        &Cut {
            recorded_at: Time(i64::MAX / 4),
        },
    )
    .unwrap()
    .rows
    .len()
}

fn rehearsals(db: &Db) -> i64 {
    db.read_sql(|c| c.query_row("SELECT count(*) FROM rehearse_rehearsals", [], |r| r.get(0)))
        .unwrap()
}

fn prompts(seen: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    seen.lock().unwrap().clone()
}

// ---------------------------------------------------------------------------
// Sentence 1: from a situation's "send now" or "ask them" choice you can ask for a first
// draft. It answers the ask in the cited record and lists what it assumed.

#[test]
fn sentence_1_send_now_and_ask_them_answer_the_cited_record_and_list_what_they_assumed() {
    let (db, world, s) = asked("first-record", SOURCE);
    let seen = Arc::default();
    let writer = writer(&db, &seen);
    let r = Rehearse::open(&db, &world, None).unwrap();
    for (id, want) in [(SEND_NOW, SEND_DRAFT), (ASK_THEM, ASK_DRAFT)] {
        let d = r
            .first_draft(
                Some(&writer),
                &s.id,
                &choice(id),
                Channel::Message,
                raised(),
            )
            .unwrap();
        assert_eq!(d.draft.as_deref(), Some(want), "{d:?}");
        assert_eq!(d.assumed, ASSUMED, "{d:?}");
        assert_eq!(d.record, s.raised_by, "{d:?}");
        assert_eq!((&d.person, &d.why), (&s.subject, &None), "{d:?}");
    }
    // Each prompt carried the ask, as a record of its source, and what you may do.
    let seen = prompts(&seen);
    assert_eq!(seen.len(), 2);
    let record = format!("<item source=\"{SOURCE}\" record=\"ev-06\">\n{TOMAS_ASK}\n</item>");
    assert!(seen.iter().all(|p| p.contains(&record)), "{seen:#?}");
    assert!(
        seen[0].contains("You may send them the message now."),
        "{}",
        seen[0]
    );
    assert!(
        seen[1].contains("You may ask them what they think"),
        "{}",
        seen[1]
    );
}

#[test]
fn sentence_1_a_described_situation_is_answered_from_your_own_words() {
    let db = folder("first-described");
    let world = world();
    let words = "Ann asked for the launch dates in writing";
    let s = Advisor::new(&db, &world, templates())
        .unwrap()
        .describe(words, Some(&e("ann")), t0())
        .unwrap();
    let seen = Arc::default();
    let d = Rehearse::open(&db, &world, None)
        .unwrap()
        .first_draft(
            Some(&writer(&db, &seen)),
            &s.id,
            &choice(SEND_NOW),
            Channel::Email,
            t0(),
        )
        .unwrap();
    assert_eq!(d.draft.as_deref(), Some(SEND_DRAFT), "{d:?}");
    let seen = prompts(&seen);
    assert!(
        seen[0].contains(&format!("<item from=\"you\">\n{words}\n</item>")),
        "{}",
        seen[0]
    );
    assert!(seen[0].contains("in an email."), "{}", seen[0]);
}

#[test]
fn sentence_1_only_a_choice_that_writes_to_one_person_with_words_to_answer_gets_a_draft() {
    // Tomas's ask as the fixtures keep it holds no words: no draft, and no call.
    let db = situation_support::shown("first-silent");
    let world = situation_support::world();
    let s = the_situation(&Advisor::new(&db, &world, templates()).unwrap());
    let r = Rehearse::open(&db, &world, None).unwrap();
    let seen = Arc::default();
    let writer = writer(&db, &seen);
    let d = r
        .first_draft(
            Some(&writer),
            &s.id,
            &choice(SEND_NOW),
            Channel::Message,
            raised(),
        )
        .unwrap();
    assert_eq!(d.draft, None, "{d:?}");
    assert_eq!(
        d.why.as_deref(),
        Some("the record it cites holds no words to answer")
    );
    // "Do nothing" writes to no one; a team is not one person.
    let nothing = r.first_draft(
        Some(&writer),
        &s.id,
        &choice(NOTHING),
        Channel::Message,
        raised(),
    );
    assert!(matches!(nothing, Err(Error::Invalid(_))), "{nothing:?}");
    let team = Advisor::new(&db, &world, templates())
        .unwrap()
        .describe(
            "Should I ask the storage team first?",
            Some(&e("storage")),
            raised(),
        )
        .unwrap();
    let asking = team
        .choices
        .iter()
        .find(|c| c.choice.as_str() == "people/team_ask_them")
        .expect("the team's ask-them choice");
    let to_team = r.first_draft(
        Some(&writer),
        &team.id,
        &asking.choice,
        Channel::Message,
        raised(),
    );
    assert!(matches!(to_team, Err(Error::Invalid(_))), "{to_team:?}");
    assert!(prompts(&seen).is_empty());
    assert_eq!(first_draft_log(&db, "stored"), 0);
}

// ---------------------------------------------------------------------------
// Sentence 2: a draft is a suggestion. It is never shown as a forecast and it commits
// nothing, like a rehearsal turn.

#[test]
fn sentence_2_a_draft_is_a_suggestion_that_commits_nothing() {
    let (db, world, s) = asked("first-commits", SOURCE);
    let (ledger, observed) = (rows(&db, LogId::Ledger), rows(&db, LogId::Observed));
    let r = Rehearse::open(&db, &world, None).unwrap();
    let d = r
        .first_draft(
            Some(&writer(&db, &Arc::default())),
            &s.id,
            &choice(SEND_NOW),
            Channel::Message,
            raised(),
        )
        .unwrap();
    assert!(d.draft.is_some(), "{d:?}");
    assert_eq!((d.basis, d.commits), (SUGGESTION, WRITES));
    let v = serde_json::to_value(&d).unwrap();
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "assumed",
            "basis",
            "channel",
            "choice",
            "commits",
            "draft",
            "person",
            "record",
            "situation"
        ],
        "a draft and what it assumed, and no forecast, sample or stance: {v}"
    );
    assert!(leaks(&v.to_string()).is_empty(), "{v}");
    assert_eq!(rows(&db, LogId::Ledger), ledger, "no forecast");
    assert_eq!(
        rows(&db, LogId::Observed),
        observed,
        "no event, nothing sent"
    );
    assert_eq!(rehearsals(&db), 0, "no rehearsal");
    let after = Advisor::new(&db, &world, templates())
        .unwrap()
        .situation(&s.id)
        .unwrap();
    assert_eq!(
        after, s,
        "the situation and its choices' forecasts are as they were"
    );
}

// ---------------------------------------------------------------------------
// Sentence 3: it goes through the gateway under the folder's privacy rules. Tests replay
// stored responses.

#[test]
fn sentence_3_a_second_ask_reads_the_same_words_from_the_cache() {
    let (db, world, s) = asked("first-cache", SOURCE);
    let r = Rehearse::open(&db, &world, None).unwrap();
    let seen = Arc::default();
    let ask = |at: Time| {
        // A new gateway each time, as each request to the server opens one.
        r.first_draft(
            Some(&writer(&db, &seen)),
            &s.id,
            &choice(SEND_NOW),
            Channel::Message,
            at,
        )
        .unwrap()
    };
    let first = ask(raised());
    let again = ask(raised().plus(kernel::nouns::Span(3_600)));
    assert_eq!(first, again);
    assert_eq!(prompts(&seen).len(), 1, "the model was asked once");
    assert_eq!(
        (first_draft_log(&db, "stored"), first_draft_log(&db, "hit")),
        (1, 1)
    );
}

#[test]
fn sentence_3_work_data_never_reaches_an_endpoint_not_approved_for_it() {
    // A source the settings do not name is work data; the endpoint is not approved for it.
    let (db, world, s) = asked("first-work", "work-mail");
    let r = Rehearse::open(&db, &world, None).unwrap();
    let seen = Arc::default();
    let d = r
        .first_draft(
            Some(&writer(&db, &seen)),
            &s.id,
            &choice(SEND_NOW),
            Channel::Message,
            raised(),
        )
        .unwrap();
    assert_eq!(d.draft, None, "{d:?}");
    let why = d.why.unwrap();
    assert_eq!(
        why,
        "the gateway refused it: no endpoint is approved for work data; approve a local or \
         employer-approved one in settings"
    );
    assert!(prompts(&seen).is_empty());
    assert_eq!(first_draft_log(&db, "stored"), 0);

    // With no model set up to read your records, nothing is asked at all.
    let d = r
        .first_draft(None, &s.id, &choice(SEND_NOW), Channel::Message, raised())
        .unwrap();
    assert_eq!(d.draft, None);
    assert_eq!(
        d.why.as_deref(),
        Some("no model is set up to read your records")
    );
}
