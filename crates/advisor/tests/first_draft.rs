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

use advisor::rehearse::{Advice, Channel, Error, Rehearse, SUGGESTION, WRITES};
use advisor::situations::{Advisor, Situation};
use fidelity_support::{SOURCE, e, t0};
use kernel::api::{Cut, LogId, Store};
use kernel::engine::World;
use kernel::nouns::{ChoiceTemplateId, EventId, SourceId, Span, Time, Value};
use memory::{Episode, Line, Memory};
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
            "situation",
            "voice"
        ],
        "a draft, what it assumed and whose voice it is in, and no forecast, sample or \
         stance: {v}"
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

// ---------------------------------------------------------------------------
// Issue #133: first drafts use your own card, read from messages you sent. With too few
// of them it is not used, and the draft says so.

/// Message `n` you sent Tomas, from `source`, `n` days into the month before his ask.
fn you_wrote(db: &Db, n: i64, source: &str) {
    let at = raised().plus(Span((n - 20) * 86_400));
    let episode = Episode {
        id: format!("ep-you-{n}"),
        thread: format!("th-you-{n}"),
        about: vec![e("tomas")],
        lines: vec![Line {
            record: EventId::new(format!("you-{n}")),
            source: SourceId::new(source),
            at,
            from: "me".into(),
            text: "Hi Tomas,\nCould you check the seating plan before Friday?\nThanks".into(),
        }],
        importance: 0.5,
    };
    Memory::open(db)
        .unwrap()
        .store_episode(&episode, at.plus(Span(3_600)))
        .unwrap();
}

#[test]
fn issue_133_a_first_draft_uses_your_card_and_says_so_when_too_few_messages_are_stored() {
    let (db, world, s) = asked("first-voice", SOURCE);
    let r = Rehearse::open(&db, &world, None).unwrap();
    let seen = Arc::default();
    let ask = |at: Time| {
        r.first_draft(
            Some(&writer(&db, &seen)),
            &s.id,
            &choice(SEND_NOW),
            Channel::Message,
            at,
        )
        .unwrap()
    };
    for n in 0..4 {
        you_wrote(&db, n, SOURCE);
    }
    let few = ask(raised());
    assert_eq!(few.draft.as_deref(), Some(SEND_DRAFT), "{few:?}");
    assert_eq!(
        few.voice.as_deref(),
        Some(
            "Not written in your voice: only 4 of your sent messages are stored, and 5 are \
             needed."
        )
    );
    assert!(!prompts(&seen)[0].contains("You open with"), "{seen:?}");

    // One more, and the card goes in, with nothing left to say about it.
    you_wrote(&db, 4, SOURCE);
    let (ledger, observed) = (rows(&db, LogId::Ledger), rows(&db, LogId::Observed));
    let enough = ask(raised());
    assert_eq!(enough.draft.as_deref(), Some(SEND_DRAFT), "{enough:?}");
    assert_eq!(enough.voice, None);
    let prompt = prompts(&seen)[1].clone();
    for line in [
        "You open with “Hi” in 5 of 5 messages.",
        "You close with “Thanks” in 5 of 5 messages.",
        "You write in English in 5 of 5 messages.",
        "You ask with “could you” in 5 of 5 requests.",
    ] {
        assert!(prompt.contains(line), "{line}: {prompt}");
    }
    assert!(prompt.contains(TOMAS_ASK), "it still answers the ask");
    assert_eq!(
        (rows(&db, LogId::Ledger), rows(&db, LogId::Observed)),
        (ledger, observed),
        "your card feeds no forecast"
    );

    // The same card days later is the same prompt, so the same words from the cache.
    assert_eq!(ask(raised().plus(Span(3 * 86_400))), enough);
    assert_eq!(prompts(&seen).len(), 2);

    // Your edit of a line is what the next draft reads.
    Memory::open(&db)
        .unwrap()
        .edit_voice("opening", "I open with the first name alone.", raised())
        .unwrap();
    ask(raised());
    let edited = prompts(&seen)[2].clone();
    assert!(
        edited.contains("I open with the first name alone."),
        "{edited}"
    );
    assert!(!edited.contains("You open with"), "{edited}");
}

#[test]
fn issue_133_a_card_read_from_work_mail_never_costs_a_personal_ask_its_draft() {
    // Tomas's ask is personal and may go to the endpoint. Your card was read from work
    // mail, which may not: the draft is written without it and says why.
    let (db, world, s) = asked("first-voice-work", SOURCE);
    for n in 0..5 {
        you_wrote(&db, n, "work-mail");
    }
    let seen = Arc::default();
    let d = Rehearse::open(&db, &world, None)
        .unwrap()
        .first_draft(
            Some(&writer(&db, &seen)),
            &s.id,
            &choice(SEND_NOW),
            Channel::Message,
            raised(),
        )
        .unwrap();
    assert_eq!(d.draft.as_deref(), Some(SEND_DRAFT), "{d:?}");
    assert_eq!(
        d.voice.as_deref(),
        Some(
            "Not written in your voice: no endpoint is approved for work data; approve a \
             local or employer-approved one in settings."
        )
    );
    let seen = prompts(&seen);
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].contains("You open with"), "{}", seen[0]);
}

// ---------------------------------------------------------------------------
// Issue 337, sentences 7 and 8: a draft names the guidance it says it followed, and with
// none to follow it is written as before.

/// Writes a draft that says it followed the second point, and a tenth that does not exist.
struct Follows(Arc<Mutex<Vec<String>>>);

impl kernel::api::ModelPort for Follows {
    fn call(
        &self,
        call: &kernel::api::Call,
    ) -> Result<kernel::api::Reply, kernel::api::ModelError> {
        self.0.lock().unwrap().push(call.prompt.clone());
        let reply = serde_json::json!({"draft": SEND_DRAFT, "assumed": [], "used": [2, 10]});
        Ok(kernel::api::Reply {
            text: reply.to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

#[test]
fn issue_337_a_draft_names_only_the_guidance_it_says_it_followed() {
    let (db, world, s) = asked("first-guided", SOURCE);
    let r = Rehearse::open(&db, &world, None).unwrap();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let mut registry = gateway::Registry::default();
    advisor::rehearse::register(&mut registry).unwrap();
    let port: Arc<dyn gateway::Endpoint> = Arc::new(gateway::Port(Follows(seen.clone())));
    let guided = gateway::Gateway::with_endpoints(
        Arc::new(Db::open(db.root()).unwrap()),
        fidelity_support::settings(),
        registry,
        [("main".to_owned(), port)].into(),
    )
    .unwrap();
    let advice = |id: &str, text: &str| Advice {
        id: id.into(),
        text: text.into(),
    };
    let points = [advice("a", "Keep it short."), advice("b", "Name a date.")];
    let send = choice(SEND_NOW);
    let draft = r
        .first_draft_with(
            Some(&guided),
            &s.id,
            &send,
            Channel::Message,
            &points,
            raised(),
        )
        .unwrap();
    assert_eq!(draft.draft.as_deref(), Some(SEND_DRAFT));
    assert_eq!(
        draft.followed,
        ["b"],
        "a number the model made up names nothing"
    );
    let prompt = prompts(&seen).remove(0);
    assert!(
        prompt.contains("Guidance 1: Keep it short.")
            && prompt.contains("Guidance 2: Name a date.")
    );

    // The plain prompt carries none of it: its stored reply has no `used` to read.
    let plain = Arc::default();
    let draft = r
        .first_draft_with(
            Some(&writer(&db, &plain)),
            &s.id,
            &send,
            Channel::Message,
            &[],
            raised(),
        )
        .unwrap();
    assert_eq!(draft.draft.as_deref(), Some(SEND_DRAFT));
    assert!(draft.followed.is_empty());
    assert!(!prompts(&plain)[0].contains("Guidance"));
}
