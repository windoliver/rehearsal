//! Issue #257, sentences 4 and 5: when the question settles, your guess is scored by the
//! same rule as the simulation's forecast for it, and from ten scored guesses on the
//! Ledger shows you, the simulation and your past frequency side by side, over the same
//! questions.

mod support;

use std::collections::BTreeMap;

use kernel::api::Row;
use kernel::engine::Frame;
use kernel::ledger::{
    BehaviourKey, Forecast, Loss, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey,
    brier,
};
use kernel::nouns::{BehaviourId, EntityId, QuestionTemplateId, Value};
use kernel::questions::VoidReason;
use kernel::schema::Grounding;
use scoring::guesses::{ENOUGH, Guess, tally};
use scoring::ledger::{GLOBAL_BASE_RATE, LAST_OUTCOME, Ledger, PAST_FREQUENCY};
use support::*;

const FILLED_BY: &str = "_toy/filled_by-v1";

fn setup() -> SetupKey {
    SetupKey {
        template: QuestionTemplateId::new(FILLED_BY),
        observer: None,
        behaviours: vec![BehaviourKey {
            behaviour: BehaviourId::new("_toy/pump_fill-v1"),
            class: Grounding::Assumed,
            form: "toy_fill".into(),
            form_version: "1".into(),
        }],
        model: None,
        prompts: None,
    }
}

/// The simulation's forecast of the question opened at `hour`: `p` on "yes", and what
/// was found, scored with the baselines, when `found` is given.
fn forecast(rows: &mut Vec<Row>, hour: i64, p: f64, found: Option<Resolved>) -> Forecast {
    let (_, world) = toy();
    let opened = mon("00:00").plus(hours(hour));
    let template = &world.schema.questions[&QuestionTemplateId::new(FILLED_BY)];
    let question = template.fill(EntityId::new("pump-1"), opened, Vec::new());
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: question.due,
        seed: 1,
        setup: setup(),
    };
    let f = Forecast::new(question, frame, yes_no(p), Origin::Simulation, opened);
    rows.push(Row::Forecast(f.clone()));
    let Some(found) = found else {
        return f;
    };
    let at = opened.plus(hours(7));
    let r = Resolution {
        id: format!("res-{}", f.id),
        forecast: f.id.clone(),
        found: found.clone(),
        by: SettledBy::Rule,
        cites: Vec::new(),
        as_of: at,
        recorded_at: at,
    };
    rows.push(Row::Resolution(r.clone()));
    if let Resolved::Value(Value::Text(outcome)) = &found {
        let p_map = BTreeMap::from([("yes".to_owned(), p), ("no".to_owned(), 1.0 - p)]);
        rows.push(Row::Score(Score {
            id: format!("score-{}", f.id),
            forecast: f.id.clone(),
            of: r.id,
            rule: Rule::Brier,
            value: Loss::Number(brier(&p_map, outcome)),
            baselines: BTreeMap::from([
                (GLOBAL_BASE_RATE.to_owned(), Loss::Number(0.25)),
                (PAST_FREQUENCY.to_owned(), Loss::Number(0.16)),
                (LAST_OUTCOME.to_owned(), Loss::Number(0.0)),
            ]),
            setup: setup().digest(),
            recorded_at: at,
        }));
    }
    f
}

fn yes() -> Option<Resolved> {
    Some(Resolved::Value(Value::Text("yes".into())))
}

/// Your guess on a forecast: `p` on "yes".
fn guess(f: &Forecast, p: f64) -> Guess {
    Guess {
        forecast: f.id.clone(),
        said: yes_no(p),
    }
}

#[test]
fn ten_settled_guesses_show_you_the_simulation_and_your_past_frequency_side_by_side() {
    assert_eq!(ENOUGH, 10);
    let mut rows = Vec::new();
    // The simulation said 45% each time; you said 90%; "yes" happened every time.
    let settled: Vec<Forecast> = (0..10)
        .map(|i| forecast(&mut rows, i * 8, 0.45, yes()))
        .collect();
    // Guesses on a forecast still open and on one void are not scored.
    let open = forecast(&mut rows, 100, 0.45, None);
    let void = forecast(
        &mut rows,
        108,
        0.45,
        Some(Resolved::Void(VoidReason::NotObservable)),
    );
    let ledger = Ledger::from_rows(rows);

    let mut yours: Vec<Guess> = settled[..9].iter().map(|f| guess(f, 0.9)).collect();
    yours.push(guess(&open, 0.9));
    yours.push(guess(&void, 0.9));
    let nine = tally(&ledger, &yours);
    assert_eq!(nine.scored, 9, "{nine:?}");
    assert_eq!(nine.side_by_side, None, "nine scored guesses show no row");

    yours.push(guess(&settled[9], 0.9));
    let ten = tally(&ledger, &yours);
    assert_eq!(ten.scored, 10, "{ten:?}");
    let row = ten.side_by_side.expect("ten scored guesses show the row");
    // By the same rule: 90% on what happened is 0.01, 45% is 0.3025.
    assert!((row.you - 0.01).abs() < 1e-9, "{row:?}");
    assert!((row.simulation - 0.3025).abs() < 1e-9, "{row:?}");
    assert!((row.past_frequency - 0.16).abs() < 1e-9, "{row:?}");
}

#[test]
fn one_question_counts_once_however_often_it_is_paired() {
    let mut rows = Vec::new();
    let f = forecast(&mut rows, 0, 0.45, yes());
    let ledger = Ledger::from_rows(rows);
    let twice = tally(&ledger, &[guess(&f, 0.7), guess(&f, 0.7)]);
    assert_eq!(twice.scored, 1, "{twice:?}");
}
