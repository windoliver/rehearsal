//! The playbook (Builds 6, 13; done when 5): lessons with helped and harmed counts, edited
//! by small deltas, never rewritten; a lesson whose last ten scored uses harmed more than
//! they helped is retired, keeps its counts, and is no longer offered.

mod support;

use kernel::ledger::Forecast;
use kernel::nouns::{Span, Time};
use learn::playbook::Origin;
use learn::{Learn, LearnError};
use scoring::ledger::PAST_FREQUENCY;
use store::Db;
use support::*;

const T0: &str = "2026-11-02T09:00:00Z";

/// A forecast about Maya that scored `value` against her own past frequency of `past`,
/// settled at `at`.
fn scored_forecast(db: &Db, at: Time, n: i64, value: f64, past: f64) -> Forecast {
    let f = forecast(REPLY, MAYA, at.plus(Span(-n - 1)), at, yes_no(0.5), vec![]);
    append(
        db,
        at,
        scored(&f, yes(), at, value, &[(PAST_FREQUENCY, past)]),
    );
    f
}

#[test]
fn a_lesson_counts_the_forecasts_it_helped_and_harmed_once_each() {
    let db = folder("playbook-counts");
    let learn = Learn::open(&db).unwrap();
    let lesson = learn
        .add_lesson(
            "When a date slips, tell Maya the same day.",
            Origin::Ledger,
            t(T0),
        )
        .unwrap();
    let at = t(T0).plus(days(1));
    let better = scored_forecast(&db, at, 0, 0.1, 0.4);
    let worse = scored_forecast(&db, at.plus(Span(1)), 1, 0.6, 0.4);
    let even = scored_forecast(&db, at.plus(Span(2)), 2, 0.4, 0.4);
    let open = forecast(REPLY, MAYA, at, at.plus(Span(3)), yes_no(0.5), vec![]);
    append(
        &db,
        at.plus(Span(3)),
        vec![kernel::api::Row::Forecast(open.clone())],
    );
    for f in [&better, &worse, &even, &open] {
        learn.used(&lesson, &f.id, at.plus(Span(4))).unwrap();
    }
    let now = at.plus(days(1));
    let credited = learn.credit(&ledger(&db, now), now).unwrap();
    assert_eq!((credited.helped, credited.harmed, credited.even), (1, 1, 1));
    // Counted once: crediting again adds nothing, and the open forecast waits.
    let again = learn.credit(&ledger(&db, now), now).unwrap();
    assert_eq!((again.helped, again.harmed, again.even), (0, 0, 0));
    let l = learn.lesson(&lesson).unwrap().unwrap();
    assert_eq!((l.helped, l.harmed, l.retired), (1, 1, false));
    assert_eq!(l.scored, 3, "an even use is scored too");
    assert_eq!(l.origin, Origin::Ledger);
}

#[test]
fn an_edit_to_a_lesson_is_a_small_delta_never_a_rewrite() {
    let db = folder("playbook-delta");
    let learn = Learn::open(&db).unwrap();
    let first = "When you give Maya a date, give her a range of two days.";
    let lesson = learn.add_lesson(first, Origin::Text, t(T0)).unwrap();
    // Two of fourteen words change: a delta.
    let second = "When you give Maya a date, give her a range of three working days.";
    assert_eq!(
        learn
            .edit_lesson(&lesson, second, t(T0).plus(days(1)))
            .unwrap(),
        2
    );
    // A new lesson in place of the old one is refused, and nothing changes.
    let rewrite = "Always ask Odile before you commit the team to anything at all.";
    assert!(matches!(
        learn.edit_lesson(&lesson, rewrite, t(T0).plus(days(2))),
        Err(LearnError::Refused(why)) if why.contains("small delta")
    ));
    assert_eq!(learn.lesson(&lesson).unwrap().unwrap().text, second);
    assert_eq!(
        learn.lesson_versions(&lesson).unwrap(),
        vec![(1, first.to_owned()), (2, second.to_owned())]
    );
}

// #259. One forecast that scores worse than Maya's past frequency says almost nothing.
#[test]
fn one_harmed_use_does_not_retire_a_lesson() {
    let db = folder("playbook-one-use");
    let learn = Learn::open(&db).unwrap();
    let lesson = learn
        .add_lesson(
            "When Maya is asked on a Friday, expect the reply on Monday.",
            Origin::Ledger,
            t(T0),
        )
        .unwrap();
    let at = t(T0).plus(days(1));
    let slightly_worse = scored_forecast(&db, at, 0, 0.45, 0.4);
    learn.used(&lesson, &slightly_worse.id, at).unwrap();
    let now = at.plus(days(1));
    let credited = learn.credit(&ledger(&db, now), now).unwrap();
    assert_eq!(credited.harmed, 1);
    assert!(credited.retired.is_empty(), "{credited:?}");
    let l = learn.lesson(&lesson).unwrap().unwrap();
    assert_eq!((l.helped, l.harmed, l.retired), (0, 1, false));
    assert_eq!(learn.offered().unwrap().len(), 1);
}

// #259. A lesson is judged as a guide point is: on ten scored uses, retired when harmed
// outnumber helped among them.
#[test]
fn a_lesson_with_ten_scored_uses_six_harmed_is_retired_keeps_its_counts_and_is_not_offered() {
    let db = folder("playbook-retire");
    let learn = Learn::open(&db).unwrap();
    let harmful = learn
        .add_lesson(
            "When Maya is quiet, wait a week before asking.",
            Origin::Model,
            t(T0),
        )
        .unwrap();
    let kept = learn
        .add_lesson(
            "When a date slips, tell Maya the same day.",
            Origin::Ledger,
            t(T0),
        )
        .unwrap();
    let at = t(T0).plus(days(1));
    // Six harmed, then four helped, each settled a second after the last.
    let fs = (0..10)
        .map(|i| scored_forecast(&db, at.plus(Span(i)), i, if i < 6 { 0.7 } else { 0.1 }, 0.4))
        .collect::<Vec<_>>();
    for f in &fs {
        learn.used(&harmful, &f.id, at).unwrap();
    }
    learn.used(&kept, &fs[6].id, at).unwrap();
    let offered =
        |l: &Learn| -> Vec<String> { l.offered().unwrap().into_iter().map(|l| l.id).collect() };
    assert_eq!(offered(&learn).len(), 2);

    // Nine settled: six harmed and three helped are too few to judge.
    let nine = at.plus(Span(8));
    let credited = learn.credit(&ledger(&db, nine), nine).unwrap();
    assert!(credited.retired.is_empty(), "{credited:?}");
    let l = learn.lesson(&harmful).unwrap().unwrap();
    assert_eq!((l.helped, l.harmed, l.retired), (3, 6, false));
    assert_eq!(offered(&learn).len(), 2);

    let now = at.plus(days(1));
    let credited = learn.credit(&ledger(&db, now), now).unwrap();
    assert_eq!(credited.retired, vec![harmful.clone()]);
    assert_eq!(
        offered(&learn),
        vec![kept.clone()],
        "a retired lesson is not offered"
    );
    let l = learn.lesson(&harmful).unwrap().unwrap();
    assert!(l.retired);
    assert_eq!((l.helped, l.harmed), (4, 6), "it keeps its counts");
    // It is not used or edited again.
    let later = scored_forecast(&db, now.plus(Span(1)), 10, 0.1, 0.4);
    assert!(matches!(
        learn.used(&harmful, &later.id, now.plus(Span(2))),
        Err(LearnError::Refused(_))
    ));
    assert!(matches!(
        learn.edit_lesson(
            &harmful,
            "When Maya is quiet, wait two days before asking.",
            now
        ),
        Err(LearnError::Refused(_))
    ));
}

#[test]
fn a_decimal_lesson_gets_credit_for_an_exact_improvement() {
    use kernel::api::Row;
    use kernel::ledger::{Score, digest, score};
    use kernel::questions::Distribution;

    let db = folder("exact-credit");
    let learn = Learn::open(&db).unwrap();
    let start = t(T0);
    let at = start.plus(days(1));
    let lesson = learn
        .add_lesson("Check the statement.", Origin::Ledger, start)
        .unwrap();
    let predict = |amount: &str| Distribution::Decimal {
        unit: "USD".into(),
        points: Box::new(std::array::from_fn(|_| amount.parse().unwrap())),
    };
    let f = forecast("fx/amount-v1", "pond", start, start, predict("1"), vec![]);
    let actual = serde_json::from_str(r#"{"amount":"1.00","unit":"USD"}"#).unwrap();
    let (rule, value) = score(&f.distribution, &actual).unwrap();
    let (_, past) = score(&predict("1.00000000000000000001"), &actual).unwrap();
    let r = resolution(&f, actual, at);
    let mut s = Score {
        id: String::new(),
        forecast: f.id.clone(),
        of: r.id.clone(),
        rule,
        value,
        baselines: [(PAST_FREQUENCY.into(), past)].into(),
        setup: f.frame.setup.digest(),
        recorded_at: at,
    };
    s.id = digest(&s);
    learn.used(&lesson, &f.id, start).unwrap();
    append(&db, start, vec![Row::Forecast(f)]);
    append(&db, at, vec![Row::Resolution(r), Row::Score(s)]);
    let credited = learn.credit(&ledger(&db, at), at).unwrap();
    assert_eq!((credited.helped, credited.harmed, credited.even), (1, 0, 0));
}
