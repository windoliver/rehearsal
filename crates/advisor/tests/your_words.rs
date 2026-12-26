//! Issue #266: a decision you describe is compared on the options you wrote and on the
//! question you wrote, not on the pack's generic ones. Each test names the numbered
//! sentence of the issue's acceptance it checks. Real components: the people pack's
//! world, a data folder and the situations of package 4.2. No model is called. Every name
//! and text here is invented.

mod situation_support;
mod support;

use std::collections::BTreeMap;

use advisor::delivery::{CheckInKind, Config, Delivery, Silent};
use advisor::situations::{Advisor, Predict, Situation, Stop, UNDO_FOR, Unplayed};
use advisor::status_note;
use commitments::Commitments;
use jiff::tz::TimeZone;
use kernel::nouns::{ChoiceTemplateId, Span};
use scoring::calendar::WorkingHours;
use situation_support::*;
use store::Db;

const SEND_NOW: &str = "people/person_send_now";
const ASK_THEM: &str = "people/person_ask_them";
const NOTHING: &str = "people/person_do_nothing";
const REPLIES: &str = "people/replies_within-v1";

/// The line typed on Today in the issue, with "him" being Tomas.
const LINE: &str = "Should I ask him for it today or wait?";

fn described(name: &str, words: &str, predict: Option<&str>) -> (Db, Situation) {
    let db = fresh(name);
    let world = world();
    let s = Advisor::new(&db, &world, templates())
        .unwrap()
        .with_runs(runs())
        .describe_in_project(words, Some(&tomas()), None, predict, raised())
        .unwrap();
    // What Compare reads is what was stored.
    let stored = Advisor::new(&db, &world, templates()).unwrap().situation(&s.id).unwrap();
    assert_eq!(stored, s);
    (db, s)
}

/// Each choice, with your label for it.
fn labelled(s: &Situation) -> Vec<(&str, Option<&str>)> {
    s.choices.iter().map(|c| (c.choice.as_str(), c.said.as_deref())).collect()
}

// Sentences 1 and 4: the options the words name are the choices, in your words, beside
// the pack choice each was matched to. "Do nothing" and "ask for information first" are
// always listed (design §08), so asking what they think stays, in the pack's words.

#[test]
fn sentence_1_your_two_options_are_the_choices_in_your_words() {
    let (_, s) = described("your-options", LINE, None);
    assert_eq!(
        labelled(&s),
        [(SEND_NOW, Some("Ask today")), (NOTHING, Some("Wait")), (ASK_THEM, None)]
    );
    assert_eq!(s.choices[0].about, "send them the message now");
    assert!(s.unplayed.is_empty());
    assert!(s.job.is_some(), "the choices are played: {:?}", s.note);
}

#[test]
fn sentence_1_an_option_no_choice_does_is_not_played_and_one_sentence_says_why() {
    let (_, s) = described(
        "your-option-unplayed",
        "Should I ask him for it today or cancel the launch?",
        None,
    );
    assert_eq!(labelled(&s), [(SEND_NOW, Some("Ask today")), (NOTHING, None), (ASK_THEM, None)]);
    assert_eq!(
        s.unplayed,
        [Unplayed {
            said: "Cancel the launch".into(),
            why: "“Cancel the launch” could not be played: no choice for a person does that."
                .into(),
            same_as: None,
        }]
    );
}

#[test]
fn sentence_1_two_options_that_are_one_choice_play_it_once_and_say_so() {
    let (_, s) = described(
        "your-options-same",
        "Should I email him tonight or call him tomorrow?",
        None,
    );
    assert_eq!(labelled(&s), [(SEND_NOW, Some("Email tonight")), (NOTHING, None), (ASK_THEM, None)]);
    assert_eq!(
        s.unplayed,
        [Unplayed {
            said: "Call tomorrow".into(),
            why: "“Call tomorrow” could not be played: it is the same choice as “Email tonight”, \
                  send them the message now."
                .into(),
            same_as: Some(ChoiceTemplateId::new(SEND_NOW)),
        }]
    );
}

#[test]
fn sentence_1_words_with_no_options_keep_the_packs_choices() {
    let (_, s) =
        described("no-options", "Should I ask Tomas to look at section two today?", None);
    assert_eq!(labelled(&s), [(SEND_NOW, None), (ASK_THEM, None), (NOTHING, None)]);
    assert!(s.unplayed.is_empty());
}

// A simulation that plays fewer than two of your options cannot choose between them. It says
// so in your words, and with two of them played apart it says nothing.

#[test]
fn options_that_are_not_two_choices_cannot_be_chosen_between() {
    let end = "It cannot say which of your options is better, so no percentage is shown.";
    let one = "The simulation plays “Email tonight” and “Call tomorrow” as one choice: send them \
               the message now.";
    for (name, words, why) in [
        ("same", "Should I email him tonight or call him tomorrow?", Some(one.to_owned())),
        (
            "same-or-none",
            "Should I email him tonight, call him tomorrow or cancel the launch?",
            Some(format!("{one} The simulation cannot play “Cancel the launch”.")),
        ),
        (
            "one-or-none",
            "Should I ask him for it today or cancel the launch?",
            Some("The simulation cannot play “Cancel the launch”.".to_owned()),
        ),
        ("two", LINE, None),
        ("two-and-same", "Should I email him tonight, call him tomorrow or wait?", None),
        ("no-options", "Should I ask Tomas to look at section two today?", None),
    ] {
        let (_, s) = described(&format!("cannot-choose-{name}"), words, None);
        assert_eq!(s.cannot_choose(), why.map(|w| format!("{w} {end}")), "{words}");
    }
    let s = about_atlas("cannot-choose-none", "Should we cut scope on Atlas or move its milestone?");
    let none = "The simulation cannot play “Cut scope on Atlas” and “Move its milestone”.";
    assert_eq!(s.cannot_choose(), Some(format!("{none} {end}")));
}

// The choice taken keeps those words in what comes after it. The action item, the check-ins
// and the status note said "send them the message now", a choice Compare had not shown.

#[test]
fn sentence_1_a_choice_you_took_keeps_your_words_afterwards() {
    let (db, s) = described("your-words-after", LINE, None);
    let world = world();
    let took = raised().plus(Span(3_600));
    let stop = Stop { line: "He is on leave".into(), on: took.plus(Span(2 * 86_400)) };
    let advisor = Advisor::new(&db, &world, templates()).unwrap().with_runs(runs());
    advisor.simulate(raised()).unwrap();
    advisor.take_with(&s.id, SEND_NOW, Some(&stop), took).unwrap();

    let note = status_note::draft(&db, &world, &TimeZone::UTC, 12, took.plus(Span(60))).unwrap();
    assert!(note.text.contains("- Decided: Ask today, on \u{201c}Should I ask him"), "{}", note.text);

    let config = Config { zone: TimeZone::UTC, review: None, ..Config::default() };
    let d = Delivery::new(&db, &world, config).unwrap();
    let hours = WorkingHours::office(TimeZone::UTC);
    let made = d.link(&templates(), &hours, took.plus(UNDO_FOR).plus(Span(60))).unwrap();
    let items = Commitments::open(&db).unwrap().all().unwrap();
    let step = items.iter().find(|i| i.id == made.items[0]).unwrap();
    assert_eq!(step.what, "Ask today");

    // The stop line's question on its day, and the look back once every forecast is due.
    for (kind, days) in [(CheckInKind::Plan, 2), (CheckInKind::AfterChoice, 30)] {
        d.tick(&[], &Silent, took.plus(Span(days * 86_400 + 60))).unwrap();
        let asked = d.check_ins().unwrap().into_iter().find(|c| c.kind == kind).unwrap();
        assert!(asked.text.starts_with("you took \"Ask today\""), "{}", asked.text);
    }
}

// Sentences 2 and 4: what you wrote you want to predict comes first. A question no rule
// can settle is named as such, with the nearest one a rule can.

#[test]
fn sentence_2_a_question_no_pack_can_settle_names_the_nearest_one() {
    let (_, s) = described("your-question", LINE, Some("Will the test report arrive by Friday?"));
    assert_eq!(
        s.predict,
        Some(Predict {
            text: "Will the test report arrive by Friday?".into(),
            answered_by: None,
            nearest: Some(REPLIES.into()),
            why: Some(
                "No rule can answer “Will the test report arrive by Friday?” The nearest \
                 question it can answer is “Do they reply within two days?”"
                    .into()
            ),
        })
    );
    assert!(s.weights.is_empty(), "the ranking is the pack's own: {:?}", s.weights);
}

#[test]
fn sentence_2_a_question_a_rule_answers_ranks_the_choices() {
    let (_, s) = described("your-question-answered", LINE, Some("Will Tomas answer within two days?"));
    let p = s.predict.as_ref().unwrap();
    assert_eq!(p.answered_by.as_ref().map(|q| q.as_str()), Some(REPLIES));
    assert_eq!((p.nearest.as_ref(), p.why.as_ref()), (None, None));
    assert_eq!(s.weights, BTreeMap::from([(format!("{REPLIES}/yes"), 1.0)]));
}

// Sentence 3: the header is your decision, as you wrote it.

#[test]
fn sentence_3_the_title_is_still_your_decision() {
    let (_, s) = described("your-title", LINE, Some("Will the test report arrive by Friday?"));
    assert_eq!(s.text, LINE);
}

// Issue 275, a gap the dry run found in sentence 1, on a decision about a project: an
// option is played as the choice that does what it says, never as one that only shares a
// noun with it, or as the one choice that injects something.

/// `words` described about the work pack's invented project Atlas.
fn about_atlas(name: &str, words: &str) -> Situation {
    let packs = pack_dir().join("..");
    let people = kernel::schema::load_pack(&packs.join("people"), &[]).expect("people loads");
    let work = kernel::schema::load_pack(&packs.join("work"), &[&people]).expect("work loads");
    let fixtures = kernel::schema::fixtures::load_fixtures(&work).expect("its fixtures load");
    let db = Db::create(&support::scratch(name)).expect("a new data folder");
    support::observe(&db, &fixtures.events);
    let (templates, problems) = advisor::triggers::load(&[people, work]);
    assert!(problems.is_empty(), "{problems:?}");
    Advisor::new(&db, &fixtures.world, templates)
        .unwrap()
        .with_runs(runs())
        .describe(words, Some(&kernel::nouns::EntityId::new("atlas")), raised())
        .unwrap()
}

const KEEP_SCOPE: &str = "work/hold_scope";
const ASK_OWNER: &str = "work/ask_owner";
const WAIT: &str = "work/wait";

#[test]
fn sentence_1_cutting_scope_is_not_played_as_keeping_it() {
    let s = about_atlas("cut-scope", "Should we cut scope on Atlas or move its milestone?");
    // "Keep its scope and let its date pass" shares only "scope" with "cut scope". With
    // neither option played, the choices are the pack's own.
    assert_eq!(labelled(&s), [(KEEP_SCOPE, None), (ASK_OWNER, None), (WAIT, None)]);
    assert_eq!(
        s.unplayed.iter().map(|u| u.why.as_str()).collect::<Vec<_>>(),
        [
            "“Cut scope on Atlas” could not be played: no choice for a project does that.",
            "“Move its milestone” could not be played: no choice for a project does that.",
        ]
    );
}

#[test]
fn sentence_1_asking_its_owner_is_the_choice_that_asks_its_owner() {
    for (name, words, label) in [
        ("ask-owner", "Should we ask its owner or wait?", "Ask its owner"),
        ("ask-owner-where", "Should we ask its owner where it stands or wait?", "Ask its owner where stands"),
    ] {
        let s = about_atlas(name, words);
        assert_eq!(labelled(&s), [(ASK_OWNER, Some(label)), (WAIT, Some("Wait"))], "{words}");
    }
}

#[test]
fn sentence_1_keeping_its_scope_is_still_the_choice_that_keeps_it() {
    let s = about_atlas("keep-scope", "Should we keep its scope or wait?");
    assert_eq!(labelled(&s), [(KEEP_SCOPE, Some("Keep its scope")), (WAIT, Some("Wait")), (ASK_OWNER, None)]);
}
