//! Run sets (package 4.1): a choice played forward many times, on the people pack's
//! invented world. Voices answer through the gateway from a model in this process; the
//! pack's own behaviours need no model at all.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use advisor::runs::{Counted, Lead, Played, Runner, Runs, Shown, Step};
use advisor::situations::APP_READING;
use kernel::api::{Cursor, LogId, Row, Store};
use kernel::engine::{self, Frame, Run};
use kernel::ledger::{
    Forecast, Loss, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey, brier,
};
use kernel::nouns::{
    EntityId, Event, EventId, EventType, QuestionTemplateId, SourceId, Span, Time, Value,
};
use kernel::questions::Distribution;
use schedule::{JobTable, SeedState};
use store::Db;
use support::*;

fn replies() -> QuestionTemplateId {
    QuestionTemplateId::new("people/replies_within-v1")
}

/// Play a job to its end and show it.
fn finish(runner: &Runner, job: &str) -> Shown {
    assert_eq!(runner.work(job, now).unwrap(), Step::Settled);
    runner.shown(job, now()).unwrap()
}

fn bytes(runs: Vec<(u32, Run)>) -> Vec<u8> {
    engine::log_bytes(&runs.into_iter().map(|(_, r)| r).collect::<Vec<_>>())
}

fn runs(first: u32, max: u32) -> Runs {
    Runs { first, max }
}

// ---------------------------------------------------------------------------
// Done when 1: same frame, same log; a failed call retried on its seed, then shown.

#[test]
fn the_same_frame_plays_the_same_log() {
    let world = voiced();
    let play = |seed: u64| {
        let db = folder("same-frame");
        let model = Model::replying();
        let runner = Runner::new(&db, &world)
            .unwrap()
            .with_model(free(&db, &model));
        let mut a = ask(&["person_send_now"]);
        a.runs = runs(12, 12);
        a.seed = seed;
        runner.create("job", &a, now()).unwrap();
        finish(&runner, "job");
        bytes(runner.runs("job").unwrap())
    };
    let first = play(7);
    assert_eq!(first, play(7), "same frame, same log");
    assert_ne!(first, play(8), "another seed plays other runs");
}

#[test]
fn a_failed_call_is_retried_on_its_seed_then_shown_as_failed() {
    let world = voiced();
    let db = folder("failed");
    let model = Model::new(|c| {
        if c.seed % 5 == 0 {
            Err("the model is overloaded".into())
        } else {
            Ok(reply_by_seed(c))
        }
    });
    let runner = Runner::new(&db, &world)
        .unwrap()
        .with_model(free(&db, &model));
    let mut a = ask(&["person_send_now"]);
    a.runs = runs(40, 40);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    let c = &shown.choices[0];
    assert!(c.failed > 0, "some runs met a failing call: {c:?}");
    assert_eq!(c.done + c.failed, c.asked);

    // Each failed seed was tried twice, and both tries made the same call, on the same
    // seed: the gateway's attempt and its retry, twice.
    let table = JobTable::new(&db).seeds("job").unwrap();
    for s in &c.seeds_failed {
        let row = table.iter().find(|r| r.seed == *s).unwrap();
        assert_eq!((row.state, row.tries), (SeedState::Failed, 2));
    }
    let mut per_call: BTreeMap<u64, usize> = BTreeMap::new();
    for call in model.calls().iter().filter(|c| c.seed % 5 == 0) {
        *per_call.entry(call.seed).or_default() += 1;
    }
    assert_eq!(
        per_call.len() as u32,
        c.failed,
        "one failing call per failed run"
    );
    assert!(per_call.values().all(|n| *n == 4), "{per_call:?}");

    // The failed share is shown, and the shares and it add up to every run asked for.
    let q = c
        .questions
        .iter()
        .find(|q| q.template == replies())
        .unwrap();
    let whole: f64 = q.raw.values().sum::<f64>() + q.not_yet + q.void + q.failed;
    assert!((whole - 1.0).abs() < 1e-9, "{q:?}");
    assert!((q.failed - f64::from(c.failed) / f64::from(c.asked)).abs() < 1e-9);
    assert!(c.failed_because.iter().all(|w| w.contains("overloaded")));
    assert!(
        shown
            .words
            .iter()
            .any(|w| w.contains(&format!("{} of {} runs failed", c.failed, c.asked))),
        "{:#?}",
        shown.words
    );
}

// ---------------------------------------------------------------------------
// Done when 2: a run set replayed from the cache makes no model call.

#[test]
fn a_run_set_replayed_from_the_cache_makes_no_model_call() {
    let world = voiced();
    let db = folder("replay");
    let model = Model::replying();
    let gw = free(&db, &model);
    let runner = Runner::new(&db, &world).unwrap().with_model(gw.clone());
    let mut a = ask(&["person_send_now", "person_ask_them"]);
    a.runs = runs(20, 20);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    let calls = model.count();
    assert!(calls >= 40, "every run asked the model once: {calls}");
    let kept = runner.runs("job").unwrap();

    // Each run again, from the cache: the same log, and every reply read from it.
    let replaying = Runner::new(&db, &world)
        .unwrap()
        .with_model(gw.clone())
        .replaying();
    let mut seeds: Vec<u32> = shown
        .choices
        .iter()
        .flat_map(|c| c.seeds_done.clone())
        .collect();
    seeds.sort();
    let again: Vec<(u32, Run)> = seeds
        .iter()
        .map(|s| {
            let r = replaying.replay("job", *s).unwrap();
            assert!(r.spoken.said.iter().all(|s| s.cached));
            (*s, r.run)
        })
        .collect();
    assert_eq!(bytes(again), bytes(kept.clone()));

    // The whole set again as a new job on the same frame, from the cache.
    replaying.create("again", &a, now()).unwrap();
    let shown_again = finish(&replaying, "again");
    assert_eq!(bytes(replaying.runs("again").unwrap()), bytes(kept));
    assert_eq!(shown_again.runs.failed, 0);
    assert_eq!(model.count(), calls, "no call reached the model");

    // A replay never reaches the model, even for a reply the cache does not hold: the
    // run fails instead.
    let mut other = a.clone();
    other.seed = 8;
    replaying.create("uncached", &other, now()).unwrap();
    let missed = finish(&replaying, "uncached");
    assert_eq!(model.count(), calls, "a replay that misses calls no model");
    assert_eq!(missed.runs.done, 0);
    assert_eq!(missed.runs.failed, missed.runs.asked);
}

// ---------------------------------------------------------------------------
// Done when 3: no seed is dropped without appearing in the failed share.

#[test]
fn every_seed_asked_is_in_the_shares_or_in_the_failed_share() {
    let world = voiced();
    let db = folder("no-drop");
    let model = Model::new(|c| {
        if c.seed % 3 == 0 {
            Err("a dropped connection".into())
        } else {
            Ok(reply_by_seed(c))
        }
    });
    let runner = Runner::new(&db, &world)
        .unwrap()
        .with_model(free(&db, &model));
    let mut a = ask(&["person_send_now", "person_ask_them"]);
    a.runs = runs(30, 30);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");

    let asked: BTreeSet<u32> = JobTable::new(&db)
        .seeds("job")
        .unwrap()
        .iter()
        .map(|s| s.seed)
        .collect();
    let mut reported = BTreeSet::new();
    for c in &shown.choices {
        for s in c.seeds_done.iter().chain(&c.seeds_failed) {
            assert!(reported.insert(*s), "seed {s} is reported twice");
        }
    }
    assert_eq!(reported, asked);
    // Every share is over every run asked for: a failed run is in the failed share.
    for c in &shown.choices {
        for q in &c.questions {
            // An outcome question's answers are in its shares; a number's, in its spread.
            let answered = match &q.spread {
                Some(spread) if q.raw.is_empty() => f64::from(spread.runs) / f64::from(c.asked),
                _ => q.raw.values().sum::<f64>(),
            };
            let whole = answered + q.not_yet + q.void + q.failed;
            assert!((whole - 1.0).abs() < 1e-9, "{q:?}");
            assert!(
                (q.failed - f64::from(c.failed) / f64::from(c.asked)).abs() < 1e-9,
                "the failed share of {} is {} of {} runs: {q:?}",
                c.choice,
                c.failed,
                c.asked
            );
        }
    }
    assert!(shown.runs.failed > 0);
    assert_eq!(shown.runs.done + shown.runs.failed, shown.runs.asked);
    assert_eq!(shown.runs.asked as usize, asked.len());
}

// ---------------------------------------------------------------------------
// Build 2: 40 runs per choice; more until the lead is known to within 5 points; at most
// the cap.

#[test]
fn runs_stop_once_the_leading_share_is_known_to_within_5_points() {
    let (world, _) = people();
    let db = folder("early");
    let runner = Runner::new(&db, &world).unwrap();

    // An empty tail needs a second batch to get under five points.
    runner
        .create("still", &ask(&["person_do_nothing"]), now())
        .unwrap();
    let still = finish(&runner, "still");
    assert_eq!(still.runs.per_choice, 80);
    assert!(still.runs.stopped_early);
    assert!(still.words[0].contains("stopped at 80 runs per choice"));

    // Sent now, they reply about half the time: 40 runs do not pin that, so more come,
    // 40 at a time.
    runner
        .create("send", &ask(&["person_send_now"]), now())
        .unwrap();
    let send = finish(&runner, "send");
    let n = send.runs.per_choice;
    assert!(
        n > 40 && n <= 200 && n.is_multiple_of(40),
        "{n} runs per choice"
    );
    let lead = &send.choices[0].lead;
    let within = (lead.high - lead.share).max(lead.share - lead.low);
    assert!(n == 200 || within <= 0.05 + 1e-12, "{n} runs, ±{within}");

    // Never more than the cap.
    let mut capped = ask(&["person_send_now"]);
    capped.runs = runs(40, 80);
    runner.create("capped", &capped, now()).unwrap();
    let capped = finish(&runner, "capped");
    assert_eq!(capped.runs.per_choice, 80);
    assert!(!capped.runs.stopped_early);
    assert!(capped.words[0].contains("no early stop"));
}

// ---------------------------------------------------------------------------
// Builds 3 and 4: the interval, and one anchor for every choice by one weight.

/// A scored record for replies within two days: `yes` of `n` past questions ended yes,
/// each forecast at `p` for yes.
fn record(db: &Db, n: usize, yes: usize, p: f64) {
    let (world, _) = people();
    let template = &world.schema.questions[&replies()];
    let setup = SetupKey::for_template(&world.schema, &replies(), &[], None, None).unwrap();
    let mut rows: BTreeMap<Time, Vec<Row>> = BTreeMap::new();
    for i in 0..n {
        let subject = if i % 2 == 0 { "maya" } else { "tomas" };
        let opened = t("2026-01-05T09:00:00Z").plus(Span(i as i64 * 3_600));
        let question = template.fill(EntityId::new(subject), opened, Vec::new());
        let due = question.due;
        let frame = Frame {
            as_of: opened,
            recorded_at: opened,
            horizon: due,
            seed: 0,
            setup: setup.clone(),
        };
        let dist = BTreeMap::from([("yes".to_owned(), p), ("no".to_owned(), 1.0 - p)]);
        let f = Forecast::new(
            question,
            frame,
            Distribution::Outcomes(dist.clone()),
            Origin::Simulation,
            opened,
        );
        let found = if i < yes { "yes" } else { "no" };
        let settled = due.plus(Span(60 + i as i64));
        let resolution = Resolution {
            id: format!("res-{i}"),
            forecast: f.id.clone(),
            found: Resolved::Value(Value::Text(found.into())),
            by: SettledBy::Rule,
            cites: Vec::new(),
            as_of: due,
            recorded_at: settled,
        };
        let score = Score {
            id: format!("score-{i}"),
            forecast: f.id.clone(),
            of: resolution.id.clone(),
            rule: Rule::Brier,
            value: Loss::Number(brier(&dist, found)),
            baselines: BTreeMap::new(),
            setup: setup.digest(),
            recorded_at: settled,
        };
        rows.entry(opened).or_default().push(Row::Forecast(f));
        rows.entry(settled)
            .or_default()
            .extend([Row::Resolution(resolution), Row::Score(score)]);
    }
    for (at, rows) in rows {
        db.append(LogId::Ledger, at, &rows, None).unwrap();
    }
}

#[test]
fn every_choice_shrinks_toward_one_anchor_by_one_weight_and_the_interval_widens_by_the_calibration_error()
 {
    let (world, _) = people();
    let mut a = ask(&["person_send_now", "person_ask_them", "person_do_nothing"]);
    a.runs = runs(40, 40);
    let play = |with_record: bool| {
        let db = folder("shrink");
        if with_record {
            record(&db, 30, 24, 0.7);
        }
        let runner = Runner::new(&db, &world).unwrap();
        runner.create("job", &a, now()).unwrap();
        finish(&runner, "job")
    };
    let bare = play(false);
    let held = play(true);

    assert_eq!(bare.anchor, None);
    assert!(bare.words.iter().any(|w| w.contains("no share is shrunk")));
    let anchor = held.anchor.clone().expect("a scored record is an anchor");
    assert_eq!(anchor.scored, 30);
    let w = 20.0 / (20.0 + 30.0);
    assert!((anchor.weight - w).abs() < 1e-12);
    let toward = anchor.shares["yes"];
    assert!(
        (toward - 25.0 / 32.0).abs() < 1e-12,
        "the base rate of the record"
    );
    // 30 forecasts at 0.7 for yes, and 80% were yes.
    let error = anchor.calibration_error;
    assert!((error - 0.1).abs() < 1e-9, "{error}");

    let shrink = |x: f64| w * toward + (1.0 - w) * x;
    for (b, h) in bare.choices.iter().zip(&held.choices) {
        assert_eq!(b.lead.raw, h.lead.raw, "the same runs");
        assert_eq!(b.lead.share, b.lead.raw, "no record, no shrinking");
        assert!((h.lead.share - shrink(b.lead.raw)).abs() < 1e-12);
        assert!((h.lead.low - (shrink(b.lead.low) - error).max(0.0)).abs() < 1e-12);
        assert!((h.lead.high - (shrink(b.lead.high) + error).min(1.0)).abs() < 1e-12);
        assert!(b.lead.low <= b.lead.raw && b.lead.raw <= b.lead.high);
        let q = h
            .questions
            .iter()
            .find(|q| q.template == replies())
            .unwrap();
        assert!(
            (q.shares["no"] - (w * anchor.shares["no"] + (1.0 - w) * q.raw["no"])).abs() < 1e-12
        );
    }
    // So every gap between choices narrows by the same factor.
    let gap = |s: &Shown| s.choices[0].lead.share - s.choices[2].lead.share;
    assert!(gap(&bare) > 0.0);
    assert!((gap(&held) - (1.0 - w) * gap(&bare)).abs() < 1e-12);
}

// ---------------------------------------------------------------------------
// Build 5: path clustering.

#[test]
fn paths_are_grouped_and_say_where_the_runs_split() {
    let (world, _) = people();
    let db = folder("paths");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["person_send_now"]);
    a.runs = runs(40, 40);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    let paths = &shown.choices[0].paths;
    let steps: Vec<Vec<String>> = paths.groups.iter().map(|g| g.steps.clone()).collect();
    let sent = "maya people/message".to_owned();
    let replied = "maya people/replied".to_owned();
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert!(steps.contains(&vec![sent.clone(), replied.clone()]));
    assert!(steps.contains(&vec![sent.clone()]));
    assert_eq!(paths.split_at, Some(2));
    let why = paths.why.clone().unwrap();
    assert!(
        why.contains(&replied) && why.contains("nothing more happens"),
        "{why}"
    );
    let total: u32 = paths.groups.iter().map(|g| g.runs).sum();
    assert_eq!(total, shown.choices[0].done);
    for g in &paths.groups {
        // A reply inside the window is the lead outcome, and silence is not.
        let expected = if g.steps.contains(&replied) { 1.0 } else { 0.0 };
        assert_eq!(g.lead, expected, "{g:?}");
        assert!((g.share - f64::from(g.runs) / 40.0).abs() < 1e-12);
    }
    assert!(shown.words.iter().any(|w| w.contains(&why)));
}

// ---------------------------------------------------------------------------
// Build 6: sensitivity runs.

#[test]
fn the_weakest_input_is_flipped_to_each_end_of_its_range_on_the_same_run_streams() {
    let (world, _) = people();
    let db = folder("weakest");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["team_propose", "team_do_nothing"]);
    a.subject = EntityId::new("storage");
    a.runs = runs(40, 40);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");

    let s = &shown.sensitivity;
    let weakest = s.weakest.clone().expect("the team's decision is assumed");
    assert_eq!(weakest.behaviour.as_str(), "people/team_decides-v1");
    assert_eq!(weakest.param, "chance");
    let (low, high) = (s.low.clone().unwrap(), s.high.clone().unwrap());
    assert_eq!((low.value, high.value), (0.2, 0.8));
    let base = shown.choices[0].lead.raw;
    assert!(
        low.shares[0] < base && base < high.shares[0],
        "{low:?} {base} {high:?}"
    );
    // Doing nothing decides nothing at either end: the lead holds.
    assert_eq!((low.shares[1], high.shares[1]), (0.0, 0.0));
    assert!(!low.flips && !high.flips);
    assert_eq!(
        shown.leader.as_ref().unwrap().as_str(),
        "people/team_propose"
    );
    assert!(
        shown
            .words
            .iter()
            .any(|w| w.starts_with("Weakest input: people/team_decides-v1"))
    );

    // Each variant played the base's run numbers: the same streams.
    let numbers = |runs: &[(u32, Run)]| -> BTreeMap<u64, usize> {
        let mut n = BTreeMap::new();
        for (_, r) in runs {
            *n.entry(r.run).or_default() += 1;
        }
        n
    };
    let all = runner.runs("job").unwrap();
    assert_eq!(all.len(), 40 * 2 * 3);
    assert!(numbers(&all).values().all(|n| *n == 2 * 3));
    assert_eq!(shown.runs.asked, 240);
}

#[test]
fn doubling_one_weight_can_change_the_lead_and_the_result_says_which() {
    let (world, _) = people();
    let db = folder("weights");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["person_send_now", "person_do_nothing"]);
    a.runs = runs(40, 80);
    a.weights = BTreeMap::from([
        ("people/replies_within-v1/yes".to_owned(), 1.0),
        ("people/replies_within-v1/no".to_owned(), 0.9),
    ]);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    assert_eq!(
        shown.leader.as_ref().unwrap().as_str(),
        "people/person_send_now"
    );
    let flips: BTreeMap<String, bool> = shown
        .sensitivity
        .weights
        .iter()
        .map(|w| (w.weight.clone(), w.flips))
        .collect();
    assert!(!flips["people/replies_within-v1/yes"]);
    assert!(flips["people/replies_within-v1/no"]);
    assert!(!shown.sensitivity.survives_weights);
    assert!(shown.words.contains(
        &"Doubling the weight on people/replies_within-v1/no changes the lead.".to_owned()
    ));
}

// ---------------------------------------------------------------------------
// Build 7: wider sampling is more wordings and a second model; temperature is unused.

#[test]
fn wider_sampling_draws_more_wordings_and_a_second_model() {
    let world = voiced();
    let sample = |wider: bool| {
        let db = folder("wider");
        let model = Model::replying();
        let runner = Runner::new(&db, &world)
            .unwrap()
            .with_model(free(&db, &model));
        let mut a = ask(&["person_send_now"]);
        a.runs = runs(40, 40);
        a.wider = wider;
        runner.create("job", &a, now()).unwrap();
        let shown = finish(&runner, "job");
        let calls = model.calls();
        for c in &calls {
            let sent = serde_json::to_string(c).unwrap();
            assert!(!sent.contains("temperature"), "{sent}");
        }
        let sets: BTreeSet<String> = calls.iter().map(|c| c.prompt_set.clone()).collect();
        let models: BTreeSet<String> = calls.iter().map(|c| c.model.clone()).collect();
        (shown, sets, models)
    };
    let (normal, sets, models) = sample(false);
    assert_eq!(
        sets,
        BTreeSet::from(["forms/voice-1@1".to_owned(), "forms/voice-2@1".to_owned()])
    );
    assert_eq!(models, BTreeSet::from(["small-model".to_owned()]));
    assert_eq!(
        (normal.wordings, normal.models.clone()),
        (2, vec!["small-model".to_owned()])
    );

    let (wide, sets, models) = sample(true);
    let wordings: BTreeSet<&str> = sets
        .iter()
        .map(|s| s.trim_end_matches("@1").trim_end_matches("-mid"))
        .collect();
    assert_eq!(wordings.len(), 4, "{sets:?}");
    assert_eq!(
        models,
        BTreeSet::from(["small-model".to_owned(), "mid-model".to_owned()])
    );
    assert_eq!(wide.wordings, 4);
    assert_eq!(
        wide.models,
        vec!["small-model".to_owned(), "mid-model".to_owned()]
    );
}

// ---------------------------------------------------------------------------
// Build 8: out of budget, the job pauses as "needs budget" with partial shares.

#[test]
fn out_of_budget_the_job_pauses_with_partial_shares_and_resumes_when_raised() {
    let world = voiced();
    let db = folder("budget");
    let model = Model::replying();
    // Each call may cost a few dollars, and ten are left.
    let runner = Runner::new(&db, &world)
        .unwrap()
        .with_model(gateway(&db, &model, 10.0, 1_000.0));
    let mut a = ask(&["person_send_now"]);
    a.runs = runs(20, 20);
    runner.create("job", &a, now()).unwrap();
    let step = runner.work("job", now).unwrap();
    let Step::Paused(why) = step else {
        panic!("the job pauses: {step:?}");
    };
    assert!(why.contains("is left"), "{why}");
    let shown = runner.shown("job", now()).unwrap();
    assert_eq!(shown.state, "paused");
    assert!(shown.partial);
    assert_eq!(shown.needs_budget.as_deref(), Some(why.as_str()));
    let r = &shown.runs;
    assert!(r.done > 0 && r.done < r.asked, "{r:?}");
    assert_eq!(r.failed, 0, "a refusal for budget is not a failure");
    assert!(shown.words[0].starts_with("Paused: needs budget"));
    assert!(shown.words[0].contains("every share is marked partial"));
    // Nothing more runs while it is paused, and no try was counted for the refused run.
    assert!(matches!(
        runner.step("job", now()).unwrap(),
        Step::Paused(_)
    ));
    let seeds = JobTable::new(&db).seeds("job").unwrap();
    assert!(seeds.iter().all(|s| s.tries <= 1), "{seeds:?}");
    assert_eq!(
        JobTable::new(&db).job_state("job").unwrap().as_deref(),
        Some("paused")
    );

    // The budget is raised: the job runs to its end.
    let raised = Runner::new(&db, &world)
        .unwrap()
        .with_model(gateway(&db, &model, 10_000.0, 1_000.0));
    assert!(raised.unpause("job").unwrap());
    let done = finish(&raised, "job");
    assert!(!done.partial);
    assert_eq!((done.runs.done, done.runs.failed), (20, 0));
}

// ---------------------------------------------------------------------------
// Build 10: shares of runs, never chances.

#[test]
fn results_are_worded_as_shares_of_runs_never_as_chances() {
    let (world, _) = people();
    let db = folder("words");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["person_send_now", "person_do_nothing"]);
    a.runs = runs(40, 40);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    for line in &shown.words {
        let lower = line.to_lowercase();
        for banned in ["chance", "probab", "likel", "odds"] {
            assert!(!lower.contains(banned), "{line}");
        }
    }
    for c in &shown.choices {
        let line = shown
            .words
            .iter()
            .find(|w| w.starts_with(&format!("{}:", c.choice)))
            .unwrap();
        assert!(line.contains("of runs"), "{line}");
    }
}

// ---------------------------------------------------------------------------
// Build 1 and Done when 4: the voice prompt, and the game master.

#[test]
fn a_voice_prompt_holds_only_what_its_entity_could_know() {
    use kernel::nouns::{EventId, ForecastId, SourceId};
    use memory::persona::Situation;
    use memory::{Claim, Episode, Line, Memory, Outcome};

    let world = voiced();
    let db = folder("knows");
    let memory = Memory::open(&db).unwrap();
    let line = |record: &str, at: &str, from: &str, text: &str| Line {
        record: EventId::new(record),
        source: SourceId::new("mail"),
        at: t(at),
        from: from.to_owned(),
        text: text.to_owned(),
    };
    // Records to Maya and to Tomas. No relation carries a message to Tomas to Maya.
    let lines = [
        line(
            "ev-01",
            "2026-03-02T09:00:00Z",
            "me",
            "Mark seen-by-maya: the cutover moved.",
        ),
        line(
            "ev-02",
            "2026-03-02T09:30:00Z",
            "maya",
            "Mark maya-wrote: fine by me.",
        ),
        line(
            "ev-03",
            "2026-03-02T10:00:00Z",
            "me",
            "Mark tomas-only: the budget for Q3.",
        ),
        line(
            "ev-04",
            "2026-03-03T11:00:00Z",
            "maya",
            "Mark maya-asked: when is the review?",
        ),
        line(
            "ev-06",
            "2026-03-03T12:00:00Z",
            "tomas",
            "Mark tomas-asked: can we talk?",
        ),
        line(
            "ev-14",
            "2026-03-09T10:00:00Z",
            "me",
            "Mark tomas-again: the vendor called.",
        ),
    ];
    // The records to Tomas are about Maya too: memory holds them as about both.
    for (i, l) in lines.iter().enumerate() {
        let about: &[&str] = if l.text.contains("tomas") {
            &["maya", "tomas"]
        } else {
            &["maya"]
        };
        memory
            .store_episode(
                &Episode {
                    id: format!("ep-{i}"),
                    thread: format!("thread-{i}"),
                    about: about.iter().map(|a| EntityId::new(*a)).collect(),
                    lines: vec![l.clone()],
                    importance: 0.5,
                },
                l.at,
            )
            .unwrap();
    }
    // Two beliefs about Maya: one from records that reached her, one from records that
    // reached only Tomas.
    let believe = |mark: &str, records: [&str; 3], at: &str| {
        let claim = Claim {
            about: EntityId::new("maya"),
            situation: format!("when a date moves ({mark})"),
            behaviour: format!("answers within the hour ({mark})"),
        };
        let at = t(at);
        let id = memory
            .propose(&claim, &[EventId::new(records[0])], at)
            .unwrap();
        for (j, r) in records.iter().enumerate() {
            let outcome = Outcome {
                forecast: ForecastId::new(format!("fc-{mark}-{r}")),
                row: format!("row-{mark}-{r}"),
                record: EventId::new(*r),
                thread: format!("t{j}"),
                at: lines.iter().find(|l| l.record.as_str() == *r).unwrap().at,
                observed: 1.0,
                stated: 0.6,
                situation: Vec::new(),
            };
            memory
                .step(&id, &outcome, Time(at.0 + 1 + j as i64))
                .unwrap();
        }
    };
    believe(
        "belief-from-maya",
        ["ev-01", "ev-02", "ev-04"],
        "2026-03-10T00:00:00Z",
    );
    believe(
        "belief-from-tomas",
        ["ev-03", "ev-06", "ev-14"],
        "2026-03-10T01:00:00Z",
    );
    // Both are active, and Maya's card as memory builds it holds both: the cut is ours.
    let persona = memory
        .persona(&Situation {
            person: EntityId::new("maya"),
            text: "the storage cutover date".into(),
            frame: as_of(),
            budget: 1_500,
            trust: BTreeMap::new(),
        })
        .unwrap();
    let card = format!("{:?}", persona.contents());
    assert!(
        card.contains("belief-from-maya") && card.contains("belief-from-tomas"),
        "{card}"
    );

    let model = Model::replying();
    let runner = Runner::new(&db, &world)
        .unwrap()
        .with_model(free(&db, &model));
    let mut a = ask(&["person_send_now"]);
    a.runs = runs(4, 4);
    runner.create("job", &a, now()).unwrap();
    finish(&runner, "job");

    let calls = model.calls();
    assert_eq!(calls.len(), 4, "one reply per run, Maya's");
    for c in &calls {
        let p = &c.prompt;
        assert!(p.contains("They are maya"), "{p}");
        for seen in ["seen-by-maya", "maya-wrote", "belief-from-maya"] {
            assert!(p.contains(seen), "{seen} reached Maya:\n{p}");
        }
        for unseen in [
            "tomas-only",
            "tomas-asked",
            "tomas-again",
            "belief-from-tomas",
        ] {
            assert!(!p.contains(unseen), "{unseen} never reached Maya:\n{p}");
        }
    }
}

#[test]
fn the_game_master_decides_what_an_action_changes_and_refuses_one_not_open() {
    let world = voiced();

    // A reply that names an open action: the game master puts it on the clock two hours
    // after the message, for Maya alone, with no fields.
    let db = folder("master");
    let model = Model::new(|_| Ok(say("Yes, today.", "people/replied")));
    let runner = Runner::new(&db, &world)
        .unwrap()
        .with_model(free(&db, &model));
    let mut a = ask(&["person_send_now"]);
    a.runs = runs(3, 3);
    runner.create("job", &a, now()).unwrap();
    finish(&runner, "job");
    for (_, run) in runner.runs("job").unwrap() {
        let replied: Vec<_> = run
            .events
            .iter()
            .filter(|e| e.kind == EventType::new("people/replied"))
            .collect();
        assert_eq!(replied.len(), 1);
        assert_eq!(replied[0].at, as_of().plus(Span(2 * 3_600)));
        assert_eq!(replied[0].entities, vec![EntityId::new("maya")]);
        assert!(replied[0].fields.is_empty());
    }

    // One that names an action not open to them is a failed call: nothing is repaired.
    let db = folder("master-refuses");
    let model = Model::new(|_| Ok(say("We decided.", "people/decided")));
    let runner = Runner::new(&db, &world)
        .unwrap()
        .with_model(free(&db, &model));
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    let c = &shown.choices[0];
    assert_eq!((c.done, c.failed), (0, 3));
    assert!(
        c.failed_because
            .iter()
            .all(|w| w.contains("not open to them"))
    );
    assert!(runner.runs("job").unwrap().is_empty());
}

#[test]
fn a_run_set_without_a_model_fails_its_voiced_runs_visibly() {
    let world = voiced();
    let db = folder("no-model");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["person_send_now"]);
    a.runs = runs(2, 2);
    runner.create("job", &a, now()).unwrap();
    let step = runner.step("job", now()).unwrap();
    let Step::Played(_, Played::Failed { why, again }) = step else {
        panic!("{step:?}");
    };
    assert!(why.contains("needs a model"), "{why}");
    assert!(again);
    let shown = finish(&runner, "job");
    assert_eq!(shown.runs.failed, 2);
}

#[test]
fn an_ask_that_does_not_fit_the_world_is_refused() {
    let (world, _) = people();
    let db = folder("refused");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["team_propose"]);
    assert!(
        runner.create("a", &a, now()).is_err(),
        "a team choice for a person"
    );
    a = ask(&["person_send_now"]);
    a.lead = Some(Lead {
        question: replies(),
        outcome: "maybe".into(),
    });
    assert!(runner.create("b", &a, now()).is_err());
    a = ask(&["person_send_now"]);
    a.runs = runs(40, 400);
    assert!(
        runner.create("c", &a, now()).is_err(),
        "never more than 200"
    );
}

#[test]
fn unanimous_replies_do_not_claim_certainty_or_stop_after_forty() {
    for chance in [1.0, 0.0] {
        let (mut world, _) = people();
        let def = world
            .schema
            .behaviours
            .values_mut()
            .find(|b| b.behaviour.as_str() == "people/reply_assumed-v1")
            .unwrap();
        def.params.insert("chance".into(), Value::Number(chance));
        let range = def.assumed.as_mut().unwrap();
        range.low = 0.99;
        range.high = 1.01; // Every generated reply fits inside two days.
        let db = folder("boundary");
        let runner = Runner::new(&db, &world).unwrap();
        let mut a = ask(&["person_send_now"]);
        a.runs = runs(40, 40);
        runner.create("forty", &a, now()).unwrap();
        let shown = finish(&runner, "forty");
        let lead = &shown.choices[0].lead;
        assert_eq!(lead.raw, chance);
        assert!(lead.high - lead.low > 0.05, "{lead:?}");
        a.runs = Runs::default();
        runner.create("adaptive", &a, now()).unwrap();
        let later = finish(&runner, "adaptive");
        assert!(later.runs.per_choice > 40);
        assert!(later.runs.stopped_early);
        let later = &later.choices[0].lead;
        assert!(later.low < later.high && later.high - later.low <= 0.05);
    }
}

#[test]
fn sensitivity_changes_only_the_saved_subject_operand() {
    use advisor::runs::{Plan, Variant};
    let (mut world, _) = people();
    let a = ask(&["person_send_now"]);
    let def = world
        .schema
        .behaviours
        .values_mut()
        .find(|b| b.behaviour.as_str() == "people/reply_assumed-v1")
        .unwrap();
    def.params
        .insert("delay".into(), Value::Text("estimate".into()));
    def.reads.push("estimate".into());
    let id = def.behaviour.clone();
    world
        .entities
        .get_mut(&a.subject)
        .unwrap()
        .stated
        .insert("estimate".into(), Value::Number(7.0));
    let plan = Plan::new(&world, &a, None, now()).unwrap();
    world
        .entities
        .get_mut(&a.subject)
        .unwrap()
        .stated
        .insert("estimate".into(), Value::Number(10.0));
    assert_eq!(plan.weakest.as_ref().unwrap().best, 7.0);
    for (variant, expected) in [
        (Variant::Base, 7.0),
        (Variant::WeakestLow, 0.25),
        (Variant::WeakestHigh, 24.0),
    ] {
        let w = plan.world(&world, variant);
        assert_eq!(
            w.entities[&a.subject].stated["estimate"],
            Value::Number(expected)
        );
        assert_eq!(
            w.schema.behaviours[&id].params["delay"],
            Value::Text("estimate".into())
        );
    }
}

#[test]
fn paired_people_tie_and_weighted_gap_use_the_same_streams() {
    let (world, _) = people();
    let db = folder("paired-people");
    record(&db, 30, 24, 0.7);
    let runner = Runner::new(&db, &world).unwrap();
    for (job, choices) in [
        (
            "tie",
            vec!["person_do_nothing", "person_send_now", "person_ask_them"],
        ),
        ("clear", vec!["person_do_nothing", "person_send_now"]),
    ] {
        let mut a = ask(&choices);
        a.weights = BTreeMap::from([
            ("people/replies_within-v1/yes".into(), 1.0),
            ("people/replies_within-v1/no".into(), 0.9),
        ]);
        runner.create(job, &a, now()).unwrap();
        let shown = finish(&runner, job);
        let value = serde_json::to_value(&shown).unwrap();
        let gap = &value["order"];
        assert_eq!(shown.runs.per_choice, 40, "{job} {gap}");
        assert_eq!(gap["pairs"], 40);
        assert_eq!(gap["leader"], "people/person_send_now");
        if job == "tie" {
            assert_eq!(gap["runner_up"], "people/person_ask_them");
            assert_eq!(gap["identical"], true);
            assert_eq!(gap["low"], 0.0);
            let explanation = advisor::situations::gate::sensitivity(&shown);
            assert!(explanation.contains("no clear lead"), "{explanation}");
            assert!(!shown.words.iter().any(|w| w.contains("lead holds")));
        } else {
            assert!(gap["low"].as_f64().unwrap() > 0.0);
            let expected = shown.choices[1].score - shown.choices[0].score;
            assert!((gap["estimate"].as_f64().unwrap() - expected).abs() < 1e-12);
        }
        assert!(shown.runs.stopped_early);
        assert_eq!(shown, runner.shown(job, now()).unwrap());
    }
}

#[test]
fn paired_delivery_compares_the_best_two_even_when_asked_last() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/delivery");
    let pack = kernel::schema::load_pack(&path, &[]).unwrap();
    let data = kernel::schema::fixtures::load_fixtures(&pack).unwrap();
    let db = Db::create(&scratch("paired-delivery")).unwrap();
    observe(&db, &data.events);
    let runner = Runner::new(&db, &data.world).unwrap();
    let mut a = ask(&[]);
    a.subject = EntityId::new("po-201");
    a.as_of = t("2026-12-03T09:00:00Z");
    a.choices = ["hold", "ask_supplier", "place_next_week", "place_now"]
        .map(|c| kernel::nouns::ChoiceTemplateId::new(format!("delivery/{c}")))
        .to_vec();
    a.seed = 5003;
    runner.create("delivery", &a, a.as_of).unwrap();
    assert_eq!(runner.work("delivery", || a.as_of).unwrap(), Step::Settled);
    let shown = runner.shown("delivery", a.as_of).unwrap();
    let value = serde_json::to_value(&shown).unwrap();
    let gap = &value["order"];
    assert_eq!(gap["estimate"], 0.225);
    assert_eq!(
        (gap["low"].as_f64(), gap["high"].as_f64()),
        (Some(0.075), Some(0.4))
    );
    assert_eq!(gap["leader"], "delivery/place_now");
    assert_eq!(gap["runner_up"], "delivery/place_next_week");
    assert_eq!(gap["pairs"], shown.runs.per_choice);
    assert!(gap["low"].as_f64().unwrap() > 0.);
    assert!(shown.runs.stopped_early);
    assert!(shown.words.iter().any(|line| line.contains("99%")));
}

#[test]
fn a_worker_with_a_stale_world_leaves_a_new_subjects_runs_available() {
    let (world, _) = people();
    let db = folder("stale-world");
    let mut request = ask(&["person_send_now"]);
    request.runs = runs(4, 4);
    let mut earlier = world.clone();
    earlier.entities.remove(&request.subject).unwrap();
    let stale = Runner::new(&db, &earlier).unwrap();
    let current = Runner::new(&db, &world).unwrap();
    current.create("fresh", &request, now()).unwrap();
    // A new comparison may be enqueued while the scheduler is loading packs.
    assert!(stale.work("fresh", now).is_err());
    let seeds = JobTable::new(&db).seeds("fresh").unwrap();
    assert!(
        seeds
            .iter()
            .all(|s| s.state == SeedState::Queued && s.tries == 0)
    );
    let result = finish(&current, "fresh");
    assert_eq!(result.choices[0].done, 4);
    assert_eq!(result.runs.failed, 0);
}

// ---------------------------------------------------------------------------
// #267: one stated chance alone shows as itself, not as a share of runs.

fn behaviour<'w>(
    world: &'w mut kernel::engine::World,
    id: &str,
) -> &'w mut kernel::schema::BehaviourDef {
    world
        .schema
        .behaviours
        .get_mut(&kernel::nouns::BehaviourId::new(id))
        .unwrap()
}

/// Sentences 1 and 3: an assumed 50% chance of a reply and no other input (the reply's
/// time is certain) shows 50% for every seed, labelled as your starting estimate, while
/// the runs alone come to other shares. Sentence 2: the range still shows.
#[test]
fn one_assumed_chance_alone_shows_as_itself_for_any_seed() {
    let (mut world, _) = people();
    let reply = behaviour(&mut world, "people/reply_assumed-v1");
    assert_eq!(reply.params["chance"], Value::Number(0.5));
    reply.assumed = Some(kernel::schema::AssumedRange {
        param: "delay".into(),
        low: 1.0,
        best: 1.0,
        high: 1.0,
        sure: 0.8,
    });
    let db = folder("stated-chance");
    let runner = Runner::new(&db, &world).unwrap();
    let mut counted = BTreeSet::new();
    for seed in 1..=8 {
        let mut a = ask(&["person_send_now", "person_do_nothing"]);
        a.runs = runs(40, 40);
        a.seed = seed;
        let job = format!("seed-{seed}");
        runner.create(&job, &a, now()).unwrap();
        let shown = finish(&runner, &job);
        let send = &shown.choices[0];
        assert_eq!((send.lead.raw, send.lead.share), (0.5, 0.5), "seed {seed}");
        let asked = send.questions.iter().find(|q| q.template == replies());
        assert_eq!(
            asked.unwrap().shares,
            BTreeMap::from([("no".to_owned(), 0.5), ("yes".to_owned(), 0.5)]),
            "what the ledger commits, seed {seed}"
        );
        assert!(
            send.lead.low < 0.5 && 0.5 < send.lead.high,
            "{:?}",
            send.lead
        );
        let from = send
            .lead
            .stated
            .as_ref()
            .expect("labelled as your estimate");
        assert_eq!((from.follows, from.inside), (0.5, 1.0));
        let line = shown
            .words
            .iter()
            .find(|w| w.starts_with("people/person_send_now:"))
            .unwrap();
        assert!(line.contains("your starting estimate"), "{line}");
        assert_eq!(shown.choices[1].lead.share, 0.0);
        // What the runs alone came to.
        let groups = &send.paths.groups;
        assert_eq!(groups.iter().map(|g| g.runs).sum::<u32>(), 40);
        let yes: f64 = groups.iter().map(|g| f64::from(g.runs) * g.lead).sum();
        counted.insert(yes.round() as u32);
    }
    assert!(
        counted.iter().any(|yes| *yes != 20),
        "the runs alone came to {counted:?} of 40"
    );
}

/// The reply time follows from the same stated range. Read off the 20 or so runs that got
/// a reply, it was 37 minutes for one seed and 8 hours for another, beside a best guess of
/// one hour. Worked out, it is the same for every seed, and near what you stated.
#[test]
fn the_time_to_a_reply_from_your_estimate_is_the_same_for_any_seed() {
    let (world, _) = people();
    let db = folder("stated-time");
    let runner = Runner::new(&db, &world).unwrap();
    let mut shown_times = BTreeSet::new();
    for seed in 1..=4 {
        let mut a = ask(&["person_send_now", "person_do_nothing"]);
        a.runs = runs(40, 40);
        a.seed = seed;
        let job = format!("seed-{seed}");
        runner.create(&job, &a, now()).unwrap();
        let shown = finish(&runner, &job);
        let time = |i: usize| {
            let asked = &shown.choices[i].questions;
            asked
                .iter()
                .find(|q| q.template.as_str() == "people/reply_after-v1")
        };
        let reply = time(0).unwrap();
        let spread = reply.spread.as_ref().unwrap();
        assert!(
            reply.stated && (0.9..=1.0).contains(&spread.median),
            "{reply:?}"
        );
        assert!(spread.low < 0.25 && spread.high > 24.0, "{spread:?}");
        // The runs behind it are still counted.
        let yes: f64 = shown.choices[0]
            .paths
            .groups
            .iter()
            .map(|g| f64::from(g.runs) * g.lead)
            .sum();
        assert_eq!(f64::from(spread.runs), yes.round());
        shown_times.insert(format!("{} {} {}", spread.low, spread.median, spread.high));
        // Nothing is sent, so no time is shown.
        assert!(time(1).is_none_or(|q| q.spread.is_none() && !q.stated));
    }
    assert_eq!(shown_times.len(), 1, "{shown_times:?}");
}

/// Sentence 2: a fitted reply keeps the share of runs as its figure.
#[test]
fn a_fitted_reply_still_shows_its_share_of_runs() {
    let (mut world, _) = people();
    behaviour(&mut world, "people/reply_assumed-v1").active = false;
    behaviour(&mut world, "people/reply_timing-v1").active = true;
    let db = folder("fitted-share");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["person_send_now"]);
    a.runs = runs(40, 40);
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    let send = &shown.choices[0];
    assert!(send.lead.stated.is_none(), "{:?}", send.lead);
    let yes: f64 = send
        .paths
        .groups
        .iter()
        .map(|g| f64::from(g.runs) * g.lead)
        .sum();
    assert!(
        (send.lead.raw - yes / 40.0).abs() < 1e-12,
        "{:?}",
        send.lead
    );
}

/// Each figure worked out from what you stated is what the engine's own runs of that
/// choice come to: which choices and questions qualify, when the trigger lands, the
/// question's window, and the outcome its event settles. Replies are slow here, so the
/// window cuts some off, and the team rarely decides, so its drawn chance is held at 0.
#[test]
fn a_worked_out_figure_is_what_the_runs_come_to() {
    use advisor::runs::{Plan, Variant};
    use kernel::api::Observer;
    use kernel::questions::Reading;
    const RUNS: u64 = 4_000;
    let (mut world, events) = people();
    behaviour(&mut world, "people/reply_assumed-v1")
        .params
        .insert("delay".into(), Value::Number(24.0));
    behaviour(&mut world, "people/team_decides-v1")
        .params
        .insert("chance".into(), Value::Number(0.2));
    let history = engine::history(&events, as_of(), now());
    let forms = forms::all();
    let mut checked = Vec::new();
    for (subject, choices) in [
        (
            "maya",
            ["person_send_now", "person_ask_them", "person_do_nothing"],
        ),
        (
            "storage",
            ["team_propose", "team_ask_them", "team_do_nothing"],
        ),
    ] {
        let mut a = ask(&choices);
        a.subject = EntityId::new(subject);
        let plan = Plan::new(&world, &a, None, now()).unwrap();
        let played = plan.world(&world, Variant::Base);
        for (i, choice) in plan.choices.iter().enumerate() {
            let ranked = plan.ranked(i);
            let question = plan.questions[i]
                .iter()
                .find(|q| q.template == *ranked)
                .unwrap();
            let stated = plan
                .stated(i, ranked)
                .unwrap_or_else(|| panic!("{} on {ranked} is worked out", choice.template));
            let observer = question.predicate_observer().unwrap();
            let timed = plan.questions[i]
                .iter()
                .find(|q| matches!(q.answer, kernel::questions::AnswerShape::Number { .. }));
            let mut times = Vec::new();
            let hits = (0..RUNS)
                .filter(|run| {
                    let r =
                        engine::simulate_run(&played, &forms, &history, &plan.frame, choice, *run)
                            .unwrap();
                    let log = r.log(&history, &plan.frame);
                    let time = timed.map(|q| q.predicate_observer().unwrap().read(&log));
                    if let Some(Reading::Value { value, .. }) = time {
                        times.push(value.as_number().unwrap());
                    }
                    matches!(
                        observer.read(&log),
                        Reading::Value { value: Value::Text(t), .. } if t == stated.hit
                    )
                })
                .count();
            // How long it takes, for the choices that send something to a person.
            let worked = timed.and_then(|q| plan.stated_time(i, &q.template));
            assert_eq!(worked.is_some(), !times.is_empty(), "{}", choice.template);
            if let Some(t) = worked {
                for (share, time) in [(0.1, t.low), (0.5, t.median), (0.9, t.high)] {
                    let below = times.iter().filter(|x| **x <= time).count() as f64;
                    let drawn = below / times.len() as f64;
                    assert!(
                        (drawn - share).abs() < 0.04,
                        "{share} within {time}: {drawn}"
                    );
                }
            }
            let worked = stated.share(&stated.hit);
            let share = hits as f64 / RUNS as f64;
            let error = (worked * (1.0 - worked) / RUNS as f64).sqrt();
            assert!(
                (share - worked).abs() <= 4.0 * error + 1e-9,
                "{}: worked out {worked}, the runs {share}",
                choice.template
            );
            checked.push((choice.template.to_string(), worked > 0.0));
        }
    }
    // Every choice that sends something has a figure above none, and every other none.
    assert_eq!(
        checked.iter().filter(|(_, some)| *some).count(),
        3,
        "{checked:?}"
    );
}

/// Eight messages to Maya on eight days, `answered` of them within three minutes, and her
/// source read up to `read_to`.
fn wrote_to_maya(db: &Db, name: &str, from: &str, answered: usize, read_to: Time) {
    let maya = vec![EntityId::new("maya")];
    let maya_at = |more: &str| format!(r#"{{"to":["maya@example.invalid"{more}],"cc":[]}}"#);
    let alone = maya_at("");
    // The message as its source gave it, and what the app read in it, which names only the
    // message.
    let read = |kind: &str, n: usize, at: Time, to: &str| {
        let event = |kind: &str, entities, fields: &[(&str, &str)]| {
            let fields = fields.iter();
            let fields = fields.map(|(k, v)| ((*k).to_owned(), Value::Text((*v).into())));
            let mut e = Event::draft(kind, at, entities, fields.collect());
            e.id = EventId::new(format!("{name}-{kind}-{n}"));
            e.recorded_at = now();
            e
        };
        let via = r#"[{"source":"mail","native_id":"x"}]"#;
        let mut mail = event("message", vec![], &[("seen_via", via), ("recipients", to)]);
        mail.id = EventId::new(format!("{name}-{kind}-{n}-mail"));
        let of = [("source", APP_READING), ("record", mail.id.as_str())];
        let reading = event(kind, maya.clone(), &of);
        [Row::Event(mail), Row::Event(reading)]
    };
    let sent = |n: usize| t(from).plus(Span(n as i64 * 86_400));
    let rows: Vec<Row> = (0..8)
        .map(|n| read("people/message", n, sent(n), &alone))
        .chain((0..answered).map(|n| read("people/replied", n, sent(n).plus(Span(180)), &alone)))
        // What went to her and a list asks nothing of her, and silence on it says nothing.
        .chain((8..11).map(|n| {
            let list = maya_at(r#","crew@example.invalid""#);
            read(
                "people/message",
                n,
                sent(0).plus(Span(3_600 * n as i64)),
                &list,
            )
        }))
        .flatten()
        .collect();
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: name.into(),
        watermark: read_to,
    };
    db.append(LogId::Observed, now(), &rows, Some(&cursor))
        .unwrap();
}

/// The pack states even odds within an hour until your own record says something. Maya has
/// answered nine of ten in minutes: that is what the comparison plays, shows and saves.
#[test]
fn someone_who_answers_you_is_compared_on_their_own_record() {
    let (world, _) = people();
    let db = folder("own-answers");
    // Two more are in the pack's fortnight, both answered.
    wrote_to_maya(&db, "feb", "2026-02-16T09:00:00Z", 7, as_of());
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["person_send_now", "person_do_nothing"]);
    a.runs = runs(40, 40);
    let plan = runner.create("before", &a, now()).unwrap();
    let theirs = plan.answers.as_ref().expect("her record is in the plan");
    assert_eq!((theirs.asks, theirs.replies), (10, 9));

    let shown = finish(&runner, "before");
    let send = &shown.choices[0];
    let expected = (9.0 + 3.0 * 0.5) / 13.0;
    assert!((send.lead.raw - expected).abs() < 0.005, "{:?}", send.lead);
    let from = send.lead.stated.as_ref().and_then(|s| s.counted);
    let nine_of_ten = Counted {
        asks: 10,
        replies: 9,
        timed: true,
    };
    assert_eq!(from, Some(nine_of_ten));
    let line = &shown.words;
    let line = line
        .iter()
        .find(|w| w.starts_with("people/person_send_now:"));
    let line = line.unwrap();
    assert!(
        line.contains("the 10 messages you sent only to them"),
        "{line}"
    );
    assert!(!line.contains("estimate"), "{line}");
    // The runs themselves play it too: at even odds, 40 of them would come to about 20.
    let groups = &send.paths.groups;
    let yes: f64 = groups.iter().map(|g| f64::from(g.runs) * g.lead).sum();
    assert!(yes >= 27.0, "{yes} of 40 runs");
    let after = QuestionTemplateId::new("people/reply_after-v1");
    let time = send.questions.iter().find(|q| q.template == after).unwrap();
    let median = time.spread.as_ref().unwrap().median;
    assert!(
        median < 0.2,
        "minutes, not the hour the pack states: {median}"
    );
    // Sending nothing still gets no reply.
    assert_eq!(shown.choices[1].lead.raw, 0.0);

    // Eight she never answered are read later. A saved comparison stays as it was. A new
    // one counts them.
    wrote_to_maya(&db, "jan", "2026-01-12T09:00:00Z", 0, as_of());
    let again = Runner::new(&db, &world).unwrap();
    assert_eq!(again.shown("before", now()).unwrap(), shown);
    let plan = again.create("after", &a, now()).unwrap();
    let theirs = plan.answers.unwrap();
    assert_eq!((theirs.asks, theirs.replies), (18, 9));

    // Asked about someone you hardly wrote to, the pack's figures stand, and say so.
    a.subject = EntityId::new("tomas");
    assert_eq!(again.create("tomas", &a, now()).unwrap().answers, None);
}
