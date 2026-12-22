//! Issue #134: one ask, put to two to four candidates, compared on whether each replies
//! inside the window, from their own record. Each test names the acceptance sentence it
//! checks. Real components throughout: the people pack, a data folder, the run sets of
//! package 4.1 and the gate of package 4.2. No model is called.
//!
//! The fixtures' fortnight gives each person a record of their own: Maya answered both
//! asks you sent her inside two days, Tomas answered none of his one (the other went void
//! when he was away). Priya, Lena and Omar are invented here with no record at all.

mod situation_support;
mod support;

use advisor::runs::{Runner, Runs, Shown};
use advisor::situations::{Advisor, Error, Fc, Record, State, Verdict, gate};
use kernel::engine::World;
use kernel::nouns::{EntityId, Span, Time};
use scoring::ledger::Ledger;
use situation_support::*;

const MAYA: &str = "people/person_ask_them@maya";
const TOMAS: &str = "people/person_ask_them@tomas";
const PRIYA: &str = "people/person_ask_them@priya";
const REPLY: &str = "people/replies_within-v1";
const WORDS: &str = "Who should review the storage budget draft?";

fn later(hours: i64) -> Time {
    raised().plus(Span(hours * 3_600))
}

fn id(name: &str) -> EntityId {
    EntityId::new(name)
}

/// The people world, with more invented people who have no record of their own.
fn world_with(names: &[&str]) -> World {
    let mut world = world();
    let tomas = world.entities[&tomas()].clone();
    for name in names {
        let mut person = tomas.clone();
        person.id = id(name);
        person.keys = [("handle".to_owned(), (*name).to_owned())].into();
        world.entities.insert(person.id.clone(), person);
    }
    world
}

fn advisor<'a>(db: &'a store::Db, world: &'a World, runs: Runs) -> Advisor<'a> {
    Advisor::new(db, world, templates())
        .unwrap()
        .with_runs(runs)
}

/// Describe the ask, play its run set and show it.
fn described<'a>(advisor: &Advisor<'a>, who: &[&str]) -> advisor::situations::Situation {
    let who: Vec<EntityId> = who.iter().map(|w| id(w)).collect();
    let s = advisor.describe_candidates(WORDS, &who, raised()).unwrap();
    advisor.simulate(raised()).unwrap();
    advisor.pass(raised()).unwrap();
    advisor.situation(&s.id).unwrap()
}

fn choice<'s>(
    s: &'s advisor::situations::Situation,
    key: &str,
) -> &'s advisor::situations::Drafted {
    s.choices
        .iter()
        .find(|c| c.choice.as_str() == key)
        .unwrap_or_else(|| panic!("no choice {key}: {:?}", s.choices))
}

// ---------------------------------------------------------------------------
// 1. You can describe one ask with two to four candidates. Compare shows, for each, the
//    share of runs with a reply inside the window, from that candidate's own record.

#[test]
fn one_ask_with_candidates_shows_each_ones_reply_share_from_their_own_record() {
    let db = fresh("candidates-compare");
    let world = world();
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["maya", "tomas"]);
    assert_eq!(s.state, State::Shown, "{s:?}");

    let ids: Vec<&str> = s.choices.iter().map(|c| c.choice.as_str()).collect();
    assert_eq!(ids, [MAYA, TOMAS], "one choice per candidate: asking them");
    let record = |key: &str| {
        let c = choice(&s, key)
            .candidate
            .clone()
            .expect("a candidate's choice");
        (c.subject, c.asks, c.replied, c.held_back)
    };
    assert_eq!(record(MAYA), (id("maya"), 2, 2, None));
    assert_eq!(record(TOMAS), (id("tomas"), 1, 0, None));
    assert!(choice(&s, MAYA).why.contains("2 of 2"), "{:?}", s.choices);
    assert!(choice(&s, TOMAS).why.contains("0 of 1"), "{:?}", s.choices);

    let job = s.job.clone().expect("the candidates are played");
    let runner = Runner::new(&db, &world).unwrap();
    let plan = runner.plan(&job).unwrap();
    for (i, who) in ["maya", "tomas"].into_iter().enumerate() {
        assert_eq!(plan.choices[i].subject, id(who));
        assert!(
            plan.questions[i].iter().all(|q| q.subject == id(who)),
            "{who}'s runs read questions about {who}"
        );
    }
    // No run plays at the pack's starting chance, so the plan names none for Compare to
    // show: each candidate's chance is their own record.
    let timing = plan
        .timing
        .as_ref()
        .expect("the plan keeps its starting delay");
    assert_eq!(timing.chance, None, "{timing:?}");
    let shown = runner.shown(&job, raised()).unwrap();
    assert_eq!(shown.lead.question.as_str(), REPLY);
    assert_eq!(shown.lead.outcome, "yes");
    let raw = |key: &str| {
        shown
            .choices
            .iter()
            .find(|c| c.choice.as_str() == key)
            .unwrap_or_else(|| panic!("{key} was not played: {shown:?}"))
            .lead
            .raw
    };
    // Each candidate's runs play at their own rate: Maya replied to every ask, Tomas to
    // none.
    assert!(raw(MAYA) >= 0.75, "{}", raw(MAYA));
    assert_eq!(raw(TOMAS), 0.0);

    let card = advisor.card(&s.id, later(1)).unwrap();
    for c in &card.choices {
        assert!(c.lead.is_some(), "{} shows its share: {card:?}", c.choice);
        assert!(c.questions.contains_key(REPLY), "{c:?}");
    }
}

#[test]
fn an_ask_takes_two_to_four_different_people_and_nothing_else() {
    let db = fresh("candidates-refused");
    let world = world_with(&["priya", "lena", "omar"]);
    let advisor = advisor(&db, &world, runs());
    // A person and a team may stand in one ask since issue #197. A meeting answers none.
    let cases: [(&[&str], &str); 5] = [
        (&["maya"], "two to four"),
        (&["maya", "tomas", "priya", "lena", "omar"], "two to four"),
        (&["maya", "maya"], "twice"),
        (&["maya", "nobody"], "not in your world"),
        (&["maya", "planning"], "people/meeting"),
    ];
    for (who, why) in cases {
        let who: Vec<EntityId> = who.iter().map(|w| id(w)).collect();
        let refused = advisor.describe_candidates(WORDS, &who, raised());
        match refused {
            Err(Error::Invalid(said)) => assert!(said.contains(why), "{who:?}: {said}"),
            other => panic!("{who:?}: {other:?}"),
        }
    }
    let refused = advisor.describe_candidates("  ", &[id("maya"), id("tomas")], raised());
    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    assert!(
        advisor.situations().unwrap().is_empty(),
        "nothing was raised"
    );
}

// ---------------------------------------------------------------------------
// 2. A candidate with no record is held back, with the reason. It is not ranked.

#[test]
fn a_candidate_with_no_record_is_held_back_with_the_reason_and_never_ranked() {
    let db = fresh("candidates-held-back");
    let world = world_with(&["priya", "lena"]);
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["maya", "tomas", "priya"]);

    let priya = choice(&s, PRIYA);
    let held = priya.candidate.as_ref().unwrap();
    assert_eq!((held.asks, held.replied), (0, 0));
    let why = held.held_back.clone().expect("Priya is held back");
    assert!(why.contains("no record of their own"), "{why}");
    assert!(
        priya.why.contains(&why),
        "the reason is shown with the choice"
    );

    let job = s.job.clone().unwrap();
    let runner = Runner::new(&db, &world).unwrap();
    let plan = runner.plan(&job).unwrap();
    assert!(
        plan.choices.iter().all(|c| c.subject != id("priya")),
        "Priya is not played"
    );
    let shown = runner.shown(&job, raised()).unwrap();
    assert!(shown.choices.iter().all(|c| c.choice.as_str() != PRIYA));
    assert_ne!(shown.leader.as_ref().map(|c| c.as_str()), Some(PRIYA));
    let card = advisor.card(&s.id, later(1)).unwrap();
    let row = card
        .choices
        .iter()
        .find(|c| c.choice.as_str() == PRIYA)
        .unwrap();
    assert_eq!(row.lead, None, "no share is shown for her");

    // With nobody's record to go on, nothing is played and nothing is picked.
    let s = advisor
        .describe_candidates(
            "Who can cover the on-call week?",
            &[id("priya"), id("lena")],
            later(1),
        )
        .unwrap();
    advisor.pass(later(1)).unwrap();
    let s = advisor.situation(&s.id).unwrap();
    assert_eq!(s.job, None);
    let verdict = s.verdict.unwrap();
    assert_eq!(verdict.pick(), None);
    assert_eq!(
        verdict.why(),
        "no candidate has a record of their own, so none is played and nothing is ranked"
    );
}

/// A quick reply is known before silence is. Counting it early would leave only the asks
/// that were answered in the record.
#[test]
fn an_ask_counts_only_once_its_whole_window_is_read_whether_or_not_it_was_answered() {
    let db = fresh("candidates-open-window");
    let world = world_with(&["priya", "omar"]);
    for who in ["priya", "omar"] {
        let at = later(-2);
        record(
            &db,
            &format!("ask-{who}"),
            "people/message",
            at,
            &[who],
            &[],
        );
        let at = later(-1);
        record(
            &db,
            &format!("back-{who}"),
            "people/replied",
            at,
            &[who],
            &[],
        );
    }
    let at = later(-96);
    record(&db, "ask-omar-old", "people/message", at, &["omar"], &[]);
    let advisor = advisor(&db, &world, runs());

    // Now, and three days on with nothing more read: the clock alone closes no window.
    for now in [raised(), later(72)] {
        let who = [id("priya"), id("omar")];
        let s = advisor.describe_candidates(WORDS, &who, now).unwrap();
        let record = |i: usize| {
            let c = s.choices[i].candidate.as_ref().unwrap();
            (c.asks, c.replied, c.held_back.is_some())
        };
        assert_eq!(record(0), (0, 0, true), "Priya's only window is open");
        assert_eq!(record(1), (1, 0, false), "Omar's old ask went unanswered");
    }
}

// ---------------------------------------------------------------------------
// 3. Taking a candidate commits that candidate's forecasts only. The others go void.

#[test]
fn taking_a_candidate_commits_that_candidates_forecasts_only_and_the_others_go_void() {
    let db = fresh("candidates-take");
    let world = world_with(&["priya"]);
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["maya", "tomas", "priya"]);

    let taken = advisor.take(&s.id, TOMAS, later(1)).unwrap();
    assert_eq!(taken.state, State::Acted);
    assert_eq!(taken.forecasts.len(), 3, "{:?}", taken.forecasts);
    for (key, fc) in &taken.forecasts {
        let want = if key == TOMAS {
            Fc::Committed
        } else {
            Fc::Void
        };
        assert_eq!(*fc, want, "{key}");
    }
    assert!(!taken.committed.is_empty(), "{:?}", taken.note);
    let ledger = Ledger::read(&db, Time(i64::MAX / 4)).unwrap();
    let made: Vec<_> = ledger
        .forecasts()
        .iter()
        .filter(|f| f.question.opened == later(1))
        .collect();
    assert_eq!(made.len(), taken.committed.len(), "nothing else committed");
    for f in made {
        assert!(taken.committed.contains(&f.id));
        assert_eq!(f.question.subject, id("tomas"), "{:?}", f.question);
    }
    let d = advisor.decisions().unwrap();
    assert_eq!(d[0].choice.as_deref(), Some(TOMAS));
    assert_eq!(d[0].forecasts, taken.committed);
}

// ---------------------------------------------------------------------------
// 4. A pick appears only under the existing gate.

/// A scored record that earns a pick, when the lead is clear.
fn earned() -> Record {
    Record {
        setup: "set-up".into(),
        scored: 30,
        compared: 30,
        beats_baselines: true,
    }
}

#[test]
fn a_pick_among_candidates_appears_only_under_the_existing_gate() {
    let db = fresh("candidates-gate");
    let world = world();
    // The fortnight's three asks are too few for a clear lead: 19 of 20 and 5 of 30 are not.
    asked(&db, "maya", 18, 17);
    asked(&db, "tomas", 29, 5);
    let advisor = advisor(&db, &world, Runs { first: 40, max: 40 });
    let s = described(&advisor, &["maya", "tomas"]);
    let runner = Runner::new(&db, &world).unwrap();
    let shown = runner.shown(s.job.as_ref().unwrap(), raised()).unwrap();
    let order = shown.order.clone().expect("a paired order at 40 runs");
    assert!(order.clear(), "Maya leads in the runs: {order:?}");
    assert_eq!(order.leader.as_str(), MAYA);

    // No scored record under this set-up: held back, with no pick.
    let verdict = s.verdict.clone().unwrap();
    assert!(matches!(verdict, Verdict::HeldBack { .. }), "{verdict:?}");
    assert!(verdict.why().contains("no scored record"), "{verdict:?}");
    assert_eq!(verdict.pick(), None);

    // The same gate, given a record that earns a pick, names a candidate you can take.
    let picked = gate::verdict(&shown, &earned(), None);
    assert_eq!(picked.pick().map(|c| c.as_str()), Some(MAYA), "{picked:?}");
    advisor.take(&s.id, MAYA, later(1)).unwrap();
}

// ---------------------------------------------------------------------------
// 5. Each candidate's rate is counted from a few asks. However many runs are played at
//    it, a gap that so few asks could undo is no clear lead and earns no pick.

/// Ask `who` this often, three days apart so that no reply falls in two windows, all of
/// them read long ago. They answer the first `replied` an hour later.
fn asked(db: &store::Db, who: &str, asks: u32, replied: u32) {
    for n in 0..asks {
        let at = later(-72 * (10 + i64::from(n)));
        let id = format!("asked-{who}-{n}");
        record(db, &id, "people/message", at, &[who], &[]);
        if n < replied {
            let (id, at) = (format!("answered-{who}-{n}"), at.plus(Span(3_600)));
            record(db, &id, "people/replied", at, &[who], &[]);
        }
    }
}

/// Candidates with these records, as who, asks and replies, compared: what is shown, and
/// the verdict given a scored record that earns a pick.
fn compared(name: &str, records: &[(&str, u32, u32)]) -> (Shown, Verdict) {
    let db = fresh(name);
    let who: Vec<&str> = records.iter().map(|r| r.0).collect();
    let world = world_with(&who);
    for (who, asks, replied) in records {
        asked(&db, who, *asks, *replied);
    }
    let advisor = advisor(&db, &world, Runs::default());
    let s = described(&advisor, &who);
    for (c, (who, asks, replied)) in s.choices.iter().zip(records) {
        let own = c.candidate.as_ref().unwrap();
        assert_eq!((own.asks, own.replied), (*asks, *replied), "{who}");
    }
    let runner = Runner::new(&db, &world).unwrap();
    let shown = runner.shown(s.job.as_ref().unwrap(), raised()).unwrap();
    let verdict = gate::verdict(&shown, &earned(), None);
    (shown, verdict)
}

#[test]
fn a_gap_a_few_asks_could_undo_is_no_clear_lead_and_a_wide_one_is() {
    // One more missed reply makes these level: 18 of 20 and 27 of 30 are both 90%.
    let (shown, verdict) = compared("candidates-close", &[("priya", 20, 19), ("omar", 30, 27)]);
    let said = &shown.words[0];
    assert!(said.contains("No clear order"), "{said}\n{verdict:?}");
    assert_eq!(verdict.pick(), None, "{said}\n{verdict:?}");

    let (shown, verdict) = compared("candidates-wide", &[("priya", 20, 19), ("omar", 30, 5)]);
    let said = &shown.words[0];
    assert!(said.contains("Clear lead"), "{said}\n{verdict:?}");
    assert_eq!(verdict.pick().map(|c| c.as_str()), Some(PRIYA), "{said}");
}

/// Lena was asked once. One missed reply does not show that Lena answers less often.
#[test]
fn a_lead_is_clear_only_over_every_other_candidate() {
    let records = [("priya", 20, 19), ("omar", 30, 5), ("lena", 1, 0)];
    let (shown, verdict) = compared("candidates-one-ask", &records);
    let said = &shown.words[0];
    assert!(said.contains("No clear order"), "{said}\n{verdict:?}");
    assert!(said.contains("person_ask_them@lena"), "{said}");
    assert_eq!(shown.runs.per_choice, 40, "more runs cannot settle it");
    let pair = shown.order.as_ref().unwrap();
    assert!(pair.high <= 1.0, "a gap between two shares: {pair:?}");
    assert_eq!(verdict.pick(), None, "{said}\n{verdict:?}");
}

// ---------------------------------------------------------------------------
// [Situation] "every situation ends": an ask put to nobody by its deadline ends, and
// every candidate's forecasts go void. There is no "do nothing" to take.

#[test]
fn an_ask_put_to_nobody_ends_at_its_deadline_with_every_forecast_void() {
    let db = fresh("candidates-deadline");
    let world = world();
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["maya", "tomas"]);
    let after = s.deadline.plus(Span(3_600));
    let passed = advisor.review(after).unwrap();
    assert!(passed.expired.contains(&s.id), "{passed:?}");
    let s = advisor.situation(&s.id).unwrap();
    assert_eq!(s.state, State::Expired);
    assert_eq!(s.taken, None);
    assert!(s.committed.is_empty());
    assert!(s.forecasts.values().all(|fc| *fc == Fc::Void), "{s:?}");
}

// ---------------------------------------------------------------------------
// Compare's "Rehearse" on a candidate's row rehearses the ask with that candidate.

#[test]
fn a_candidates_choice_is_rehearsed_with_that_candidate() {
    use advisor::rehearse::{Error as RehearseError, Rehearse, Start};
    let db = fresh("candidates-rehearse");
    let world = world();
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["maya", "tomas"]);
    let rehearse = Rehearse::open(&db, &world, None).unwrap();
    let start = |who: &str| Start {
        person: id(who),
        situation: Some(s.id.clone()),
        choice: Some(kernel::nouns::ChoiceTemplateId::new(TOMAS)),
        ..Start::default()
    };
    let wrong = rehearse.start(&start("maya"), later(1));
    assert!(
        matches!(&wrong, Err(RehearseError::Invalid(why)) if why.contains("tomas")),
        "{wrong:?}"
    );
    let shown = rehearse.start(&start("tomas"), later(1)).unwrap();
    assert_eq!(shown.person, id("tomas"));
}
