//! Issue #266: a decision you describe is compared on the options you wrote and on the
//! question you wrote, not on the pack's generic ones. Each test names the numbered
//! sentence of the issue's acceptance it checks. Real components: the people pack's
//! world, a data folder and the situations of package 4.2. No model is called. Every name
//! and text here is invented.

mod situation_support;
mod support;

use std::collections::BTreeMap;

use advisor::situations::{Advisor, Predict, Situation, Unplayed};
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
