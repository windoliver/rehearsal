//! A follow-up: your second move in one run, put on the clock when the run reaches its
//! time. Before then the run is the one without it, draw for draw, so a follow-up is
//! compared with waiting on the same runs.
//!
//! The toy pump fills 8 times in 10, 1 to 8 hours after a request. Its seeded run asks
//! it to run once at 13:00, with a horizon at 01:00 the next day.

mod support;

use kernel::engine::{FollowUp, Run, simulate_run, simulate_run_then};
use kernel::nouns::{Choice, ChoiceTemplateId, EntityId, Event, Span};
use kernel::schema::fixtures::Fixtures;
use support::{toy, toy_forms};

fn fixtures() -> Fixtures {
    toy().1
}

fn choice(fx: &Fixtures, template: &str) -> Choice {
    let id = ChoiceTemplateId::new(template);
    Choice {
        change: fx.world.schema.choices[&id].change.clone(),
        template: id,
        subject: EntityId::new("pump-1"),
    }
}

fn base(fx: &Fixtures, run: u64) -> Run {
    let frame = &fx.run.as_ref().unwrap().frame;
    simulate_run(
        &fx.world,
        &toy_forms(),
        &fx.events,
        frame,
        &choice(fx, "_toy/request_fill"),
        run,
    )
    .unwrap()
}

fn then(fx: &Fixtures, run: u64, follow: &str, hours: i64) -> Result<Run, String> {
    let frame = &fx.run.as_ref().unwrap().frame;
    simulate_run_then(
        &fx.world,
        &toy_forms(),
        &fx.events,
        frame,
        &choice(fx, "_toy/request_fill"),
        run,
        &FollowUp {
            at: frame.as_of.plus(Span(hours * 3600)),
            choice: choice(fx, follow),
        },
    )
    .map_err(|e| e.to_string())
}

fn before(run: &Run, at: kernel::nouns::Time) -> Vec<&Event> {
    run.events.iter().filter(|e| e.at < at).collect()
}

#[test]
fn a_follow_up_changes_nothing_before_its_time() {
    let fx = fixtures();
    let at = fx.run.as_ref().unwrap().frame.as_of.plus(Span(4 * 3600));
    let mut differs_after = 0;
    for run in 0..40 {
        let without = base(&fx, run);
        let with = then(&fx, run, "_toy/request_fill", 4).unwrap();
        assert_eq!(before(&without, at), before(&with, at), "run {run}");
        if without.events != with.events {
            differs_after += 1;
        }
    }
    assert!(differs_after > 0, "the follow-up changed no run at all");
}

#[test]
fn a_follow_up_is_on_the_clock_at_its_time_for_its_subject() {
    let fx = fixtures();
    let at = fx.run.as_ref().unwrap().frame.as_of.plus(Span(4 * 3600));
    for run in 0..12 {
        let with = then(&fx, run, "_toy/request_fill", 4).unwrap();
        let asked: Vec<&Event> = with
            .events
            .iter()
            .filter(|e| e.kind.as_str() == "_toy/fill_request" && e.at == at)
            .collect();
        assert_eq!(asked.len(), 1, "run {run}: {:?}", with.events);
        assert_eq!(asked[0].entities, vec![EntityId::new("pump-1")]);
    }
}

#[test]
fn waiting_as_a_follow_up_is_the_run_itself() {
    let fx = fixtures();
    for run in 0..12 {
        assert_eq!(base(&fx, run), then(&fx, run, "_toy/wait", 4).unwrap());
    }
}

#[test]
fn a_follow_up_that_sets_an_input_or_falls_outside_the_run_is_refused() {
    let fx = fixtures();
    let set = then(&fx, 0, "_toy/boost", 4).unwrap_err();
    assert!(set.contains("sets an input"), "{set}");
    let early = then(&fx, 0, "_toy/request_fill", -1).unwrap_err();
    assert!(early.contains("before the run starts"), "{early}");
    let late = then(&fx, 0, "_toy/request_fill", 13).unwrap_err();
    assert!(late.contains("after the horizon"), "{late}");
}
