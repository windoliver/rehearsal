//! Futures (issue 258) on a real data folder and the real advisor: Tomas's unanswered ask
//! from the people pack's invented world, compared, then played again under futures.
//!
//! In the world these tests play, a message and a question are answered by two rules of
//! their own: a message always, a question never. So sending the message now leads, and a
//! future that turns the two rates around makes asking lead instead. Every name, number
//! and text here is invented. No test calls a model.

mod situation_support;
mod support;

use std::fs;

use advisor::futures::{self, Draft, Future, Says};
use advisor::runs::Runner;
use advisor::situations::{Advisor, Error};
use kernel::engine::World;
use kernel::nouns::{BehaviourId, ChoiceTemplateId, EventType, KindId, Value};
use kernel::schema::load_pack;
use serde_json::json;
use situation_support::*;
use support::scratch;

const SEND_NOW: &str = "people/person_send_now";
const ASK_THEM: &str = "people/person_ask_them";
const MESSAGE: &str = "people/reply_assumed-v1";
const QUESTION: &str = "people/reply_to_question-v1";
const UNANSWERED: &str = "people/unanswered_ask-v1";

fn person() -> KindId {
    KindId::new("people/person")
}

/// The people world with a reply rule for a question of its own: a message is answered
/// every time, a question never. Both can be set by a choice.
fn two_rules() -> World {
    let mut world = world();
    let message = BehaviourId::new(MESSAGE);
    let mut question = world.schema.behaviours[&message].clone();
    let def = world.schema.behaviours.get_mut(&message).unwrap();
    def.on = vec![EventType::new("people/message")];
    def.params.insert("chance".into(), Value::Number(1.0));
    question.behaviour = BehaviourId::new(QUESTION);
    question.on = vec![EventType::new("people/question")];
    question.params.insert("chance".into(), Value::Number(0.0));
    world
        .schema
        .behaviours
        .insert(question.behaviour.clone(), question);
    world
}

fn future(id: &str, about: &str, changes: serde_json::Value) -> Future {
    serde_json::from_value(json!({
        "future": id, "for": "people/person", "about": about, "changes": changes,
    }))
    .unwrap()
}

/// Questions are answered every time, and messages never.
fn turned_around() -> Future {
    future(
        "test/turned_around",
        "Tomas reads questions and leaves messages",
        json!([
            {"set": {"behaviour": MESSAGE, "input": "chance", "value": 0.0}},
            {"set": {"behaviour": QUESTION, "input": "chance", "value": 1.0}},
        ]),
    )
}

/// Questions are answered half the time: a message still always is.
fn some_questions() -> Future {
    future(
        "test/some_questions",
        "Tomas answers some questions",
        json!([{"set": {"behaviour": QUESTION, "input": "chance", "value": 0.5}}]),
    )
}

/// Tomas's situation, raised and its choices played, in a new folder.
fn compared(name: &str, world: &World) -> (store::Db, String) {
    let db = fresh(name);
    let id = {
        let advisor = Advisor::new(&db, world, templates())
            .unwrap()
            .with_runs(runs());
        advisor.pass(raised()).unwrap();
        advisor.simulate(raised()).unwrap();
        let passed = advisor.pass(raised()).unwrap();
        assert_eq!(passed.shown.len(), 1, "{passed:?}");
        passed.shown[0].clone()
    };
    (db, id)
}

fn play(db: &store::Db, world: &World, jobs: &[String]) {
    let runner = Runner::new(db, world).unwrap();
    for job in jobs {
        runner.work(job, raised).unwrap();
    }
}

/// Every run set in the folder.
fn job_count(db: &store::Db) -> usize {
    db.read_sql(|c| {
        c.query_row("SELECT count(*) FROM advisor_run_sets", [], |r| {
            r.get::<_, i64>(0)
        })
    })
    .unwrap() as usize
}

// ---------------------------------------------------------------------------
// Sentence 2: the same choices under each future, one row each.

#[test]
fn a_future_that_sets_an_input_where_another_choice_leads_shows_the_lead_changes() {
    let world = two_rules();
    let (db, id) = compared("future-changes", &world);
    let advisor = Advisor::new(&db, &world, templates())
        .unwrap()
        .with_runs(runs());
    let s = advisor.situation(&id).unwrap();
    let base = Runner::new(&db, &world)
        .unwrap()
        .shown(s.job.as_ref().unwrap(), raised())
        .unwrap();
    assert_eq!(
        base.leader,
        Some(ChoiceTemplateId::new(SEND_NOW)),
        "{base:#?}"
    );

    let named = [turned_around(), some_questions()];
    let (s, made) = advisor.run_futures(&id, &named, raised()).unwrap();
    assert_eq!(made.len(), 2, "one run set per future");
    play(&db, &world, &made);

    let rows = advisor.future_rows(&s, raised()).unwrap();
    assert_eq!(rows.len(), 2, "{rows:#?}");
    assert_eq!(rows[0].future.future, "test/turned_around");
    assert_eq!(
        rows[0].says,
        Says::Changes {
            from: Some(ChoiceTemplateId::new(SEND_NOW)),
            to: ChoiceTemplateId::new(ASK_THEM),
        },
        "{rows:#?}"
    );
    assert_eq!(
        rows[1].says,
        Says::Holds {
            leader: ChoiceTemplateId::new(SEND_NOW)
        },
        "{rows:#?}"
    );
    // The same choices, in the order the comparison asked them.
    let asked: Vec<_> = base.choices.iter().map(|c| c.choice.clone()).collect();
    for row in &rows {
        let shown: Vec<_> = row.shares.iter().map(|(c, _)| c.clone()).collect();
        assert_eq!(shown, asked);
    }
    let share = |row: usize, choice: &str| {
        rows[row]
            .shares
            .iter()
            .find(|(c, _)| c.as_str() == choice)
            .unwrap()
            .1
    };
    assert!(share(0, ASK_THEM) > share(0, SEND_NOW), "{rows:#?}");

    // The comparison itself is as it was: the same leader and the same verdict.
    let after = advisor.situation(&id).unwrap();
    assert_eq!(after.job, s.job);
    assert_eq!(after.verdict, s.verdict);
}

#[test]
fn each_future_plays_the_comparisons_runs_and_no_sensitivity_runs_of_its_own() {
    let world = two_rules();
    let (db, id) = compared("future-budget", &world);
    let advisor = Advisor::new(&db, &world, templates())
        .unwrap()
        .with_runs(runs());
    let runner = Runner::new(&db, &world).unwrap();
    let s = advisor.situation(&id).unwrap();
    let base = runner.shown(s.job.as_ref().unwrap(), raised()).unwrap();
    assert!(
        base.sensitivity.weakest.is_some(),
        "the comparison has sensitivity runs"
    );

    let (s, made) = advisor
        .run_futures(&id, &[some_questions()], raised())
        .unwrap();
    play(&db, &world, &made);
    let rows = advisor.future_rows(&s, raised()).unwrap();
    let choices = base.choices.len() as u32;
    assert_eq!(rows[0].state, "done");
    assert_eq!(rows[0].asked, choices * base.runs.per_choice, "{rows:#?}");
    let under = runner.plan(&made[0]).unwrap();
    let plan = runner.plan(s.job.as_ref().unwrap()).unwrap();
    assert_eq!(
        (under.frame.seed, under.frame.as_of, under.ask.runs),
        (plan.frame.seed, plan.frame.as_of, plan.ask.runs),
        "the same frame and run counts"
    );

    // Asked again, a future already played beside this comparison is not played again.
    let jobs = job_count(&db);
    let (_, again) = advisor
        .run_futures(&id, &[some_questions()], raised())
        .unwrap();
    assert!(again.is_empty());
    assert_eq!(job_count(&db), jobs);
}

#[test]
fn a_future_is_played_only_when_asked() {
    let world = two_rules();
    let db = fresh("future-unasked");
    // Named before the decision is raised, its comparison played and shown.
    futures::name(
        &db,
        &world.schema,
        &templates(),
        &[],
        draft(&some_questions()),
        raised(),
    )
    .unwrap();
    let advisor = Advisor::new(&db, &world, templates())
        .unwrap()
        .with_runs(runs());
    advisor.pass(raised()).unwrap();
    advisor.simulate(raised()).unwrap();
    let passed = advisor.pass(raised()).unwrap();
    let s = advisor.situation(&passed.shown[0]).unwrap();
    assert!(s.job.is_some(), "the comparison itself is played");
    assert!(s.futures.is_empty());
    assert!(advisor.future_rows(&s, raised()).unwrap().is_empty());
    assert_eq!(job_count(&db), 1, "only the comparison's own run set");
}

// ---------------------------------------------------------------------------
// Sentences 1 and 5: up to three per kind, of changes the pack already allows.

fn draft(f: &Future) -> Draft {
    Draft {
        for_kind: f.for_kind.clone(),
        about: f.about.clone(),
        changes: f.changes.clone(),
        sign: f.sign.clone(),
    }
}

fn refused(r: Result<Future, Error>) -> String {
    match r {
        Err(Error::Invalid(why) | Error::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn a_future_naming_a_change_the_pack_does_not_allow_is_refused_with_the_reason() {
    let world = two_rules();
    let db = fresh("future-refused");
    let name =
        |f: Future| futures::name(&db, &world.schema, &templates(), &[], draft(&f), raised());

    // The reply rule lets a choice set its chance, not its delay.
    let why = refused(name(future(
        "x",
        "Tomas takes a week to answer",
        json!([{"set": {"behaviour": MESSAGE, "input": "delay", "value": 168}}]),
    )));
    assert!(
        why.contains("`delay`") && why.contains("does not declare settable"),
        "{why}"
    );
    let why = refused(name(future(
        "x",
        "Tomas goes on leave",
        json!([{"inject": {"event": "people/on_leave", "after": "1d"}}]),
    )));
    assert!(
        why.contains("people/on_leave, which is not declared"),
        "{why}"
    );
    let why = refused(name(future(
        "x",
        "A team replies",
        json!([{"set": {"behaviour": "people/team_replies-v1", "input": "chance", "value": 0.5}}]),
    )));
    assert!(why.contains("belongs to people/team"), "{why}");
    let mut signed = some_questions();
    signed.sign = Some("work/date_at_risk-v1".into());
    let why = refused(name(signed));
    assert!(why.contains("early sign work/date_at_risk-v1"), "{why}");
    assert!(
        futures::yours(&db).unwrap().is_empty(),
        "nothing refused is kept"
    );

    // One the pack allows, with an early sign about its kind, is kept under a name of
    // its own.
    let mut signed = some_questions();
    signed.sign = Some(UNANSWERED.into());
    let kept = name(signed).unwrap();
    assert_eq!(kept.future, "yours/1");
    assert_eq!(kept.sign.as_deref(), Some(UNANSWERED));
    assert_eq!(futures::yours(&db).unwrap(), vec![kept]);
}

#[test]
fn a_kind_has_at_most_three_futures_the_packs_and_yours_together() {
    let world = two_rules();
    let db = fresh("future-three");
    let pack = [some_questions(), turned_around()];
    let name = |about: &str| {
        let mut f = some_questions();
        f.about = about.into();
        futures::name(&db, &world.schema, &templates(), &pack, draft(&f), raised())
    };
    let third = name("Tomas answers on Fridays").unwrap();
    let why = refused(name("Tomas answers on Mondays"));
    assert!(why.contains("already has 3 futures"), "{why}");

    // Removing one of yours makes room, and a new one gets a name of its own.
    futures::remove(&db, &third.future, raised()).unwrap();
    assert_eq!(name("Tomas answers on Mondays").unwrap().future, "yours/2");
    let why = match futures::remove(&db, "test/turned_around", raised()) {
        Err(Error::Invalid(why)) => why,
        other => panic!("{other:?}"),
    };
    assert!(why.contains("not a future of yours"), "{why}");
}

#[test]
fn a_pack_names_its_futures_in_a_folder_and_one_it_does_not_allow_is_left_out() {
    let dir = scratch("future-pack").join("people");
    copy(&pack_dir(), &dir);
    fs::create_dir_all(dir.join("futures")).unwrap();
    let write = |file: &str, text: &str| fs::write(dir.join("futures").join(file), text).unwrap();
    write(
        "away.yaml",
        "future: people/away\nfor: people/person\nabout: They are away for a week\n\
         changes:\n  - set: {behaviour: people/reply_assumed-v1, input: chance, value: 0.1}\n\
         sign: people/unanswered_ask-v1\n",
    );
    write(
        "slow.yaml",
        "future: people/slow\nfor: people/person\nabout: They answer a day late\n\
         changes:\n  - set: {behaviour: people/reply_assumed-v1, input: delay, value: 24}\n",
    );
    write(
        "nudged.yaml",
        "future: people/nudged\nfor: people/person\nabout: Someone else asks them too\n\
         changes:\n  - inject: {event: people/question, after: 1d}\n",
    );
    let pack = load_pack(&dir, &[]).expect("the people pack still loads");
    let (found, problems) = futures::load(&[pack], &templates());
    let names: Vec<&str> = found.iter().map(|f| f.future.as_str()).collect();
    assert_eq!(names, ["people/away", "people/nudged"], "{problems:?}");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].starts_with("people/futures/slow.yaml")
            && problems[0].contains("does not declare settable"),
        "{problems:?}"
    );
    let signs = futures::signs(&found, UNANSWERED, &person());
    assert_eq!(signs.len(), 1);
    assert_eq!(signs[0].future, "people/away");
    assert!(futures::signs(&found, UNANSWERED, &KindId::new("people/team")).is_empty());
}

#[test]
fn a_future_the_pack_no_longer_allows_is_refused_before_any_run_set_is_made() {
    let world = two_rules();
    let (db, id) = compared("future-stale", &world);
    let advisor = Advisor::new(&db, &world, templates())
        .unwrap()
        .with_runs(runs());
    let stale = future(
        "test/stale",
        "Tomas takes a week",
        json!([{"set": {"behaviour": MESSAGE, "input": "delay", "value": 168}}]),
    );
    let jobs = job_count(&db);
    let why = match advisor.run_futures(&id, &[some_questions(), stale], raised()) {
        Err(Error::Invalid(why)) => why,
        other => panic!("{other:?}"),
    };
    assert!(why.contains("does not declare settable"), "{why}");
    assert_eq!(job_count(&db), jobs, "no run set is made");
    assert!(advisor.situation(&id).unwrap().futures.is_empty());
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}
