//! Rounds: what came back after each move by the next round, and each next move played
//! from there on the same runs, on the people pack's invented world. Information only.
//!
//! The pack's assumed reply: half of what you send Maya is answered, about an hour later.
//! Its question asks whether she replies within two days, so the next round is a day in.

mod support;

use advisor::runs::{Response, Rounds, Runner, Runs, Shown, Step};
use kernel::api::{LogId, Store};
use kernel::nouns::Span;
use support::*;

const REPLIED: &str = "maya people/replied";

fn finish(runner: &Runner, job: &str) -> Shown {
    assert_eq!(runner.work(job, now).unwrap(), Step::Settled);
    runner.shown(job, now()).unwrap()
}

fn played(name: &str, choices: &[&str]) -> (std::sync::Arc<store::Db>, Rounds, Shown) {
    let (world, _) = people();
    let db = folder(name);
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(choices);
    a.runs = Runs { first: 40, max: 40 };
    runner.create("job", &a, now()).unwrap();
    let shown = finish(&runner, "job");
    let rounds = runner.rounds("job").unwrap();
    (db, rounds, shown)
}

fn response<'r>(rounds: &'r Rounds, choice: usize, step: Option<&str>) -> &'r Response {
    rounds.moves[choice]
        .responses
        .iter()
        .find(|r| r.step.as_deref() == step)
        .unwrap_or_else(|| panic!("no response {step:?}: {:#?}", rounds.moves[choice]))
}

#[test]
fn what_came_back_by_the_next_round_and_what_a_next_move_did_on_the_same_runs() {
    let (_, rounds, shown) = played("rounds", &["person_send_now", "person_do_nothing"]);
    let send = &rounds.moves[0];
    assert_eq!(send.choice.as_str(), "people/person_send_now");
    assert_eq!(
        send.next_at,
        as_of().plus(Span(86_400)),
        "halfway to the two days"
    );
    assert_eq!(send.runs, shown.choices[0].done);
    assert_eq!(
        send.responses.iter().map(|r| r.runs).sum::<u32>() + send.other,
        send.runs
    );

    // Round 2: she replied, or nothing has come back yet. The paths agree on how many.
    let replied = response(&rounds, 0, Some(REPLIED));
    let silent = response(&rounds, 0, None);
    let path_replies: u32 = shown.choices[0]
        .paths
        .groups
        .iter()
        .filter(|g| g.steps.iter().any(|s| s == REPLIED))
        .map(|g| g.runs)
        .sum();
    assert!(silent.runs > 0, "{send:#?}");
    assert_eq!(replied.wait, 1.0, "a reply within two days is the goal");
    assert!(replied.next.is_empty(), "nothing to follow a goal reached");
    // A reply that comes after the next round is in the silent runs' share if you wait.
    let late = (silent.wait * f64::from(silent.runs)).round() as u32;
    assert_eq!(replied.runs + late, path_replies, "{silent:?}");

    // Round 3: sending again a day in brings more of the silent runs to a reply, not all.
    assert_eq!(silent.next.len(), 1, "do nothing puts nothing on the clock");
    let again = &silent.next[0];
    assert_eq!(again.choice.as_str(), "people/person_send_now");
    assert_eq!((again.runs, again.failed), (silent.runs, 0));
    assert!(
        silent.wait < again.reached && again.reached < 1.0,
        "{again:?} {silent:?}"
    );

    // Doing nothing: nothing comes back, and a message a day in is the next move.
    let idle = &rounds.moves[1];
    assert_eq!(idle.responses.len(), 1, "{idle:#?}");
    let nothing = response(&rounds, 1, None);
    assert_eq!((nothing.runs, nothing.wait), (idle.runs, 0.0));
    assert!(nothing.next[0].reached > 0.0, "{nothing:?}");

    // Who is involved: Maya, who replied in every run she replied in, early or late.
    assert_eq!(rounds.players[0].entity.as_str(), "maya");
    assert_eq!(rounds.players[0].did[0].event.as_str(), "people/replied");
    assert_eq!(rounds.players[0].did[0].runs, path_replies);
    assert_eq!(rounds.unplayed, None);
}

#[test]
fn rounds_change_no_share_and_keep_nothing() {
    let (world, _) = people();
    let db = folder("rounds-keep-nothing");
    let runner = Runner::new(&db, &world).unwrap();
    let mut a = ask(&["person_send_now", "person_ask_them"]);
    a.runs = Runs { first: 40, max: 40 };
    runner.create("job", &a, now()).unwrap();
    let before = finish(&runner, "job");
    let read = |log| {
        db.read(
            log,
            &kernel::api::Cut {
                recorded_at: kernel::nouns::Time::LATEST,
            },
        )
        .unwrap()
        .rows
        .len()
    };
    let logs = [LogId::Observed, LogId::Proposed, LogId::Simulated].map(read);
    let kept = runner.runs("job").unwrap();
    let first = runner.rounds("job").unwrap();
    assert_eq!(
        first,
        runner.rounds("job").unwrap(),
        "the same runs, the same rounds"
    );
    assert_eq!(before, runner.shown("job", now()).unwrap());
    assert_eq!(kept, runner.runs("job").unwrap());
    assert_eq!(
        logs,
        [LogId::Observed, LogId::Proposed, LogId::Simulated].map(read)
    );
}

#[test]
fn a_comparison_still_playing_has_no_rounds_yet() {
    let (world, _) = people();
    let db = folder("rounds-not-yet");
    let runner = Runner::new(&db, &world).unwrap();
    runner
        .create("job", &ask(&["person_send_now"]), now())
        .unwrap();
    let why = runner.rounds("job").unwrap_err().to_string();
    assert!(why.contains("once the comparison's runs are done"), "{why}");
}

#[test]
fn a_voice_in_the_runs_plays_no_next_move_and_calls_no_model() {
    let world = voiced();
    let db = folder("rounds-voiced");
    let model = Model::replying();
    let runner = Runner::new(&db, &world)
        .unwrap()
        .with_model(free(&db, &model));
    let mut a = ask(&["person_send_now"]);
    a.runs = Runs { first: 12, max: 12 };
    runner.create("job", &a, now()).unwrap();
    finish(&runner, "job");
    let calls = model.count();
    let rounds = runner.rounds("job").unwrap();
    assert_eq!(model.count(), calls, "no model call for the rounds");
    let why = rounds.unplayed.expect("says why no next move was played");
    assert!(why.contains("language model"), "{why}");
    assert!(rounds.moves[0].responses.iter().all(|r| r.next.is_empty()));
    assert!(
        rounds.moves[0]
            .responses
            .iter()
            .map(|r| r.runs)
            .sum::<u32>()
            > 0
    );
}
