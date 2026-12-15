//! Builds 6, 10 and 11: the scheduler. A missed job runs once at the next start, in the
//! order sync, settle, consolidate, refit, review; a job that fails three times is paused
//! and shown with its last error; the cadences of section 08; the snapshot job.
//! Builds 9 and Done when 7 for the job registry.

mod support;

use std::path::PathBuf;
use std::sync::Mutex;

use kernel::nouns::{Span, Time};
use schedule::{
    JobContext, JobModule, JobSpec, Jobs, PAUSE_AFTER, RETRY_AFTER, Ran, Scheduler, Stage, cadence,
    snapshot,
};
use store::Db;
use support::*;

/// Every call of a test job: the data folder it ran on, its name and the time.
static CALLS: Mutex<Vec<(PathBuf, &'static str, Time)>> = Mutex::new(Vec::new());

fn called(ctx: &JobContext<'_>, name: &'static str) {
    CALLS
        .lock()
        .unwrap()
        .push((ctx.db.root().to_path_buf(), name, ctx.now));
}

/// The names called on this data folder, in order.
fn calls(db: &Db) -> Vec<&'static str> {
    CALLS
        .lock()
        .unwrap()
        .iter()
        .filter(|(root, _, _)| root == db.root())
        .map(|(_, name, _)| *name)
        .collect()
}

macro_rules! job {
    ($name:literal, $every:expr, $stage:ident) => {
        JobSpec {
            name: $name,
            every: $every,
            stage: Stage::$stage,
            run: |ctx| {
                called(ctx, $name);
                Ok(())
            },
        }
    };
}

fn failing(ctx: &JobContext<'_>) -> Result<(), String> {
    called(ctx, "flaky");
    let n = calls(ctx.db).len();
    Err(format!("the disk is full (attempt {n})"))
}

fn panicking(ctx: &JobContext<'_>) -> Result<(), String> {
    called(ctx, "panics");
    panic!("a bug in the job");
}

fn the_five_and_a_snapshot() -> Vec<JobModule> {
    // Registered out of order, from three modules: the order comes from each job's stage.
    vec![
        JobModule {
            name: "learn",
            jobs: vec![
                job!("review", cadence::WEEKLY, Review),
                job!("refit", cadence::WEEKLY, Refit),
            ],
        },
        JobModule {
            name: "upkeep",
            jobs: vec![job!("backup", cadence::DAILY, Upkeep)],
        },
        JobModule {
            name: "loop",
            jobs: vec![
                job!("consolidate", cadence::NIGHTLY, Consolidate),
                job!("settle", cadence::DAILY, Settle),
                job!("sync", cadence::EVERY_30_MINUTES, Sync),
            ],
        },
    ]
}

#[test]
fn a_missed_job_runs_once_at_the_next_start_in_the_order_sync_settle_consolidate_refit_review() {
    let db = fresh("catch-up");
    let scheduler = Scheduler::new(Jobs::new(the_five_and_a_snapshot()).unwrap());
    let order = ["sync", "settle", "consolidate", "refit", "review", "backup"];

    // First start: every job is new, so every job is due.
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    scheduler.run_due(&db, t0).unwrap();
    assert_eq!(calls(&db), order);

    // The server is down for forty days: every job missed many times. Each runs once.
    let later = t0.plus(Span(40 * 86_400));
    scheduler.start(&db, later).unwrap();
    let ran = scheduler.run_due(&db, later).unwrap();
    assert_eq!(ran.len(), 6, "{ran:?}");
    assert_eq!(calls(&db)[6..], order);

    // Nothing more is due at the same moment.
    assert!(scheduler.run_due(&db, later).unwrap().is_empty());
    assert_eq!(calls(&db).len(), 12);
}

#[test]
fn a_job_runs_again_at_its_next_time_while_the_server_runs() {
    let db = fresh("cadence");
    let scheduler = Scheduler::new(
        Jobs::new(vec![JobModule {
            name: "loop",
            jobs: vec![job!("sync", cadence::EVERY_30_MINUTES, Sync)],
        }])
        .unwrap(),
    );
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    scheduler.run_due(&db, t0).unwrap();
    scheduler.run_due(&db, t0.plus(Span(29 * 60))).unwrap();
    assert_eq!(calls(&db).len(), 1, "not due before thirty minutes");
    scheduler.run_due(&db, t0.plus(Span(30 * 60))).unwrap();
    assert_eq!(calls(&db).len(), 2, "due at thirty minutes");

    let row = &scheduler.list(&db).unwrap()[0];
    assert_eq!(row.last_run_at, Some(t0.plus(Span(30 * 60))));
    assert_eq!(row.next_due, t0.plus(Span(60 * 60)));
}

#[test]
fn a_job_that_fails_three_times_is_paused_with_its_last_error_and_does_not_run_again_by_itself() {
    let db = fresh("pause");
    let jobs = || {
        Jobs::new(vec![JobModule {
            name: "flaky-module",
            jobs: vec![JobSpec {
                name: "flaky",
                every: cadence::DAILY,
                stage: Stage::Upkeep,
                run: failing,
            }],
        }])
        .unwrap()
    };
    let scheduler = Scheduler::new(jobs());
    assert_eq!(PAUSE_AFTER, 3);

    let mut now = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, now).unwrap();
    let mut outcomes = Vec::new();
    for _ in 0..PAUSE_AFTER {
        outcomes.extend(scheduler.run_due(&db, now).unwrap());
        // Not due again until the retry time.
        assert!(
            scheduler
                .run_due(&db, now.plus(Span(1)))
                .unwrap()
                .is_empty()
        );
        now = now.plus(RETRY_AFTER);
    }
    assert_eq!(
        outcomes,
        vec![
            Ran::Failed {
                name: "flaky".into(),
                fails: 1,
                error: "the disk is full (attempt 1)".into()
            },
            Ran::Failed {
                name: "flaky".into(),
                fails: 2,
                error: "the disk is full (attempt 2)".into()
            },
            Ran::Paused {
                name: "flaky".into(),
                error: "the disk is full (attempt 3)".into()
            },
        ]
    );

    let row = &scheduler.list(&db).unwrap()[0];
    assert_eq!(row.state, "paused");
    assert_eq!(row.fails, 3);
    assert_eq!(
        row.last_error.as_deref(),
        Some("the disk is full (attempt 3)")
    );

    // Days pass, and the server restarts: a paused job is not a missed one.
    let much_later = now.plus(Span(30 * 86_400));
    assert!(scheduler.run_due(&db, much_later).unwrap().is_empty());
    let root = db.root().to_path_buf();
    drop(db);
    let db = Db::open(&root).unwrap();
    let scheduler = Scheduler::new(jobs());
    scheduler.start(&db, much_later).unwrap();
    assert!(scheduler.run_due(&db, much_later).unwrap().is_empty());
    assert_eq!(calls(&db).len(), 3, "it ran three times, and no more");
    let row = &scheduler.list(&db).unwrap()[0];
    assert_eq!((row.state.as_str(), row.fails), ("paused", 3));
    assert_eq!(
        row.last_error.as_deref(),
        Some("the disk is full (attempt 3)")
    );
}

#[test]
fn a_success_clears_the_failures() {
    static FAIL_ONCE: Mutex<bool> = Mutex::new(true);
    fn once(ctx: &JobContext<'_>) -> Result<(), String> {
        called(ctx, "once");
        let mut first = FAIL_ONCE.lock().unwrap();
        if std::mem::take(&mut *first) {
            return Err("the network was down".into());
        }
        Ok(())
    }
    let db = fresh("recover");
    let scheduler = Scheduler::new(
        Jobs::new(vec![JobModule {
            name: "m",
            jobs: vec![JobSpec {
                name: "once",
                every: cadence::DAILY,
                stage: Stage::Upkeep,
                run: once,
            }],
        }])
        .unwrap(),
    );
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    scheduler.run_due(&db, t0).unwrap();
    let ran = scheduler.run_due(&db, t0.plus(RETRY_AFTER)).unwrap();
    assert_eq!(
        ran,
        vec![Ran::Done {
            name: "once".into()
        }]
    );
    let row = &scheduler.list(&db).unwrap()[0];
    assert_eq!((row.state.as_str(), row.fails), ("waiting", 0));
    assert_eq!(row.last_error, None);
    assert_eq!(row.next_due, t0.plus(RETRY_AFTER).plus(cadence::DAILY));
}

#[test]
fn a_job_that_was_running_when_the_server_died_runs_once_at_the_next_start() {
    let db = fresh("crashed-job");
    let scheduler = Scheduler::new(Jobs::new(the_five_and_a_snapshot()).unwrap());
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    scheduler.run_due(&db, t0).unwrap();
    let before = calls(&db).len();

    // The server died while `refit` ran: its row says running, and its time has not moved
    // on, as `run_due` leaves a job while it runs.
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE schedule SET state = 'running', next_due = ?1 WHERE name = 'refit'",
            [t0.0],
        )
    })
    .unwrap();
    let restart = t0.plus(Span(60));
    scheduler.start(&db, restart).unwrap();
    let ran = scheduler.run_due(&db, restart).unwrap();
    assert_eq!(
        ran,
        vec![Ran::Done {
            name: "refit".into()
        }]
    );
    assert_eq!(calls(&db)[before..], ["refit"]);
}

#[test]
fn a_stop_between_two_jobs_leaves_the_others_to_the_next_start_in_the_same_order() {
    let db = fresh("stopped");
    let scheduler = Scheduler::new(Jobs::new(the_five_and_a_snapshot()).unwrap());
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();

    // The server is asked to stop while `settle` runs.
    let asked = || calls(&db).len() >= 2;
    let ran = scheduler.run_due_until(&db, t0, &asked).unwrap();
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert_eq!(calls(&db), ["sync", "settle"]);
    assert!(scheduler.run_due_until(&db, t0, &asked).unwrap().is_empty());

    let restart = t0.plus(Span(60));
    scheduler.start(&db, restart).unwrap();
    scheduler.run_due(&db, restart).unwrap();
    assert_eq!(
        calls(&db)[2..],
        ["consolidate", "refit", "review", "backup"],
        "none is lost, and the two that ran do not run again"
    );
}

#[test]
fn a_job_that_leaves_work_when_asked_to_stop_is_still_due_at_the_next_start() {
    /// Five pieces of work in all, asking before each one.
    fn long(ctx: &JobContext<'_>) -> Result<(), String> {
        while calls(ctx.db).len() < 5 {
            if ctx.stopping() {
                return Ok(());
            }
            called(ctx, "piece");
        }
        Ok(())
    }
    let db = fresh("leaves-work");
    let scheduler = Scheduler::new(
        Jobs::new(vec![JobModule {
            name: "m",
            jobs: vec![JobSpec {
                name: "long",
                every: cadence::DAILY,
                stage: Stage::Upkeep,
                run: long,
            }],
        }])
        .unwrap(),
    );
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    let asked = || calls(&db).len() >= 2;
    let ran = scheduler.run_due_until(&db, t0, &asked).unwrap();
    assert!(ran.is_empty(), "it is not done: {ran:?}");
    assert_eq!(calls(&db).len(), 2, "it ended after the piece in hand");
    let row = &scheduler.list(&db).unwrap()[0];
    assert_eq!((row.state.as_str(), row.fails), ("waiting", 0));
    assert_eq!((row.last_run_at, row.next_due), (None, t0));

    // The next start does the rest, and then the job waits a period as usual.
    let restart = t0.plus(Span(60));
    scheduler.start(&db, restart).unwrap();
    let ran = scheduler.run_due(&db, restart).unwrap();
    assert_eq!(
        ran,
        vec![Ran::Done {
            name: "long".into()
        }]
    );
    assert_eq!(calls(&db).len(), 5);
    let row = &scheduler.list(&db).unwrap()[0];
    assert_eq!(row.next_due, restart.plus(cadence::DAILY));
}

#[test]
fn a_job_that_fails_while_the_server_stops_is_still_a_failure() {
    fn fails_at_a_stop(ctx: &JobContext<'_>) -> Result<(), String> {
        called(ctx, "fails");
        assert!(ctx.stopping());
        Err("the disk is full".into())
    }
    let db = fresh("fails-at-a-stop");
    let scheduler = Scheduler::new(
        Jobs::new(vec![JobModule {
            name: "m",
            jobs: vec![JobSpec {
                name: "fails",
                every: cadence::DAILY,
                stage: Stage::Upkeep,
                run: fails_at_a_stop,
            }],
        }])
        .unwrap(),
    );
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    let asked = || !calls(&db).is_empty();
    let ran = scheduler.run_due_until(&db, t0, &asked).unwrap();
    assert!(
        matches!(&ran[..], [Ran::Failed { fails: 1, .. }]),
        "{ran:?}"
    );
}

#[test]
fn a_job_that_panics_counts_as_a_failure() {
    let db = fresh("panics");
    let scheduler = Scheduler::new(
        Jobs::new(vec![JobModule {
            name: "m",
            jobs: vec![JobSpec {
                name: "panics",
                every: cadence::DAILY,
                stage: Stage::Upkeep,
                run: panicking,
            }],
        }])
        .unwrap(),
    );
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    let ran = scheduler.run_due(&db, t0).unwrap();
    assert!(
        matches!(&ran[..], [Ran::Failed { fails: 1, error, .. }] if error.contains("a bug in the job")),
        "{ran:?}"
    );
}

#[test]
fn two_modules_that_register_the_same_job_name_fail_and_the_message_names_both() {
    let err = Jobs::new(vec![
        JobModule {
            name: "ingest",
            jobs: vec![job!("sync", cadence::EVERY_30_MINUTES, Sync)],
        },
        JobModule {
            name: "sources-live",
            jobs: vec![job!("sync", cadence::DAILY, Sync)],
        },
    ])
    .expect_err("a job name is registered once");
    let message = err.to_string();
    assert!(message.contains("`sync`"), "{message}");
    assert!(message.contains("`ingest`"), "{message}");
    assert!(message.contains("`sources-live`"), "{message}");
}

#[test]
fn the_cadences_of_section_08() {
    assert_eq!(cadence::EVERY_30_MINUTES, Span::parse("30m").unwrap());
    assert_eq!(cadence::NIGHTLY, Span::parse("1d").unwrap());
    assert_eq!(cadence::DAILY, Span::parse("1d").unwrap());
    assert_eq!(cadence::WEEKLY, Span::parse("7d").unwrap());
    assert_eq!(cadence::MONTHLY, Span::parse("30d").unwrap());
}

#[test]
fn this_package_registers_a_daily_snapshot_and_it_copies_the_database() {
    let module = snapshot::module();
    let names: Vec<_> = module.jobs.iter().map(|j| (j.name, j.every)).collect();
    assert_eq!(names, vec![("snapshot", cadence::DAILY)]);

    let db = fresh("snapshot-job");
    let scheduler = Scheduler::new(Jobs::new(vec![snapshot::module()]).unwrap());
    let t0 = t("2026-12-01T09:00:00Z");
    scheduler.start(&db, t0).unwrap();
    assert_eq!(
        scheduler.run_due(&db, t0).unwrap(),
        vec![Ran::Done {
            name: "snapshot".into()
        }]
    );
    assert_eq!(db.snapshots().unwrap().len(), 1);
    scheduler.run_due(&db, t0.plus(cadence::DAILY)).unwrap();
    assert_eq!(db.snapshots().unwrap().len(), 2, "one a day");
}
