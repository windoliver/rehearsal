//! Beliefs (Builds 2 to 6, 14; done when 1 and 2): two clocks and versions, when a
//! candidate becomes active, one bounded step per record, closing, expiry, a belief you
//! state, a correction row reversing its step, and the situation tested first.

mod support;

use kernel::api::Row;
use kernel::nouns::{BeliefId, BeliefState, EventId};
use kernel::schema::Grounding;
use memory::{BeliefOrigin, Citation, Memory, Step};
use store::Db;
use support::*;

const FIRST: &str = "2026-09-01T09:00:00Z";

/// Maya's record `id`, alone in episode `ep-<id>` of `thread`.
fn said(id: &str, thread: &str, at: kernel::nouns::Time, text: &str) -> memory::Episode {
    episode(
        &format!("ep-{id}"),
        thread,
        &[MAYA],
        vec![line(id, at, MAYA, text)],
        0.3,
    )
}

/// A data folder with Maya's six notes stored, in three threads: `a1`, `a2` in thread
/// `ta`, `b1`, `b2` in `tb`, `c1`, `c2` in `tc`.
fn world(name: &str) -> Db {
    let db = folder(name);
    let memory = Memory::open(&db).unwrap();
    let mut at = t(FIRST);
    for th in ["a", "b", "c"] {
        for n in 1..=2 {
            let id = format!("{th}{n}");
            memory
                .store_episode(
                    &said(
                        &id,
                        &format!("t{th}"),
                        at,
                        "Send the plan the day you know.",
                    ),
                    at,
                )
                .unwrap();
            at = at.plus(days(1));
        }
    }
    db
}

fn candidate(memory: &Memory) -> BeliefId {
    memory
        .propose(
            &claim(
                MAYA,
                "a date is at risk",
                "asks for the plan in writing the same day",
            ),
            &[r("a1")],
            t("2026-09-10T09:00:00Z"),
        )
        .unwrap()
}

fn conf(memory: &Memory, b: &BeliefId) -> f64 {
    memory.belief(b).unwrap().unwrap().belief.confidence
}

fn state(memory: &Memory, b: &BeliefId) -> BeliefState {
    memory.belief(b).unwrap().unwrap().belief.state
}

#[test]
fn a_candidate_needs_three_settled_records_from_two_threads_inside_180_days() {
    let db = world("activation");
    let memory = Memory::open(&db).unwrap();
    let b = candidate(&memory);
    let now = t("2026-09-20T09:00:00Z");
    assert_eq!(state(&memory, &b), BeliefState::Candidate);

    // Two records, from two threads: not yet.
    for (rec, th) in [("a1", "ta"), ("b1", "tb")] {
        memory
            .step(&b, &outcome(rec, th, t(FIRST), 1.0, 0.5), now)
            .unwrap();
    }
    assert_eq!(state(&memory, &b), BeliefState::Candidate, "two records");
    // The same record settling a second question is not a third record.
    let mut again = outcome("b1", "tb", t(FIRST), 1.0, 0.5);
    again.forecast = kernel::nouns::ForecastId::new("fc-b1-stance");
    again.row = "row-b1-stance".into();
    assert_eq!(memory.step(&b, &again, now).unwrap(), Step::Spent);
    assert_eq!(
        state(&memory, &b),
        BeliefState::Candidate,
        "two records, three outcomes"
    );

    // A third record: active.
    memory
        .step(&b, &outcome("a2", "ta", t(FIRST), 1.0, 0.5), now)
        .unwrap();
    let view = memory.belief(&b).unwrap().unwrap();
    assert_eq!(view.belief.state, BeliefState::Active);
    assert_eq!((view.records, view.threads), (3, 2));
}

#[test]
fn three_records_from_one_thread_or_spread_past_180_days_leave_a_candidate() {
    let db = folder("activation-window");
    let memory = Memory::open(&db).unwrap();
    let at = |d: i64| t("2026-01-05T09:00:00Z").plus(days(d));
    for (id, th, d) in [
        ("x1", "tx", 0),
        ("x2", "tx", 1),
        ("x3", "tx", 2),
        ("y1", "ty", 200),
    ] {
        memory
            .store_episode(&said(id, th, at(d), "Ping me on Fridays."), at(d))
            .unwrap();
    }
    let b = memory
        .propose(
            &claim(MAYA, "it is Friday", "replies about three times slower"),
            &[r("x1")],
            at(3),
        )
        .unwrap();
    let now = at(210);
    for (rec, th, d) in [("x1", "tx", 0), ("x2", "tx", 1), ("x3", "tx", 2)] {
        memory
            .step(&b, &outcome(rec, th, at(d), 1.0, 0.4), now)
            .unwrap();
    }
    assert_eq!(state(&memory, &b), BeliefState::Candidate, "one thread");
    // A second thread, but 198 days after the others: the three are not inside 180 days.
    memory
        .step(&b, &outcome("y1", "ty", at(200), 1.0, 0.4), now)
        .unwrap();
    assert_eq!(
        state(&memory, &b),
        BeliefState::Candidate,
        "outside 180 days"
    );
}

#[test]
fn each_record_moves_a_belief_once_by_a_tenth_of_its_error_at_most_a_tenth() {
    let db = world("steps");
    let memory = Memory::open(&db).unwrap();
    let b = candidate(&memory);
    let now = t("2026-09-20T09:00:00Z");
    let start = conf(&memory, &b);
    assert!(
        (start - 0.50).abs() < 1e-9,
        "an inferred candidate starts at 0.50"
    );

    // Hit against 0.80: +0.02.
    let s = memory
        .step(&b, &outcome("a1", "ta", t(FIRST), 1.0, 0.80), now)
        .unwrap();
    assert!(matches!(s, Step::Moved { .. }));
    assert!((conf(&memory, &b) - 0.52).abs() < 1e-9);
    // Miss against 0.70: -0.07.
    memory
        .step(&b, &outcome("b1", "tb", t(FIRST), 0.0, 0.70), now)
        .unwrap();
    assert!((conf(&memory, &b) - 0.45).abs() < 1e-9);
    // The largest error there is moves it by 0.10, never more.
    memory
        .step(&b, &outcome("c1", "tc", t(FIRST), 0.0, 1.0), now)
        .unwrap();
    assert!((conf(&memory, &b) - 0.35).abs() < 1e-9);
    // The same record again, for another question: no step.
    let mut again = outcome("c1", "tc", t(FIRST), 1.0, 0.0);
    again.row = "row-c1-stance".into();
    again.forecast = kernel::nouns::ForecastId::new("fc-c1-stance");
    assert_eq!(memory.step(&b, &again, now).unwrap(), Step::Spent);
    assert!((conf(&memory, &b) - 0.35).abs() < 1e-9);
    // Every version but the first steps on exactly one record.
    let versions = memory.versions(&b).unwrap();
    assert_eq!(versions.len(), 4);
    for v in &versions[1..] {
        assert_eq!(
            v.evidence.len(),
            1,
            "version {} steps on one record",
            v.version
        );
    }
}

#[test]
fn beliefs_keep_two_clocks_and_every_version() {
    let db = world("clocks");
    let memory = Memory::open(&db).unwrap();
    let b = candidate(&memory);
    let v1_known = t("2026-09-10T09:00:00Z");
    memory
        .step(
            &b,
            &outcome("a1", "ta", t(FIRST), 1.0, 0.5),
            t("2026-10-01T09:00:00Z"),
        )
        .unwrap();
    memory.contradict(&b, t("2026-11-01T09:00:00Z")).unwrap();

    let versions = memory.versions(&b).unwrap();
    assert_eq!(
        versions.iter().map(|v| v.version).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    // World clock: true from its first evidence; closed from when you contradicted it.
    assert_eq!(versions[0].valid_from, t(FIRST));
    assert_eq!(versions[2].valid_until, Some(t("2026-11-01T09:00:00Z")));
    // Record clock: what the app thought in October, and what it thinks now.
    let in_october = memory
        .belief_known_at(&b, t("2026-10-15T00:00:00Z"))
        .unwrap()
        .unwrap();
    assert_eq!(in_october.belief.version, 2);
    assert_eq!(in_october.belief.state, BeliefState::Candidate);
    assert_eq!(
        memory.belief(&b).unwrap().unwrap().belief.state,
        BeliefState::Closed
    );
    assert!(
        memory
            .belief_known_at(&b, v1_known.plus(hours(-1)))
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_candidate_expires_after_60_days_and_a_stated_belief_starts_active_at_0_60() {
    let db = world("expiry");
    let memory = Memory::open(&db).unwrap();
    let b = candidate(&memory); // recorded 10 Sep
    assert!(
        memory.expire(t("2026-11-08T09:00:00Z")).unwrap().is_empty(),
        "59 days"
    );
    assert_eq!(
        memory.expire(t("2026-11-09T09:00:00Z")).unwrap(),
        vec![b.clone()]
    );
    let view = memory.belief(&b).unwrap().unwrap();
    assert_eq!(view.belief.state, BeliefState::Closed);
    assert_eq!(view.closed_because.as_deref(), Some("expired"));

    let stated = memory
        .state(
            &claim(
                MAYA,
                "Q4 dates come up",
                "checks with Tomas before she answers",
            ),
            t("2026-11-10T09:00:00Z"),
        )
        .unwrap();
    let view = memory.belief(&stated).unwrap().unwrap();
    assert_eq!(view.belief.state, BeliefState::Active);
    assert!((view.belief.confidence - 0.60).abs() < 1e-9);
    assert_eq!(view.origin, BeliefOrigin::Stated);
    assert_eq!(view.belief.grounding, Grounding::Assumed);
    // A stated belief never expires; it moves with scores like any other.
    assert!(memory.expire(t("2027-03-01T09:00:00Z")).unwrap().is_empty());
    memory
        .step(
            &stated,
            &outcome("a1", "ta", t(FIRST), 0.0, 0.6),
            t("2027-03-01T09:00:00Z"),
        )
        .unwrap();
    assert!((conf(&memory, &stated) - 0.54).abs() < 1e-9);
    // Stating a claim an inferred candidate already holds makes a belief you stated.
    let both = claim(MAYA, "a date is at risk", "wants a call first");
    let inferred = memory
        .propose(&both, &[r("b1")], t("2027-03-02T09:00:00Z"))
        .unwrap();
    let said = memory.state(&both, t("2027-03-02T09:00:00Z")).unwrap();
    assert_ne!(said, inferred);
    let view = memory.belief(&said).unwrap().unwrap();
    assert_eq!(
        (view.origin, view.belief.state),
        (BeliefOrigin::Stated, BeliefState::Active)
    );
    assert!((view.belief.confidence - 0.60).abs() < 1e-9);
}

/// What you state again was last seen then, and has the score that records gave it. A row a
/// model proposed or one that is closed is not confirmed by it.
#[test]
fn what_you_state_again_was_last_seen_then_and_keeps_its_score() {
    let db = world("again");
    let memory = Memory::open(&db).unwrap();
    let words = claim(
        MAYA,
        "Q4 dates come up",
        "checks with Tomas before she answers",
    );
    let stated = memory.state(&words, t("2026-11-10T09:00:00Z")).unwrap();
    memory
        .step(
            &stated,
            &outcome("a1", "ta", t(FIRST), 0.0, 0.6),
            t("2026-11-11T09:00:00Z"),
        )
        .unwrap();
    let seen = || memory.belief(&stated).unwrap().unwrap().last_seen;
    assert_eq!(seen(), Some(t("2026-11-10T09:00:00Z")));

    let later = t("2027-03-01T09:00:00Z");
    let again = claim(
        MAYA,
        "q4 dates come up.",
        "Checks with Tomas before she answers",
    );
    assert!(memory.confirm(&again, later).unwrap());
    assert_eq!(seen(), Some(later));
    assert!((conf(&memory, &stated) - 0.54).abs() < 1e-9);
    assert_eq!(memory.beliefs(&MAYA.into(), later).unwrap().len(), 1);
    // As the app knew it before, it was not confirmed yet.
    let before = memory
        .belief_known_at(&stated, t("2027-02-01T09:00:00Z"))
        .unwrap();
    assert_eq!(before.unwrap().last_seen, Some(t("2026-11-10T09:00:00Z")));

    let other = claim(MAYA, "a date is at risk", "wants a call first");
    memory.propose(&other, &[r("b1")], later).unwrap();
    assert!(!memory.confirm(&other, later).unwrap());
    memory.contradict(&stated, later).unwrap();
    assert!(!memory.confirm(&words, later).unwrap());
}

#[test]
fn a_belief_closes_under_0_20_only_after_5_scored_records_or_when_you_contradict_it() {
    let db = folder("closing");
    let memory = Memory::open(&db).unwrap();
    let at = |d: i64| t("2026-10-01T09:00:00Z").plus(days(d));
    for d in 0..6 {
        let id = format!("m{d}");
        memory
            .store_episode(
                &said(&id, &format!("th{}", d % 2), at(d), "Fine, cut it."),
                at(d),
            )
            .unwrap();
    }
    let b = memory
        .state(
            &claim(
                MAYA,
                "asked to cut scope without numbers",
                "approves the cut anyway",
            ),
            at(0),
        )
        .unwrap();
    let now = at(10);
    // Four misses against 1.0 take it from 0.60 to 0.20; a fifth to 0.10.
    for d in 0..4 {
        memory
            .step(
                &b,
                &outcome(&format!("m{d}"), &format!("th{}", d % 2), at(d), 0.0, 1.0),
                now,
            )
            .unwrap();
    }
    memory
        .step(&b, &outcome("m4", "th0", at(4), 0.0, 0.0), now)
        .unwrap();
    // Five scored records at 0.20 is not under 0.20: still active, until a sixth record
    // takes it under.
    assert_eq!(state(&memory, &b), BeliefState::Active);
    memory
        .step(&b, &outcome("m5", "th1", at(5), 0.0, 1.0), now)
        .unwrap();
    let view = memory.belief(&b).unwrap().unwrap();
    assert!(view.belief.confidence < 0.20);
    assert_eq!(view.scored, 6);
    assert_eq!(view.belief.state, BeliefState::Closed);
    assert_eq!(
        view.closed_because.as_deref(),
        Some("under 0.20 after 6 scored records")
    );

    // Under 0.20 with fewer than five scored records stays open.
    let db = folder("closing-early");
    let memory = Memory::open(&db).unwrap();
    for d in 0..4 {
        memory
            .store_episode(&said(&format!("n{d}"), "th", at(d), "No."), at(d))
            .unwrap();
    }
    let b = memory
        .propose(
            &claim(MAYA, "a meeting moves twice", "declines the third time"),
            &[r("n0")],
            at(0),
        )
        .unwrap();
    for d in 0..4 {
        memory
            .step(&b, &outcome(&format!("n{d}"), "th", at(d), 0.0, 1.0), at(5))
            .unwrap();
    }
    assert!(conf(&memory, &b) < 0.15, "0.50 less four steps of 0.10");
    assert_eq!(
        state(&memory, &b),
        BeliefState::Candidate,
        "four scored records"
    );
    // You contradict it: closed, whatever its score.
    memory.contradict(&b, at(6)).unwrap();
    let view = memory.belief(&b).unwrap().unwrap();
    assert_eq!(view.belief.state, BeliefState::Closed);
    assert_eq!(view.closed_because.as_deref(), Some("you contradicted it"));
    // A closed belief takes no further step.
    memory
        .store_episode(&said("n9", "th", at(9), "No."), at(9))
        .unwrap();
    assert_eq!(
        memory
            .step(&b, &outcome("n9", "th", at(9), 1.0, 0.0), at(9))
            .unwrap(),
        Step::Closed
    );
}

#[test]
fn a_correction_row_reverses_exactly_the_step_its_record_caused() {
    let db = world("correction");
    let memory = Memory::open(&db).unwrap();
    let b = candidate(&memory);
    let other = memory
        .propose(
            &claim(MAYA, "a date slips", "wants to hear it the same day"),
            &[r("a1")],
            t("2026-09-10T09:00:00Z"),
        )
        .unwrap();

    // Two forecasts about records a1 and b1, both citing the belief; a1's also cites the
    // other belief.
    let opened = t("2026-09-11T09:00:00Z");
    let f1 = forecast(MAYA, opened, 0.30);
    let f2 = forecast(MAYA, opened.plus(hours(1)), 0.60);
    ledger(&db, opened, vec![Row::Forecast(f1.clone())]);
    ledger(&db, opened.plus(hours(1)), vec![Row::Forecast(f2.clone())]);
    let cite = |f: &kernel::ledger::Forecast, belief: &BeliefId, rec: &str, th: &str| {
        memory
            .cite(
                &f.id,
                &Citation {
                    belief: belief.clone(),
                    expects: "yes".into(),
                    record: EventId::new(rec),
                    thread: th.into(),
                    at: t(FIRST),
                    situation: Vec::new(),
                },
                opened.plus(hours(1)),
            )
            .unwrap()
    };
    cite(&f1, &b, "a1", "ta");
    cite(&f1, &other, "a1", "ta");
    cite(&f2, &b, "b1", "tb");

    // Both settle "no": silence was read.
    let r1 = resolution(&f1, "no", t("2026-09-12T09:00:00Z"));
    let r2 = resolution(&f2, "no", t("2026-09-12T09:00:00Z"));
    ledger(
        &db,
        t("2026-09-12T09:00:00Z"),
        vec![Row::Resolution(r1.clone()), Row::Resolution(r2)],
    );
    memory.settle(t("2026-09-12T10:00:00Z")).unwrap();
    // 0.50 - 0.03 (a1: miss against 0.30) - 0.06 (b1: miss against 0.60) = 0.41.
    assert!((conf(&memory, &b) - 0.41).abs() < 1e-9);
    assert!((conf(&memory, &other) - 0.47).abs() < 1e-9);
    // Settling again changes nothing.
    memory.settle(t("2026-09-12T11:00:00Z")).unwrap();
    assert!((conf(&memory, &b) - 0.41).abs() < 1e-9);

    // A source connected later held a reply: a correction row replaces r1.
    let c1 = correction(&f1, &r1.id, "yes", t("2026-09-14T09:00:00Z"));
    ledger(
        &db,
        t("2026-09-14T09:00:00Z"),
        vec![Row::Correction(c1.clone())],
    );
    memory.settle(t("2026-09-14T10:00:00Z")).unwrap();
    // a1's step is reversed, exactly, for each belief it moved; b1's stays.
    assert!((conf(&memory, &b) - 0.44).abs() < 1e-9);
    assert!((conf(&memory, &other) - 0.50).abs() < 1e-9);
    let last = memory.versions(&b).unwrap().pop().unwrap();
    assert_eq!(
        last.evidence,
        vec![EventId::new(format!("correction/{}", c1.id))]
    );
    let view = memory.belief(&b).unwrap().unwrap();
    assert_eq!(view.records, 1, "the reversed record no longer counts");
    // Settling again reverses nothing twice.
    memory.settle(t("2026-09-14T11:00:00Z")).unwrap();
    assert!((conf(&memory, &b) - 0.44).abs() < 1e-9);
    assert_eq!(memory.versions(&b).unwrap().len(), 4);
}

#[test]
fn a_new_reply_citation_keeps_the_step_until_the_answer_changes() {
    let db = world("new-citation");
    let memory = Memory::open(&db).unwrap();
    let b = candidate(&memory);
    let opened = t("2026-09-11T09:00:00Z");
    let f = forecast(MAYA, opened, 0.30);
    ledger(&db, opened, vec![Row::Forecast(f.clone())]);
    memory
        .cite(
            &f.id,
            &Citation {
                belief: b.clone(),
                expects: "yes".into(),
                record: EventId::new("a1"),
                thread: "ta".into(),
                at: t(FIRST),
                situation: Vec::new(),
            },
            opened,
        )
        .unwrap();
    let at = opened.plus(hours(2));
    let mut answer = resolution(&f, "yes", at);
    answer.cites = vec![EventId::new("noon")];
    ledger(&db, at, vec![Row::Resolution(answer.clone())]);
    assert_eq!(memory.settle(at).unwrap().stepped, 1);
    let versions = memory.versions(&b).unwrap();

    let later = at.plus(hours(1));
    let mut evidence = correction(&f, &answer.id, "yes", later);
    evidence.cites = vec![EventId::new("earlier")];
    ledger(&db, later, vec![Row::Correction(evidence.clone())]);
    assert_eq!(memory.settle(later).unwrap(), Default::default());
    assert_eq!(memory.versions(&b).unwrap(), versions);

    // A subsequent change in value still reverses the original step exactly once.
    let end = opened.plus(days(1));
    let changed = correction(&f, &evidence.id, "no", end);
    ledger(&db, end, vec![Row::Correction(changed)]);
    assert_eq!(memory.settle(end).unwrap().reversed, 1);
    assert!((conf(&memory, &b) - 0.50).abs() < 1e-9);
    assert_eq!(memory.settle(end).unwrap(), Default::default());
}

#[test]
fn a_surprise_is_tested_against_the_situation_before_the_belief_moves() {
    let db = world("situation");
    let memory = Memory::open(&db).unwrap();
    let b = candidate(&memory);
    let now = t("2026-09-20T09:00:00Z");
    // An ordinary result moves it, quarter-end or not.
    let mut o = outcome("a1", "ta", t(FIRST), 1.0, 0.7);
    o.situation = vec!["quarter-end".into()];
    assert!(matches!(
        memory.step(&b, &o, now).unwrap(),
        Step::Moved { .. }
    ));
    // A surprise at quarter-end, with no such miss outside it: the situation explains it,
    // and the belief does not move.
    let before = conf(&memory, &b);
    let mut o = outcome("a2", "ta", t(FIRST), 0.0, 0.9);
    o.situation = vec!["quarter-end".into()];
    assert_eq!(
        memory.step(&b, &o, now).unwrap(),
        Step::Explained {
            reading: "quarter-end".into()
        }
    );
    assert!((conf(&memory, &b) - before).abs() < 1e-12);
    // The same miss with no reading in force: the person's belief moves.
    assert!(matches!(
        memory
            .step(&b, &outcome("b1", "tb", t(FIRST), 0.0, 0.9), now)
            .unwrap(),
        Step::Moved { .. }
    ));
    // Now the miss has happened outside quarter-end too, so quarter-end no longer
    // explains it.
    let mut o = outcome("c1", "tc", t(FIRST), 0.0, 0.9);
    o.situation = vec!["quarter-end".into()];
    assert!(matches!(
        memory.step(&b, &o, now).unwrap(),
        Step::Moved { .. }
    ));
    let changes = memory.changes(&b).unwrap();
    assert!(
        changes
            .iter()
            .any(|c| c.contains("quarter-end was tested and did not explain it"))
    );
}
