//! The jobs (Build 15): refit, calibration and the weekly proposal are registered on the
//! scheduler, beside a job that revises every 30 minutes; run by the scheduler on a real
//! data folder, each does its work.

mod support;

use std::collections::BTreeMap;
use std::path::Path;

use kernel::ledger::Forecast;
use kernel::nouns::{QuestionTemplateId, Time, Value};
use kernel::questions::Distribution;
use kernel::schema::{Grounding, Schema};
use learn::Learn;
use learn::job::{Packs, Wire, rerun_revise_paused_on_packs};
use learn::proposal::{Change, PromptReplay, PromptSet, Proposed, Proposer, Trace};
use schedule::{Jobs, PAUSE_AFTER, RETRY_AFTER, Ran, Scheduler, Stage, cadence, scheduled};
use store::Db;
use support::*;

const FITTED: &str = "people/reply-fitted";
const RULE: &str = "people/balance-rule";
const START: &str = "2026-03-02T09:00:00Z";

fn base() -> PromptSet {
    PromptSet {
        prompts: BTreeMap::from([("people.persona".to_owned(), "Reply as them.".to_owned())]),
        fields: vec!["situation".into(), "behaviour".into()],
    }
}

struct Ask;

impl Proposer for Ask {
    fn propose(&self, _: &PromptSet, _: &[Trace], _: u64) -> learn::Result<Proposed> {
        Ok(Proposed {
            change: Change::CardFields {
                fields: vec!["situation".into(), "behaviour".into(), "count".into()],
            },
            reason: "show how often".into(),
        })
    }
}

struct Even;

impl PromptReplay for Even {
    fn replay(&self, _: &PromptSet, _: &Forecast) -> Result<Distribution, String> {
        Ok(yes_no(0.5))
    }
}

/// A test wire: no packs, a proposer and a replay.
struct Wired;

impl Wire for Wired {
    fn schema(_: &Db) -> Result<Schema, String> {
        Ok(Schema::default())
    }

    fn prompts(
        _: &Db,
    ) -> Option<(
        PromptSet,
        Box<dyn Proposer + '_>,
        Box<dyn PromptReplay + '_>,
    )> {
        Some((base(), Box::new(Ask), Box::new(Even)))
    }
}

#[test]
fn the_refit_calibration_and_proposal_jobs_are_registered_on_the_scheduler() {
    let jobs = Jobs::new(vec![
        schedule::snapshot::module(),
        learn::job::module::<Packs>(),
    ])
    .unwrap();
    for name in ["refit", "calibrate", "propose"] {
        let job = jobs.get(name).expect("registered");
        assert_eq!(job.every, cadence::WEEKLY, "{name}");
        assert_eq!(jobs.module_of(name), Some("learn"));
    }
    assert_eq!(jobs.get("refit").unwrap().stage, Stage::Refit);
    assert_eq!(jobs.get("calibrate").unwrap().stage, Stage::Refit);
    assert_eq!(jobs.get("propose").unwrap().stage, Stage::Review);
    let revise = jobs.get("revise").expect("registered");
    assert_eq!(
        revise.every,
        cadence::EVERY_30_MINUTES,
        "demotion does not wait a week"
    );
}

#[test]
fn run_by_the_scheduler_each_job_does_its_work() {
    let db = fast_folder("jobs");
    // Under a fitted base rate, a question a day for 130 days: Maya replies on nine days
    // in ten, Odile on one in ten, and the forecasts say 0.9 or 0.1 regardless.
    daily(
        &db,
        &[MAYA, ODILE],
        t(START),
        130,
        &[key(FITTED, Grounding::Fitted, "base_rate")],
        |_, day| if day % 2 == 0 { 0.9 } else { 0.1 },
        |who, day| (who == MAYA) != (day % 10 == 0),
    );
    // A rule's balance that does not reconcile.
    let at = t(START).plus(days(131));
    let off = forecast(
        DELAY,
        MAYA,
        at.plus(kernel::nouns::Span(-1)),
        at,
        range(100.0, 100.0, 100.0),
        vec![key(RULE, Grounding::Rule, "sum")],
    );
    append(&db, at, settled(&off, Value::Number(120.0), at, &[]));

    let now = t(START).plus(days(132));
    let scheduler = Scheduler::new(Jobs::new(vec![learn::job::module::<Wired>()]).unwrap());
    scheduler.start(&db, now).unwrap();
    let ran = scheduler.run_due(&db, now).unwrap();
    assert_eq!(ran.len(), 4, "{ran:?}");
    assert!(ran.iter().all(|r| matches!(r, Ran::Done { .. })), "{ran:?}");

    let learn = Learn::open(&db).unwrap();
    // refit: a fit for Maya, kept behind the gate.
    assert!(
        learn
            .fit_in_force(&b(FITTED), &QuestionTemplateId::new(REPLY), &e(MAYA), now)
            .unwrap()
            .is_some()
    );
    // calibrate: a map for the set-up.
    let l = ledger(&db, now);
    let reply = l
        .forecasts()
        .iter()
        .find(|f| f.question.template == QuestionTemplateId::new(REPLY))
        .unwrap();
    let setup = reply.frame.setup.digest();
    assert!(learn.calibration_in_force(&setup, now).unwrap().is_some());
    // propose: the week's proposal, waiting for you.
    assert_eq!(learn.weekly_proposals().unwrap().len(), 1);
    // revise: the rule is flagged.
    assert_eq!(learn.rule_flags(&b(RULE)).unwrap().len(), 1);
}

#[test]
fn the_app_wire_reads_the_schema_from_the_folders_packs() {
    let db = folder("jobs-packs");
    assert_eq!(
        Packs::schema(&db).unwrap(),
        Schema::default(),
        "no packs, no schema"
    );
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/_toy"),
        &db.root().join("packs/_toy"),
    );
    let schema = Packs::schema(&db).unwrap();
    assert_eq!(schema.kinds.len(), 2);
    assert_eq!(schema.behaviours.len(), 2);
}

/// #276: every new folder gets the five shipped packs, and `revise` paused on them.
#[test]
fn the_shipped_packs_give_one_schema_and_revise_runs_on_them() {
    let db = folder("jobs-shipped-packs");
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let mut names = Vec::new();
    let mut kind_files = 0;
    for entry in std::fs::read_dir(&shipped).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        kind_files += std::fs::read_dir(entry.path().join("kinds"))
            .map(|kinds| kinds.count())
            .unwrap_or(0);
        copy(&entry.path(), &db.root().join("packs").join(&name));
        names.push(name);
    }
    assert!(names.len() >= 5, "{names:?}");

    let schema = Packs::schema(&db).unwrap();
    assert_eq!(schema.kinds.len(), kind_files, "each kind once");
    for name in &names {
        assert!(
            schema
                .kinds
                .keys()
                .any(|k| k.as_str().starts_with(&format!("{name}/"))),
            "{name}'s kinds are in the schema"
        );
    }

    let now = t(START);
    let scheduler = Scheduler::new(Jobs::new(vec![learn::job::module::<Packs>()]).unwrap());
    scheduler.start(&db, now).unwrap();
    let ran = scheduler.run_due(&db, now).unwrap();
    assert!(
        ran.contains(&Ran::Done {
            name: "revise".into()
        }),
        "{ran:?}"
    );
}

/// The packs as `revise` read them before #276: three or more did not load together.
struct PacksBefore276;

impl Wire for PacksBefore276 {
    fn schema(_: &Db) -> Result<Schema, String> {
        Err("packs/money: the pack does not load:\n  kind _toy/pump is defined twice".into())
    }
}

/// Packs that do not load for another reason.
struct PacksMissing;

impl Wire for PacksMissing {
    fn schema(_: &Db) -> Result<Schema, String> {
        Err("these packs use a pack that is not there: packs/work (uses people)".into())
    }
}

/// Run the jobs under `W` until `revise` pauses. The time after.
fn pause_revise<W: Wire>(db: &Db, mut now: Time) -> Time {
    let scheduler = Scheduler::new(Jobs::new(vec![learn::job::module::<W>()]).unwrap());
    scheduler.start(db, now).unwrap();
    for _ in 0..PAUSE_AFTER {
        scheduler.run_due(db, now).unwrap();
        now = now.plus(RETRY_AFTER);
    }
    assert_eq!(revise(db), ("paused".to_owned(), PAUSE_AFTER));
    now
}

fn revise(db: &Db) -> (String, u32) {
    let job = scheduled(db)
        .unwrap()
        .into_iter()
        .find(|j| j.name == "revise")
        .unwrap();
    (job.state, job.fails)
}

#[test]
fn only_a_revise_paused_on_the_packs_runs_again_and_only_once() {
    // Paused for another reason: it stays paused.
    let other = folder("jobs-rerun-other");
    let now = pause_revise::<PacksMissing>(&other, t(START));
    assert!(!rerun_revise_paused_on_packs(&other, now).unwrap());
    assert_eq!(revise(&other).0, "paused");

    // Paused on the packs: due again at once, its failures cleared.
    let db = folder("jobs-rerun-packs");
    let now = pause_revise::<PacksBefore276>(&db, t(START));
    assert!(rerun_revise_paused_on_packs(&db, now).unwrap());
    assert_eq!(revise(&db), ("waiting".to_owned(), 0));
    let fixed = Scheduler::new(Jobs::new(vec![learn::job::module::<Packs>()]).unwrap());
    assert_eq!(fixed.due(&db, now).unwrap(), vec!["revise"]);

    // Paused that way again later: a later start leaves it paused.
    let now = pause_revise::<PacksBefore276>(&db, now);
    assert!(!rerun_revise_paused_on_packs(&db, now).unwrap());
    assert_eq!(revise(&db).0, "paused");
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}
