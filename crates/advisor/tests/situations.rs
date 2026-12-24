//! Package 4.2, situations and choices, and a pick only when earned. Each test names the
//! sentence of issue #25 it checks: "Build n" for what it builds, "Done n" for when it
//! is done. Real components throughout: the people pack, a data folder, the run sets of
//! package 4.1 and the scoring crate's settle. No model is called.

mod situation_support;
mod support;

use std::collections::{BTreeMap, BTreeSet};

use advisor::runs::Runner;
use advisor::situations::{
    APP_READING, APP_SOURCE, Advisor, BY_MESSAGE, By, Cue, DESCRIBED_EVENT, ENDED, Error, Fc,
    OTHER, Record, Role, State, Stop, TOOK, UNDO_FOR, Verdict, gate,
};
use advisor::triggers::{self, DESCRIBED, Mode};
use kernel::api::{LogId, Row, Store};
use kernel::ledger::{Origin, Resolved};
use kernel::nouns::{
    Belief, BeliefId, BeliefState, ChoiceTemplateId, EntityId, EventId, Span, Time, Value,
};
use kernel::questions::{Distribution, VoidReason};
use kernel::schema::{Grounding, Pack, Undo, load_pack};
use scoring::ledger::Ledger;
use situation_support::*;

const TRIGGER: &str = "people/unanswered_ask-v1";
const SEND_NOW: &str = "people/person_send_now";
const ASK_THEM: &str = "people/person_ask_them";
const NOTHING: &str = "people/person_do_nothing";
const HOUR: Span = Span(3_600);

fn later(hours: i64) -> Time {
    raised().plus(Span(hours * 3_600))
}

fn advisor<'a>(db: &'a store::Db, world: &'a kernel::engine::World) -> Advisor<'a> {
    Advisor::new(db, world, templates())
        .unwrap()
        .with_runs(runs())
}

fn ledger(db: &store::Db) -> Ledger {
    Ledger::read(db, Time(i64::MAX / 4)).unwrap()
}

// ---------------------------------------------------------------------------
// Build 1: triggers run on every sync, one open situation per trigger and subject.

#[test]
fn a_trigger_raises_one_open_situation_per_trigger_and_subject() {
    let db = fresh("one-per-subject");
    let world = world();
    let advisor = advisor(&db, &world);

    let first = advisor.pass(raised()).unwrap();
    assert_eq!(first.raised.len(), 1, "{first:?}");
    let s = the_situation(&advisor);
    assert_eq!(s.trigger, TRIGGER);
    assert_eq!(
        s.subject,
        tomas(),
        "Maya answered her ask: only Tomas's is open"
    );
    assert_eq!(s.raised_by, Some(EventId::new("ev-06")));

    let again = advisor.pass(later(1)).unwrap();
    assert!(
        again.raised.is_empty(),
        "a second sync raises nothing: {again:?}"
    );

    // Tomas asks again while the first is open: still one open situation for him.
    record(&db, "ev-90", "people/asked_you", later(2), &["tomas"], &[]);
    read_to(&db, later(60), later(60));
    let while_open = advisor.pass(later(60)).unwrap();
    assert!(while_open.raised.is_empty(), "{while_open:?}");
    assert_eq!(
        while_open.expired.len(),
        1,
        "the first reached its deadline"
    );

    // Once the first has ended, the new ask raises its own.
    let after = advisor.pass(later(61)).unwrap();
    assert_eq!(after.raised.len(), 1, "{after:?}");
    let all = advisor.situations().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].raised_by, Some(EventId::new("ev-90")));
    assert_eq!(advisor.pending().unwrap().len(), 1);
}

// ---------------------------------------------------------------------------
// Build 4, Done 3: 2 to 4 choices, each with why it is there; "do nothing" and "ask for
// information first" always among them.

#[test]
fn every_situation_lists_do_nothing_and_ask_first_each_with_why() {
    let db = shown("choices");
    let world = world();
    let advisor = advisor(&db, &world);
    let raised_one = the_situation(&advisor);
    let described = advisor
        .describe("Tomas wants the on-call week swapped", None, later(1))
        .unwrap();
    for s in [raised_one, described] {
        assert!((2..=4).contains(&s.choices.len()), "{:?}", s.choices);
        assert_eq!(choice_with(&s, Role::DoNothing).choice.as_str(), NOTHING);
        assert_eq!(choice_with(&s, Role::AskFirst).choice.as_str(), ASK_THEM);
        for c in &s.choices {
            assert!(
                !c.why.trim().is_empty(),
                "{} says why it is there",
                c.choice
            );
        }
    }
}

#[test]
fn a_trigger_whose_choices_leave_out_do_nothing_or_asking_raises_nothing() {
    let world = world();
    for (left, missing) in [
        (vec![SEND_NOW, ASK_THEM], "do nothing"),
        (vec![SEND_NOW, NOTHING], "ask for information first"),
    ] {
        let db = fresh("without-a-choice");
        let mut ts = templates();
        let t = ts.iter_mut().find(|t| t.trigger == TRIGGER).unwrap();
        t.opens.choices = left.iter().map(|c| ChoiceTemplateId::new(*c)).collect();
        let advisor = Advisor::new(&db, &world, ts).unwrap().with_runs(runs());
        let passed = advisor.pass(raised()).unwrap();
        assert!(passed.raised.is_empty(), "{passed:?}");
        assert!(
            passed.problems.iter().any(|p| p.contains(missing)),
            "{passed:?}"
        );
        assert!(advisor.situations().unwrap().is_empty());
    }
}

// ---------------------------------------------------------------------------
// Build 5: a filled question must pass its template's schema, or no forecast is made for
// it; an outcome no template covers is shown as "not forecast".

#[test]
fn a_question_nothing_here_settles_gets_no_forecast_and_an_outcome_none_covers_is_not_forecast() {
    let db = fresh("not-forecast");
    let world = world();
    let mut ts = templates();
    let t = ts.iter_mut().find(|t| t.trigger == TRIGGER).unwrap();
    t.weights = BTreeMap::from([
        ("people/replies_within-v1/yes".to_owned(), 1.0),
        ("people/stance-v1/5".to_owned(), 0.5),
    ]);
    let advisor = Advisor::new(&db, &world, ts).unwrap().with_runs(runs());
    advisor.pass(raised()).unwrap();
    let s = the_situation(&advisor);
    assert!(s.job.is_some(), "the choices are played: {:?}", s.note);

    let ask = choice_with(&s, Role::AskFirst);
    let opened = |q: &str| ask.opens.iter().find(|o| o.template.as_str() == q).unwrap();
    assert!(opened("people/replies_within-v1").forecast);
    let stance = opened("people/stance-v1");
    assert!(!stance.forecast);
    assert!(
        stance
            .why_not
            .as_deref()
            .unwrap()
            .contains("Nothing in your records shows the answer"),
        "{stance:?}"
    );
    let after = opened("people/reply_after-v1");
    assert!(
        !after.forecast,
        "a number is shown as a spread, not committed"
    );

    for c in &s.choices {
        assert_eq!(
            c.not_forecast,
            vec!["people/stance-v1/5".to_owned()],
            "{}",
            c.choice
        );
        assert!(!c.forecast().any(|q| q.as_str() == "people/stance-v1"));
    }
    let card = advisor.card(&s.id, raised()).unwrap();
    assert!(card.choices.iter().all(|c| c.not_forecast.len() == 1));
    assert!(card.choices[0].no_forecast.contains_key("people/stance-v1"));
}

// ---------------------------------------------------------------------------
// Build 7: ranking on the template's outcomes and weights, which you can change; a
// sensitivity line says what change would flip the lead.

#[test]
fn the_card_says_what_would_flip_the_lead_and_new_weights_play_the_choices_again() {
    let db = shown("weights");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let card = advisor.card(&s.id, later(1)).unwrap();
    let line = card.sensitivity.expect("a sensitivity line");
    assert!(!line.trim().is_empty());
    assert!(card.choices.iter().all(|c| c.lead.is_some()));

    let before = s.job.clone().unwrap();
    let weighed = advisor
        .weigh(
            &s.id,
            BTreeMap::from([("people/replies_within-v1/yes".to_owned(), 2.0)]),
            later(1),
        )
        .unwrap();
    assert_eq!(
        weighed.state,
        State::Raised,
        "played again under the new weights"
    );
    assert_ne!(weighed.job.as_ref(), Some(&before));
    assert_eq!(weighed.jobs_before, vec![before]);
    assert_eq!(weighed.weights["people/replies_within-v1/yes"], 2.0);
    let refused = advisor.weigh(
        &s.id,
        BTreeMap::from([("people/replies_within-v1/yes".to_owned(), -1.0)]),
        later(1),
    );
    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
}

// ---------------------------------------------------------------------------
// Builds 8 and 9, Done 2: no pick is shown when the gate fails.

#[test]
fn with_no_scored_record_the_situation_is_held_back_and_shows_no_pick() {
    let db = shown("held-back");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    assert_eq!(s.state, State::Shown);
    let verdict = s.verdict.clone().unwrap();
    assert!(matches!(verdict, Verdict::HeldBack { .. }), "{verdict:?}");
    assert!(verdict.why().contains("no scored record"), "{verdict:?}");
    assert_eq!(verdict.pick(), None);
    assert_eq!(s.held_since, Some(raised()));
    let card = advisor.card(&s.id, later(1)).unwrap();
    assert_eq!(card.record.unwrap().scored, 0);
}

#[test]
fn a_pick_needs_thirty_scored_forecasts_that_beat_baselines_a_clear_gap_and_a_lead_that_survives_doubled_weights()
 {
    let db = shown("gate");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let runner = Runner::new(&db, &world).unwrap();
    let real = runner.shown(s.job.as_ref().unwrap(), later(1)).unwrap();

    // The real run set's shape, with the numbers each case needs.
    let mut clear = real.clone();
    let lead = clear.choices[0].choice.clone();
    clear.leader = Some(lead.clone());
    for (i, c) in clear.choices.iter_mut().enumerate() {
        (c.lead.low, c.lead.high) = if i == 0 { (0.7, 0.9) } else { (0.1, 0.3) };
    }
    clear.sensitivity.low = None;
    clear.sensitivity.high = None;
    clear.sensitivity.survives_weights = true;
    clear.runs.per_choice = 40;
    let with_gap = |s: &advisor::runs::Shown, low: f64| -> advisor::runs::Shown {
        let mut value = serde_json::to_value(s).unwrap();
        value["order"] = serde_json::json!({"leader":s.choices[0].choice,"runner_up":s.choices[1].choice,"pairs":40,"estimate":0.15,"low":low,"high":0.3,"identical":false});
        serde_json::from_value(value).unwrap()
    };
    let legacy = clear.clone();
    let clear = with_gap(&clear, 0.01);
    let earned = Record {
        setup: "set-up".into(),
        scored: 30,
        compared: 30,
        beats_baselines: true,
    };
    let picked = gate::verdict(&clear, &earned, None);
    assert_eq!(picked.pick(), Some(&lead), "{picked:?}");

    let no_pick = |shown: &advisor::runs::Shown, record: &Record, withheld: Option<&str>| {
        let v = gate::verdict(shown, record, withheld);
        assert!(matches!(v, Verdict::NoPick { .. }), "{v:?}");
        v.why().to_owned()
    };
    let mut overlap = clear.clone();
    overlap.choices[1].lead.high = 0.75;
    assert_eq!(gate::verdict(&overlap, &earned, None).pick(), Some(&lead));
    assert!(no_pick(&with_gap(&clear, 0.0), &earned, None).contains("99%"));
    no_pick(&legacy, &earned, None);
    let mut partial = clear.clone();
    partial.partial = true;
    no_pick(&partial, &earned, None);
    let mut off_grid = clear.clone();
    off_grid.runs.per_choice = 39;
    no_pick(&off_grid, &earned, None);
    let short = Record {
        scored: 29,
        compared: 29,
        ..earned.clone()
    };
    assert!(no_pick(&clear, &short, None).contains("30"));
    let beaten = Record {
        beats_baselines: false,
        ..earned.clone()
    };
    assert!(no_pick(&clear, &beaten, None).contains("baselines"));
    let mut fragile = clear.clone();
    fragile.sensitivity.survives_weights = false;
    no_pick(&fragile, &earned, None);
    assert!(no_pick(&clear, &earned, Some("tomas: too few replies")).contains("may not be shown"));

    let held = |shown: &advisor::runs::Shown, record: &Record| {
        let v = gate::verdict(shown, record, None);
        assert!(matches!(v, Verdict::HeldBack { .. }), "{v:?}");
    };
    held(
        &clear,
        &Record {
            scored: 0,
            compared: 0,
            ..earned.clone()
        },
    );
    let mut flips = clear.clone();
    if flips.sensitivity.weakest.is_some() {
        let mut f = real
            .sensitivity
            .low
            .clone()
            .or(real.sensitivity.high.clone())
            .expect("the weakest input was played at its ends");
        f.flips = true;
        flips.sensitivity.low = Some(f);
        held(&flips, &earned);
        // #202: it names the input as the card and Compare do, never by id.
        let why = gate::verdict(&flips, &earned, None).why().to_owned();
        assert!(
            why.contains("the weakest input, Time to reply, is"),
            "{why}"
        );
    }
}

#[test]
fn a_held_back_situation_is_dropped_with_a_note_after_fourteen_days() {
    let db = fresh("dropped");
    let world = world();
    let mut ts = templates();
    ts.iter_mut()
        .find(|t| t.trigger == TRIGGER)
        .unwrap()
        .decide_within = Some(Span(20 * 86_400));
    let advisor = Advisor::new(&db, &world, ts).unwrap().with_runs(runs());
    advisor.pass(raised()).unwrap();
    advisor.simulate(raised()).unwrap();
    advisor.pass(raised()).unwrap();
    let s = the_situation(&advisor);
    assert!(
        matches!(s.verdict, Some(Verdict::HeldBack { .. })),
        "{:?}",
        s.verdict
    );

    let thirteen = advisor.pass(raised().plus(Span(13 * 86_400))).unwrap();
    assert!(thirteen.dropped.is_empty());
    let fourteen = advisor.pass(raised().plus(Span(14 * 86_400 + 1))).unwrap();
    assert_eq!(fourteen.dropped, vec![s.id.clone()]);
    let s = advisor.situation(&s.id).unwrap();
    assert_eq!(s.state, State::Dropped);
    assert!(
        s.note.as_deref().unwrap().contains("14 days"),
        "{:?}",
        s.note
    );
    assert!(s.forecasts.values().all(|f| *f == Fc::Void));
    let ended = situation_events(&db, &s.id);
    let last = ended.last().unwrap();
    assert_eq!(last.kind.as_str(), ENDED);
    assert_eq!(fields(last)["how"], "dropped");
}

#[test]
fn a_held_back_situation_is_released_when_a_scored_record_arrives_first() {
    let db = shown("released");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    assert!(matches!(s.verdict, Some(Verdict::HeldBack { .. })));

    // One forecast under the run set's own set-up, about Maya, settled and scored.
    let plan = Runner::new(&db, &world)
        .unwrap()
        .plan(s.job.as_ref().unwrap())
        .unwrap();
    let template = plan.frame.setup.template.clone();
    assert_eq!(template.as_str(), "people/replies_within-v1");
    let question =
        world.schema.questions[&template].fill(EntityId::new("maya"), later(1), Vec::new());
    let frame = kernel::engine::Frame {
        as_of: later(1),
        recorded_at: later(1),
        horizon: question.due,
        seed: 0,
        setup: plan.frame.setup.clone(),
    };
    let p = BTreeMap::from([("yes".to_owned(), 0.6), ("no".to_owned(), 0.4)]);
    let f = kernel::ledger::Forecast::new(
        question,
        frame,
        Distribution::Outcomes(p),
        Origin::Simulation,
        later(1),
    );
    kernel::api::commit(&db, &f, &*kernel::api::predicate_observers()).unwrap();
    record(&db, "ev-93", "people/replied", later(2), &["maya"], &[]);
    settle(&db, &world, later(3));

    let passed = advisor.pass(later(4)).unwrap();
    assert_eq!(passed.released, vec![s.id.clone()], "{passed:?}");
    let s = advisor.situation(&s.id).unwrap();
    assert!(
        matches!(s.verdict, Some(Verdict::NoPick { .. })),
        "{:?}",
        s.verdict
    );
    assert_eq!(s.held_since, None);
    let late = advisor.pass(raised().plus(Span(15 * 86_400))).unwrap();
    assert!(
        late.dropped.is_empty(),
        "released: never dropped as held back"
    );
}

// ---------------------------------------------------------------------------
// Build 10, Done 4: a gap between choices of a type with no settled record is labelled
// untested; a belief a passed-over choice cited is untested until something settles
// against it.

#[test]
fn a_gap_between_choices_with_no_settled_record_is_labelled_untested() {
    let db = shown("untested-gap");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let card = advisor.card(&s.id, later(1)).unwrap();
    assert!(!card.gaps.is_empty());
    for g in &card.gaps {
        assert!(g.untested, "{g:?}");
        assert!(g.why.as_deref().unwrap().contains("untested"), "{g:?}");
    }

    let real = Runner::new(&db, &world)
        .unwrap()
        .shown(s.job.as_ref().unwrap(), later(1))
        .unwrap();
    let all: BTreeSet<ChoiceTemplateId> = real.choices.iter().map(|c| c.choice.clone()).collect();
    assert!(gate::gaps(&real, &all).iter().all(|g| !g.untested));
    let one: BTreeSet<ChoiceTemplateId> = all.iter().take(1).cloned().collect();
    assert!(
        gate::gaps(&real, &one).iter().all(|g| g.untested),
        "both types need a record"
    );
}

fn belief(version: u32, evidence: &[&str], recorded_at: Time) -> Belief {
    Belief {
        id: BeliefId::new("b-tomas-delay"),
        version,
        about: EntityId::new("tomas"),
        of: "people/reply_assumed-v1:delay".into(),
        estimate: Value::Number(3.0),
        spread: None,
        confidence: 0.6,
        grounding: Grounding::Fitted,
        state: BeliefState::Active,
        evidence: evidence.iter().map(|e| EventId::new(*e)).collect(),
        valid_from: Time(0),
        valid_until: None,
        recorded_at,
        rolls_back: None,
    }
}

#[test]
fn a_belief_a_passed_over_choice_cited_is_untested_until_something_settles_against_it() {
    let db = fresh("untested-belief");
    let world = world();
    db.append(
        LogId::Beliefs,
        raised(),
        &[Row::Belief(belief(1, &["ev-03"], raised()))],
        None,
    )
    .unwrap();
    let advisor = advisor(&db, &world);
    advisor.pass(raised()).unwrap();
    let s = the_situation(&advisor);
    let cited: Vec<&str> = s
        .choices
        .iter()
        .filter(|c| !c.cites.is_empty())
        .map(|c| c.choice.as_str())
        .collect();
    assert!(
        cited.contains(&SEND_NOW) && cited.contains(&ASK_THEM),
        "{cited:?}"
    );
    assert!(choice_with(&s, Role::DoNothing).cites.is_empty());

    advisor.take(&s.id, NOTHING, later(1)).unwrap();
    let id = BeliefId::new("b-tomas-delay");
    assert_eq!(
        advisor::situations::untested_beliefs(&db, later(2)).unwrap(),
        vec![id.clone()]
    );

    // A new version with no new evidence: still untested.
    db.append(
        LogId::Beliefs,
        later(3),
        &[Row::Belief(belief(2, &[], later(3)))],
        None,
    )
    .unwrap();
    assert_eq!(
        advisor::situations::untested_beliefs(&db, later(3)).unwrap(),
        vec![id]
    );
    // One that takes a step on a record: tested.
    db.append(
        LogId::Beliefs,
        later(4),
        &[Row::Belief(belief(3, &["ev-14"], later(4)))],
        None,
    )
    .unwrap();
    assert!(
        advisor::situations::untested_beliefs(&db, later(4))
            .unwrap()
            .is_empty()
    );
}

// ---------------------------------------------------------------------------
// Build 11: a message you sent, in the thread, to its subject, before the deadline, that
// the classifier assigns to exactly one choice at 0.8 or more. Below that the app asks
// once.

#[test]
fn a_message_you_sent_assigned_to_one_choice_at_point_eight_is_the_choice_taken() {
    let db = shown("detected");
    let world = world();
    let advisor = advisor(&db, &world).with_classifier(Scripted);
    let s = the_situation(&advisor);
    // Before the situation was raised, and to someone else: neither is read.
    sent_to_tomas(
        &db,
        "m-0",
        raised().plus(Span(-HOUR.0)),
        &format!("{SEND_NOW} 0.95"),
    );
    record(
        &db,
        "m-maya",
        scoring::observe::MESSAGE,
        later(1),
        &[],
        &[
            ("is_from_self", Value::Bool(true)),
            (
                "recipients",
                Value::Text(r#"{"to": ["maya@example.invalid"]}"#.into()),
            ),
            ("says", Value::Text(format!("{SEND_NOW} 0.95"))),
        ],
    );
    assert!(advisor.pass(later(1)).unwrap().acted.is_empty());

    let m = sent_to_tomas(&db, "m-1", later(2), &format!("{SEND_NOW} 0.8"));
    let passed = advisor.pass(later(3)).unwrap();
    assert_eq!(passed.acted, vec![s.id.clone()]);
    let s = advisor.situation(&s.id).unwrap();
    assert_eq!(s.state, State::Acted);
    let taken = s.taken.unwrap();
    assert_eq!(taken.choice.unwrap().as_str(), SEND_NOW);
    assert_eq!(taken.by, By::Message);
    assert_eq!(taken.record, Some(m.id.clone()));
    let took = situation_events(&db, &s.id)
        .into_iter()
        .find(|e| e.kind.as_str() == TOOK)
        .unwrap();
    assert_eq!(fields(&took)["source"], BY_MESSAGE);
    assert_eq!(fields(&took)["message"], "m-1");
    assert_eq!(took.at, m.at);
}

#[test]
fn below_point_eight_the_app_asks_once() {
    let db = shown("ask-once");
    let world = world();
    let advisor = advisor(&db, &world).with_classifier(Scripted);
    let s = the_situation(&advisor);

    sent_to_tomas(&db, "m-1", later(1), &format!("{SEND_NOW} 0.79"));
    let first = advisor.pass(later(2)).unwrap();
    assert_eq!(first.asked, vec![s.id.clone()]);
    assert!(first.acted.is_empty());
    let after = advisor.situation(&s.id).unwrap();
    assert_eq!(after.asked, Some(EventId::new("m-1")));
    assert_eq!(after.state, State::Shown);
    assert_eq!(
        advisor.card(&s.id, later(2)).unwrap().ask_which,
        Some(EventId::new("m-1"))
    );

    // Two choices at 0.8: no one label; the app does not ask again.
    sent_to_tomas(&db, "m-2", later(3), "unreadable");
    let second = advisor.pass(later(4)).unwrap();
    assert!(second.asked.is_empty(), "asked once: {second:?}");
    assert_eq!(
        advisor.situation(&s.id).unwrap().asked,
        Some(EventId::new("m-1"))
    );

    // Something not listed, at 0.9: taken as "other".
    sent_to_tomas(&db, "m-3", later(5), "other 0.9");
    advisor.pass(later(6)).unwrap();
    let s = advisor.situation(&s.id).unwrap();
    assert_eq!(s.state, State::Acted);
    assert_eq!(s.taken.unwrap().choice, None);
    assert!(
        s.forecasts.values().all(|f| *f == Fc::Void),
        "{:?}",
        s.forecasts
    );
}

// ---------------------------------------------------------------------------
// Build 12: at the deadline "do nothing" is the choice taken, and the other choices'
// forecasts go void.

#[test]
fn at_the_deadline_do_nothing_is_taken_and_the_other_forecasts_go_void() {
    let db = shown("deadline");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    assert!(
        advisor.review(s.deadline).unwrap().expired.is_empty(),
        "not before it"
    );

    let passed = advisor.review(s.deadline.plus(Span(1))).unwrap();
    assert_eq!(passed.expired, vec![s.id.clone()]);
    let s = advisor.situation(&s.id).unwrap();
    assert_eq!(s.state, State::Expired);
    let taken = s.taken.clone().unwrap();
    assert_eq!(taken.choice.unwrap().as_str(), NOTHING);
    assert_eq!(taken.by, By::Deadline);
    for (choice, fc) in &s.forecasts {
        let want = if choice == NOTHING {
            Fc::Committed
        } else {
            Fc::Void
        };
        assert_eq!(*fc, want, "{choice}");
    }
    assert!(!s.committed.is_empty(), "{:?}", s.note);
    let ledger = ledger(&db);
    for id in &s.committed {
        let f = ledger.forecasts().iter().find(|f| f.id == *id).unwrap();
        assert_eq!(f.question.template.as_str(), "people/replies_within-v1");
        assert_eq!(f.question.subject, tomas());
    }
    let ended = situation_events(&db, &s.id);
    let last = ended.last().unwrap();
    assert_eq!(last.kind.as_str(), ENDED);
    assert_eq!(fields(last)["how"], "date_passed");
    assert_eq!(fields(last)["source"], APP_READING);
    let d = advisor.decisions().unwrap();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].choice.as_deref(), Some(NOTHING));
    assert_eq!(d[0].by, "deadline");

    let refused = advisor.take(&s.id, SEND_NOW, s.deadline.plus(Span(2)));
    assert!(matches!(refused, Err(Error::Refused(_))), "{refused:?}");
}

// ---------------------------------------------------------------------------
// Build 13, Done 5: `take` commits the choice's forecasts and writes the decision
// record; takes are observed events from "you, in the app".

#[test]
fn taking_a_choice_commits_its_forecasts_and_writes_the_decision_record() {
    let db = shown("take");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let unknown = advisor.take(&s.id, "people/team_propose", later(1));
    assert!(matches!(unknown, Err(Error::Invalid(_))), "{unknown:?}");

    let taken = advisor.take(&s.id, ASK_THEM, later(1)).unwrap();
    assert_eq!(taken.state, State::Acted);
    let took: Vec<_> = situation_events(&db, &s.id)
        .into_iter()
        .filter(|e| e.kind.as_str() == TOOK)
        .collect();
    assert_eq!(took.len(), 1);
    assert_eq!(fields(&took[0])["source"], APP_SOURCE);
    assert_eq!(fields(&took[0])["choice"], ASK_THEM);
    assert_eq!(took[0].at, later(1));

    for (choice, fc) in &taken.forecasts {
        let want = if choice == ASK_THEM {
            Fc::Committed
        } else {
            Fc::Void
        };
        assert_eq!(*fc, want, "{choice}");
    }
    assert!(!taken.committed.is_empty(), "{:?}", taken.note);
    let ledger = ledger(&db);
    for id in &taken.committed {
        let f = ledger.forecasts().iter().find(|f| f.id == *id).unwrap();
        assert_eq!(f.origin, Origin::Simulation);
        assert_eq!(f.question.stimulus, Some(took[0].id.clone()));
        assert_eq!(f.question.opened, later(1));
        assert!(f.frame.as_of <= f.question.opened);
        let Distribution::Outcomes(p) = &f.distribution else {
            panic!("named outcomes")
        };
        assert!((p.values().sum::<f64>() - 1.0).abs() < 1e-9);
    }

    let d = advisor.decisions().unwrap();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].situation, s.id);
    assert_eq!(d[0].choice.as_deref(), Some(ASK_THEM));
    assert_eq!(d[0].by, "you");
    assert_eq!(d[0].record.as_deref(), Some(took[0].id.as_str()));
    assert_eq!(d[0].forecasts, taken.committed);
    assert_eq!(d[0].at, later(1));
    assert_eq!(d[0].shown["verdict"]["shown"], "held_back");
    assert!(d[0].shown["choices"].as_array().unwrap().len() >= 2);

    let again = advisor.take(&s.id, SEND_NOW, later(2));
    assert!(matches!(again, Err(Error::Refused(_))), "{again:?}");
    let other = advisor.take(&s.id, OTHER, later(2));
    assert!(matches!(other, Err(Error::Refused(_))), "{other:?}");
}

// ---------------------------------------------------------------------------
// Build 14, Done 5: `dismiss` closes a situation without a choice and counts in its
// trigger's state; dismissals are observed events from "you, in the app".

#[test]
fn dismissing_is_stored_from_you_and_counts_in_the_trigger_and_you_may_still_act() {
    let db = shown("dismiss");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);

    let dismissed = advisor.dismiss(&s.id, later(1)).unwrap();
    assert_eq!(dismissed.state, State::Dismissed);
    assert!(dismissed.taken.is_none());
    let events = situation_events(&db, &s.id);
    let ended = events.iter().find(|e| e.kind.as_str() == ENDED).unwrap();
    assert_eq!(fields(ended)["how"], "dismissed");
    assert_eq!(fields(ended)["source"], APP_SOURCE);

    let state = advisor
        .triggers(later(1))
        .unwrap()
        .into_iter()
        .find(|t| t.trigger == TRIGGER)
        .unwrap();
    assert_eq!((state.dismissed, state.of), (1, 1));
    assert_eq!(state.mode, Mode::Active);

    let twice = advisor.dismiss(&s.id, later(2));
    assert!(matches!(twice, Err(Error::Refused(_))), "{twice:?}");
    let acted = advisor.take(&s.id, SEND_NOW, later(3)).unwrap();
    assert_eq!(
        acted.state,
        State::Acted,
        "you may act anyway until the deadline"
    );
}

#[test]
fn a_trigger_is_never_deleted_and_switching_it_on_is_stored_from_you() {
    let db = shown("kept");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    advisor.dismiss(&s.id, later(1)).unwrap();
    // The pack no longer declares it: it is kept, with its record.
    let without = Advisor::new(&db, &world, Vec::new()).unwrap();
    let kept = without
        .triggers(later(2))
        .unwrap()
        .into_iter()
        .find(|t| t.trigger == TRIGGER)
        .expect("kept without its template");
    assert!(kept.no_template);
    assert_eq!(kept.dismissed, 1);
    // One that never raised a situation is kept too: the check-in trigger 4.6 runs.
    let never_fired = without
        .triggers(later(2))
        .unwrap()
        .into_iter()
        .find(|t| t.trigger == "people/no_reply-v1")
        .expect("kept though it never raised one here");
    assert!(never_fired.no_template);
    assert_eq!(never_fired.firings, 0);

    let on = advisor.switch_on(TRIGGER, later(3)).unwrap();
    assert_eq!(on.mode, Mode::Active);
    let (events, _) = triggers::observed(&db, later(3)).unwrap();
    let switched = events
        .iter()
        .find(|e| e.kind.as_str() == advisor::situations::SWITCHED_ON)
        .unwrap();
    assert_eq!(fields(switched)["source"], APP_SOURCE);
    assert_eq!(fields(switched)["trigger"], TRIGGER);
}

// ---------------------------------------------------------------------------
// Build 15: the plan record.

#[test]
fn a_plan_is_kept_with_a_choice_you_took() {
    let db = shown("plan");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let before = advisor.plan(
        &s.id,
        Cue::After(Span(86_400)),
        "Did Tomas reply?",
        later(96),
        later(1),
    );
    assert!(matches!(before, Err(Error::Refused(_))), "{before:?}");

    advisor.take(&s.id, SEND_NOW, later(2)).unwrap();
    let late = advisor.plan(
        &s.id,
        Cue::At(later(100)),
        "Did Tomas reply?",
        later(96),
        later(3),
    );
    assert!(
        matches!(late, Err(Error::Invalid(_))),
        "it expires before its cue: {late:?}"
    );
    let plan = advisor
        .plan(
            &s.id,
            Cue::After(Span(86_400)),
            "Did Tomas reply?",
            later(96),
            later(3),
        )
        .unwrap();
    assert_eq!(plan.choice, SEND_NOW);
    assert_eq!(plan.when, later(26));
    assert_eq!(plan.expires, later(96));
    assert_eq!(advisor.plans().unwrap(), vec![plan]);

    // "Do nothing" taken by the app at the deadline is not a choice you took.
    let db = shown("plan-expired");
    let advisor = crate::advisor(&db, &world);
    let s = the_situation(&advisor);
    advisor.review(s.deadline.plus(Span(1))).unwrap();
    let expired = advisor.plan(
        &s.id,
        Cue::After(Span(86_400)),
        "Did Tomas reply?",
        s.deadline.plus(Span(5 * 86_400)),
        s.deadline.plus(Span(2)),
    );
    assert!(matches!(expired, Err(Error::Refused(_))), "{expired:?}");
}

// ---------------------------------------------------------------------------
// Build 16, Done 1: the nudge forecast, at the trigger's past act rate, scored once by
// the first of: you acted, you dismissed, it closed, the date passed.

fn nudge_value(db: &store::Db, s: &advisor::situations::Situation) -> Option<String> {
    let l = ledger(db);
    let current = l.current(s.nudge.as_ref().unwrap())?;
    match &current.found {
        Resolved::Value(v) => v.as_text().map(str::to_owned),
        Resolved::Void(_) => Some("void".into()),
    }
}

#[test]
fn the_nudge_is_committed_when_raised_and_scored_once_by_the_first_close() {
    let db = shown("nudge-dismissed");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let l = ledger(&db);
    let nudge = l
        .forecasts()
        .iter()
        .find(|f| Some(&f.id) == s.nudge.as_ref())
        .expect("committed when raised");
    assert_eq!(nudge.origin, Origin::Nudge);
    assert_eq!(nudge.committed_at, raised());
    assert_eq!(
        nudge.distribution,
        Distribution::Outcomes(BTreeMap::from([("yes".into(), 0.5), ("no".into(), 0.5)])),
        "no past record: even odds"
    );

    advisor.dismiss(&s.id, later(1)).unwrap();
    settle(&db, &world, later(2));
    assert_eq!(nudge_value(&db, &s).as_deref(), Some("no"));
    advisor.take(&s.id, SEND_NOW, later(3)).unwrap();
    settle(&db, &world, later(4));
    advisor.review(s.deadline.plus(Span(1))).unwrap();
    settle(&db, &world, s.deadline.plus(Span(2)));
    assert_eq!(nudge_value(&db, &s).as_deref(), Some("no"));
    assert_eq!(
        settlement_rows(&db, s.nudge.as_ref().unwrap()),
        1,
        "scored once"
    );
    assert!(
        ledger(&db)
            .score_of(&ledger(&db).current(s.nudge.as_ref().unwrap()).unwrap().id)
            .is_some()
    );
}

#[test]
fn acting_first_scores_the_nudge_yes_and_raises_the_next_act_rate() {
    let db = shown("nudge-acted");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    advisor.take(&s.id, ASK_THEM, later(1)).unwrap();
    settle(&db, &world, later(2));
    assert_eq!(nudge_value(&db, &s).as_deref(), Some("yes"));
    advisor.review(s.deadline.plus(Span(1))).unwrap();
    settle(&db, &world, s.deadline.plus(Span(2)));
    assert_eq!(settlement_rows(&db, s.nudge.as_ref().unwrap()), 1);

    // The trigger's next situation: one acted of one ended.
    record(&db, "ev-91", "people/asked_you", later(60), &["tomas"], &[]);
    read_to(&db, later(120), later(120));
    let passed = advisor.pass(later(120)).unwrap();
    assert_eq!(passed.raised.len(), 1, "{passed:?}");
    let next = advisor.situation(&passed.raised[0]).unwrap();
    let l = ledger(&db);
    let f = l
        .forecasts()
        .iter()
        .find(|f| Some(&f.id) == next.nudge.as_ref())
        .unwrap();
    let Distribution::Outcomes(p) = &f.distribution else {
        panic!()
    };
    assert!((p["yes"] - 2.0 / 3.0).abs() < 1e-12, "{p:?}");
}

#[test]
fn a_situation_closes_by_itself_when_its_loop_closes_without_you() {
    let db = shown("self-close");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    answered(&db, "ev-92", later(1));
    let passed = advisor.pass(later(2)).unwrap();
    assert_eq!(passed.closed, vec![s.id.clone()]);
    let s = advisor.situation(&s.id).unwrap();
    assert_eq!(s.state, State::ClosedByItself);
    assert!(s.forecasts.values().all(|f| *f == Fc::Void));
    let last = situation_events(&db, &s.id).pop().unwrap();
    assert_eq!(fields(&last)["how"], "closed_by_itself");
    settle(&db, &world, later(3));
    assert_eq!(nudge_value(&db, &s).as_deref(), Some("no"));
    assert!(
        advisor.pass(later(4)).unwrap().raised.is_empty(),
        "not raised again"
    );
}

#[test]
fn an_ask_answered_before_the_app_read_it_raises_nothing() {
    let db = fresh("answered-before-read");
    let world = world();
    let advisor = advisor(&db, &world);
    // Tomas asked on 3 March and was answered on the 12th, days after the window closed.
    // The first pass, on the 13th, reads both at once.
    answered(&db, "ev-93", raised().plus(Span(-86_400)));
    let passed = advisor.pass(raised()).unwrap();
    assert!(passed.raised.is_empty(), "nothing to decide: {passed:?}");
    assert!(advisor.situations().unwrap().is_empty());
    assert!(
        ledger(&db).forecasts().is_empty(),
        "no forecast that you will act on what you never saw"
    );
}

// Issue #272, sentence 4: the forecast that you will act closes when you take or dismiss
// the decision, not at the next scheduled settle up to 30 minutes later.

#[test]
fn taking_a_choice_closes_the_nudge_at_once_scored_as_the_settle_scores_it() {
    let db = shown("nudge-at-once-take");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let nudge = s.nudge.as_ref().unwrap();
    advisor.take(&s.id, ASK_THEM, later(1)).unwrap();
    // No settle has run.
    assert_eq!(nudge_value(&db, &s).as_deref(), Some("yes"));
    let l = ledger(&db);
    let row = l.current(nudge).unwrap();
    let took = situation_events(&db, &s.id).pop().unwrap();
    assert_eq!(took.kind.as_str(), TOOK);
    assert_eq!(row.cites, vec![took.id], "settled on its predicate");
    let score = l.score_of(&row.id).expect("scored");
    assert_eq!(score.baselines.len(), 3, "against the three baselines");
    settle(&db, &world, later(2));
    assert_eq!(settlement_rows(&db, nudge), 1, "the settle finds it done");
}

#[test]
fn dismissing_closes_the_nudge_at_once_and_a_later_choice_leaves_it() {
    let db = shown("nudge-at-once-dismiss");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    advisor.dismiss(&s.id, later(1)).unwrap();
    assert_eq!(nudge_value(&db, &s).as_deref(), Some("no"));
    advisor.take(&s.id, SEND_NOW, later(2)).unwrap();
    assert_eq!(
        nudge_value(&db, &s).as_deref(),
        Some("no"),
        "the first close"
    );
    assert_eq!(settlement_rows(&db, s.nudge.as_ref().unwrap()), 1);
}

// ---------------------------------------------------------------------------
// Build 3: a situation from your own words, through the same templates.

#[test]
fn describing_a_situation_opens_it_through_the_same_templates() {
    let db = fresh("describe");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = advisor
        .describe("Tomas wants me to cover his on-call week", None, raised())
        .unwrap();
    assert_eq!(s.subject, tomas());
    assert_eq!(s.trigger, DESCRIBED);
    let ids: Vec<&str> = s.choices.iter().map(|c| c.choice.as_str()).collect();
    assert_eq!(
        ids,
        vec![SEND_NOW, ASK_THEM, NOTHING],
        "the unanswered ask's choices"
    );
    assert!(s.nudge.is_some());
    let (events, _) = triggers::observed(&db, raised()).unwrap();
    let described = events
        .iter()
        .find(|e| e.kind.as_str() == DESCRIBED_EVENT)
        .unwrap();
    assert_eq!(fields(described)["source"], APP_SOURCE);
    assert_eq!(s.raised_by, Some(described.id.clone()));

    let about = advisor
        .describe(
            "the budget review slipped",
            Some(&EntityId::new("maya")),
            later(1),
        )
        .unwrap();
    assert_eq!(about.subject, EntityId::new("maya"));
    for words in [
        "someone asked me something",
        "Tomas and Maya disagree",
        "  ",
    ] {
        let refused = advisor.describe(words, None, later(2));
        assert!(
            matches!(refused, Err(Error::Invalid(_))),
            "{words}: {refused:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Issue #200: a title states no age, and starts with a capital letter.

#[test]
fn no_shipped_trigger_title_states_an_age_and_each_starts_with_a_capital() {
    let packs = pack_dir().join("..");
    let load = |name: &str, uses: &[&Pack]| load_pack(&packs.join(name), uses).unwrap();
    let people = load("people", &[]);
    let work = load("work", &[&people]);
    let (found, problems) =
        triggers::load(&[load("delivery", &[]), load("money", &[]), people, work]);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(found.len(), 7, "{found:?}");
    for t in found {
        let aged = t
            .text
            .split(|c: char| !c.is_alphabetic())
            .any(|w| ["ago", "hour", "hours", "day", "days", "week", "weeks"].contains(&w));
        assert!(!aged, "{}: {}", t.trigger, t.text);
        assert!(
            t.text.starts_with(char::is_uppercase),
            "{}: {}",
            t.trigger,
            t.text
        );
    }
}

#[test]
fn your_own_words_are_titled_with_a_capital_and_stored_as_you_wrote_them() {
    let db = fresh("describe-capital");
    let world = world();
    let words = "élan is low: should I ask Tomas to swap weeks?";
    let s = advisor(&db, &world)
        .describe(words, None, raised())
        .unwrap();
    assert_eq!(s.text, "Élan is low: should I ask Tomas to swap weeks?");
    let (events, _) = triggers::observed(&db, raised()).unwrap();
    let described = events
        .iter()
        .find(|e| e.kind.as_str() == DESCRIBED_EVENT)
        .unwrap();
    assert_eq!(fields(described)["words"], words);
}

#[test]
fn an_open_situation_raised_under_an_older_title_takes_the_current_one() {
    let db = fresh("older-title");
    let world = world();
    let mut older = templates();
    for t in &mut older {
        t.text = "they asked you for something two days ago".into();
    }
    Advisor::new(&db, &world, older)
        .unwrap()
        .with_runs(runs())
        .pass(raised())
        .unwrap();
    let advisor = advisor(&db, &world);
    assert!(the_situation(&advisor).text.contains("two days ago"));

    advisor.pass(later(1)).unwrap();
    let current = templates().into_iter().find(|t| t.trigger == TRIGGER);
    assert_eq!(the_situation(&advisor).text, current.unwrap().text);
}

// ---------------------------------------------------------------------------
// Issue #268, sentences 2 to 4: for ten minutes a choice you took can be undone, as if
// it had not been taken. After that it stands.

#[test]
fn a_choice_undone_inside_ten_minutes_is_as_if_it_had_not_been_taken() {
    let db = shown("undo");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    let took = later(1);
    let taken = advisor.take(&s.id, ASK_THEM, took).unwrap();
    assert!(!taken.committed.is_empty(), "{:?}", taken.note);
    advisor
        .plan(
            &s.id,
            Cue::After(Span(86_400)),
            "Did Tomas reply?",
            later(96),
            took.plus(Span(60)),
        )
        .unwrap();

    let undone = advisor.undo(&s.id, took.plus(Span(9 * 60))).unwrap();
    assert_eq!(undone.state, State::Shown, "open again, as it stood");
    assert_eq!(undone.taken, None);
    assert!(undone.committed.is_empty() && undone.closed_at.is_none());
    assert!(
        undone.forecasts.values().all(|fc| *fc == Fc::Open),
        "{:?}",
        undone.forecasts
    );
    assert_eq!(advisor.situation(&s.id).unwrap(), undone, "saved");
    assert!(
        advisor.decisions().unwrap().is_empty(),
        "no decision record"
    );
    assert!(advisor.plans().unwrap().is_empty(), "no plan kept with it");

    // The record of taking it stays, with a tombstone after it from you: every reader of
    // the log leaves both out.
    let events = situation_events(&db, &s.id);
    let took_events: Vec<_> = events.iter().filter(|e| e.kind.as_str() == TOOK).collect();
    let [record, tombstone] = took_events[..] else {
        panic!("{took_events:?}")
    };
    assert!(tombstone.deleted);
    assert_eq!(tombstone.supersedes.as_ref(), Some(&record.id));
    assert_eq!(fields(tombstone)["source"], APP_SOURCE);
    let standing = kernel::engine::history(&events, Time::LATEST, Time::LATEST);
    assert!(standing.iter().all(|e| e.kind.as_str() != TOOK));
    // So the nudge stands open, as before it was taken. Taking closed it at once (#272):
    // that row is taken back, and the same chance is open again from now.
    settle(&db, &world, later(2));
    let (was, open) = (s.nudge.as_ref().unwrap(), undone.nudge.as_ref().unwrap());
    let l = ledger(&db);
    assert!(l.taken_back(was), "{:?}", l.current(was));
    assert_ne!(open, was);
    assert_eq!(l.current(open), None, "open");
    let forecast =
        |id: &kernel::nouns::ForecastId| l.forecasts().iter().find(|f| f.id == *id).unwrap();
    assert_eq!(forecast(open).question, forecast(was).question);
    assert_eq!(forecast(open).distribution, forecast(was).distribution);
    assert_eq!(forecast(open).origin, Origin::Nudge);

    // You may take a choice again.
    let again = advisor.take(&s.id, SEND_NOW, later(2)).unwrap();
    assert_eq!(again.state, State::Acted);
    assert_eq!(advisor.decisions().unwrap().len(), 1);
    assert_eq!(nudge_value(&db, &again).as_deref(), Some("yes"));

    // The undone forecasts are void as not taken, and stay so once their questions
    // could settle.
    read_to(&db, later(24 * 7), later(24 * 7));
    settle(&db, &world, later(24 * 7));
    let l = ledger(&db);
    for id in &taken.committed {
        let current = l.current(id).map(|r| &r.found);
        assert_eq!(current, Some(&Resolved::Void(VoidReason::NotTaken)), "{id}");
    }
    assert!(
        again.committed.iter().all(|id| l.current(id).is_some()),
        "the choice taken again settles as usual"
    );
}

#[test]
fn after_ten_minutes_the_choice_stands_and_undo_is_refused_with_the_reason() {
    assert_eq!(UNDO_FOR, Span(10 * 60));
    let db = shown("undo-late");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);

    let nothing = advisor.undo(&s.id, later(1));
    assert!(matches!(nothing, Err(Error::Refused(_))), "{nothing:?}");

    let taken = advisor.take(&s.id, ASK_THEM, later(1)).unwrap();
    let late = advisor.undo(&s.id, later(1).plus(UNDO_FOR).plus(Span(1)));
    let Err(Error::Refused(why)) = late else {
        panic!("{late:?}")
    };
    assert!(why.contains("ten minutes"), "{why}");
    assert_eq!(advisor.situation(&s.id).unwrap(), taken, "it stands");
    assert_eq!(advisor.decisions().unwrap().len(), 1);
    let l = ledger(&db);
    assert!(taken.committed.iter().all(|id| l.current(id).is_none()));
}

// ---------------------------------------------------------------------------
// Issue #255: a choice may say how hard it is to undo, and one optional stop line is
// kept with the choice you take.

/// Sentence 3: a choice is drafted with the undo cost its pack declares. One whose pack
/// says nothing has none.
#[test]
fn a_choice_is_drafted_with_the_undo_cost_its_pack_declares() {
    let db = fresh("undo-cost");
    let mut world = world();
    world
        .schema
        .choices
        .get_mut(&ChoiceTemplateId::from(SEND_NOW))
        .unwrap()
        .undo = Some(Undo::Hard);
    let advisor = advisor(&db, &world);
    let s = advisor
        .describe("Tomas wants me to cover his on-call week", None, raised())
        .unwrap();
    let undo: Vec<_> = s
        .choices
        .iter()
        .map(|c| (c.choice.as_str(), c.undo))
        .collect();
    assert_eq!(
        undo,
        vec![
            (SEND_NOW, Some(Undo::Hard)),
            (ASK_THEM, None),
            (NOTHING, None)
        ]
    );
}

/// Sentence 1: a stop line says something, on one line, and its day has not passed. A
/// stop line refused leaves the choice untaken.
#[test]
fn a_stop_line_needs_words_on_one_line_and_a_day_not_yet_past() {
    let db = shown("stop-refused");
    let world = world();
    let advisor = advisor(&db, &world);
    let s = the_situation(&advisor);
    for (line, on, about) in [
        ("  ", later(48), "no words"),
        ("Tomas has not replied\nby Friday", later(48), "two lines"),
        (
            "Tomas has not replied",
            later(1 - 4 * 24),
            "a day long past",
        ),
    ] {
        let stop = Stop {
            line: line.into(),
            on,
        };
        let refused = advisor.take_with(&s.id, ASK_THEM, Some(&stop), later(1));
        assert!(
            matches!(refused, Err(Error::Invalid(_))),
            "{about}: {refused:?}"
        );
        assert_eq!(advisor.situation(&s.id).unwrap(), s, "{about}: not taken");
    }
    assert!(advisor.decisions().unwrap().is_empty());

    let stop = Stop {
        line: "  Tomas has not replied by Friday ".into(),
        on: later(48),
    };
    advisor
        .take_with(&s.id, ASK_THEM, Some(&stop), later(1))
        .unwrap();
    let [d] = advisor.decisions().unwrap().try_into().unwrap();
    assert_eq!(
        d.stop,
        Some(Stop {
            line: "Tomas has not replied by Friday".into(),
            on: later(48),
        }),
        "kept with the decision record, in your words"
    );
    // Skipped, there is none.
    let db = shown("stop-skipped");
    let advisor = crate::advisor(&db, &world);
    let s = the_situation(&advisor);
    advisor.take(&s.id, ASK_THEM, later(1)).unwrap();
    assert_eq!(advisor.decisions().unwrap()[0].stop, None);
    assert!(advisor.plans().unwrap().is_empty());
}
