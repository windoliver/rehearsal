//! The sync job (sentences 8 and 14): each source syncs as a job on the server's job
//! table, one per source at a time, and the job is registered on the scheduler to run
//! every 30 minutes while the server runs.

mod support;

use ingest::job::{self, Claim, Wire};
use ingest::{Hooks, NoHooks, sync};
use kernel::api::Source;
use kernel::nouns::SourceId;
use schedule::{JobContext, JobTable, Jobs, Ran, Scheduler, Stage, cadence};
use store::Db;
use support::*;

#[test]
fn one_sync_per_source_at_a_time_and_a_crashed_one_is_taken_over_after_a_restart() {
    let db = folder("claims");
    let mail = SourceId::new("mail");
    let chat = SourceId::new("chat");
    let now = t("2026-12-10T12:00:00Z");
    let first = job::claim(&db, &mail, now).unwrap();
    let Claim::Taken(lease) = first else {
        panic!("{first:?}")
    };
    assert_eq!(job::claim(&db, &mail, now).unwrap(), Claim::Busy);
    assert!(matches!(
        job::claim(&db, &chat, now).unwrap(),
        Claim::Taken(_)
    ));

    // A sync of a busy source reads nothing from it.
    let events = vec![message(
        "mail",
        "1",
        t("2026-12-08T09:00:00Z"),
        MAYA,
        &[ME],
        "t",
        "Hi.",
    )];
    open_source(&db, "mail");
    let readers: Vec<(SourceId, Box<dyn Source>)> =
        vec![(mail.clone(), Box::new(Stub::new(&mail, events.clone(), 10)))];
    let report = sync(&db, readers, &NoHooks, now).unwrap();
    assert_eq!(report.busy, vec![mail.clone()]);
    assert!(observed(&db).is_empty());

    // The server stops mid-sync; at its next start the job is queued again, and the
    // next sync of that source takes it over.
    JobTable::new(&db).resume().unwrap();
    let again = job::claim(&db, &mail, now).unwrap();
    let Claim::Taken(taken) = again else {
        panic!("{again:?}")
    };
    assert_eq!(taken.job(), lease.job(), "the same job, taken over");
    job::finish(&db, taken, Ok(()), now).unwrap();
    assert_eq!(
        JobTable::new(&db)
            .job_state(lease.job())
            .unwrap()
            .as_deref(),
        Some("done")
    );
    assert!(matches!(
        job::claim(&db, &mail, now).unwrap(),
        Claim::Taken(_)
    ));
}

#[test]
fn a_reader_that_fails_fails_its_own_job_and_the_other_sources_still_sync() {
    let db = folder("broken");
    let mail = open_source(&db, "mail");
    let down = open_source(&db, "down");
    let events = vec![message(
        "mail",
        "1",
        t("2026-12-08T09:00:00Z"),
        MAYA,
        &[ME],
        "t",
        "Hi.",
    )];
    let readers: Vec<(SourceId, Box<dyn Source>)> = vec![
        (down.clone(), Box::new(Broken(down.clone()))),
        (mail.clone(), Box::new(Stub::new(&mail, events, 10))),
    ];
    let report = sync(&db, readers, &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, down);
    assert!(report.failed[0].1.contains("down"), "{report:?}");
    assert_eq!(observed(&db).len(), 1);
    let failed: u32 = db
        .read_sql(|c| {
            c.query_row(
                "SELECT count(*) FROM jobs j JOIN job_seeds s ON s.job = j.id
                 WHERE j.subject = 'sync:down' AND j.state = 'done' AND s.state = 'failed'",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(failed, 1);
}

/// What 2.4 will wire: here one reader over a fixed list, and no forecast hooks.
struct TestWire;

impl Wire for TestWire {
    fn readers(_: &Db) -> Vec<(SourceId, Box<dyn Source>)> {
        let mail = SourceId::new("mail");
        let events = vec![message(
            "mail",
            "1",
            t("2026-12-08T09:00:00Z"),
            MAYA,
            &[ME],
            "t",
            "From the scheduler.",
        )];
        vec![(mail.clone(), Box::new(Stub::new(&mail, events, 10)))]
    }

    fn hooks(_: &Db) -> Box<dyn Hooks + '_> {
        Box::new(NoHooks)
    }
}

#[test]
fn the_sync_job_is_registered_every_30_minutes_and_runs_on_the_scheduler() {
    let module = job::module::<TestWire>();
    assert_eq!(module.jobs.len(), 1);
    let spec = &module.jobs[0];
    assert_eq!(spec.name, "sync");
    assert_eq!(spec.every, cadence::EVERY_30_MINUTES);
    assert_eq!(spec.stage, Stage::Sync);

    let db = folder("scheduled");
    open_source(&db, "mail");
    let scheduler = Scheduler::new(Jobs::new(vec![module]).unwrap());
    let now = t("2026-12-10T12:00:00Z");
    scheduler.start(&db, now).unwrap();
    let ran = scheduler.run_due(&db, now).unwrap();
    assert_eq!(
        ran,
        vec![Ran::Done {
            name: "sync".into()
        }]
    );
    assert_eq!(with_body(&db, "From the scheduler.").len(), 1);
    // Due again 30 minutes later, not before.
    assert!(scheduler.due(&db, now.plus(hours(0))).unwrap().is_empty());
    let later = now.plus(cadence::EVERY_30_MINUTES);
    assert_eq!(scheduler.due(&db, later).unwrap(), ["sync"]);

    // With nothing wired, the job still runs and settles.
    let plain = job::module::<ingest::Unwired>();
    (plain.jobs[0].run)(&JobContext::new(&db, later)).unwrap();
}
