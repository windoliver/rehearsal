//! Builds 7 and Done when 5: status shows whether a server runs for this data folder,
//! its URL and version, the queue, and any paused job. A job that fails three times is
//! paused, appears in status, and does not run again by itself. Builds 5 and 11 at
//! start: in-flight jobs go back in the queue, and the daily snapshot is registered.

mod support;

use std::sync::atomic::{AtomicU32, Ordering};

use kernel::nouns::Span;
use kernel::schema::Schema;
use schedule::{
    Clock, JobModule, JobSpec, JobTable, Jobs, RETRY_AFTER, Scheduler, SeedState, Stage, cadence,
    scheduled, snapshot,
};
use server::Status;
use store::Db;
use support::*;

static RUNS: AtomicU32 = AtomicU32::new(0);

fn broken(_: &schedule::JobContext<'_>) -> Result<(), String> {
    let n = RUNS.fetch_add(1, Ordering::SeqCst) + 1;
    Err(format!("the export folder is missing (run {n})"))
}

fn broken_module() -> JobModule {
    JobModule {
        name: "test",
        jobs: vec![JobSpec {
            name: "import-inbox",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Sync,
            run: broken,
        }],
    }
}

#[test]
fn a_job_that_fails_three_times_is_paused_appears_in_status_and_does_not_run_again() {
    let root = folder("paused");
    let clock = clock();
    let running = start(options(&root, &clock).jobs(vec![broken_module()]));
    let file = running.info().clone();

    // Due at start, then twice more at its retry times.
    for n in 1..=3 {
        eventually("the next try", || RUNS.load(Ordering::SeqCst) == n);
        clock.advance(RETRY_AFTER);
    }
    eventually("the job is paused", || {
        status(&file)["schedule"][0]["state"] == "paused"
    });

    let report: Status = serde_json::from_value(status(&file)).unwrap();
    let paused = report.paused();
    assert_eq!(paused.len(), 1);
    assert_eq!(paused[0].name, "import-inbox");
    assert_eq!(paused[0].fails, 3);
    assert_eq!(
        paused[0].last_error.as_deref(),
        Some("the export folder is missing (run 3)")
    );
    let text = report.render();
    assert!(text.contains("import-inbox"), "{text}");
    assert!(text.contains("paused"), "{text}");
    assert!(
        text.contains("the export folder is missing (run 3)"),
        "{text}"
    );

    // Time passes and the server restarts: it does not run by itself.
    clock.advance(Span(7 * 86_400));
    std::thread::sleep(std::time::Duration::from_millis(100));
    running.stop();
    let again = start(options(&root, &clock).jobs(vec![broken_module()]));
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(RUNS.load(Ordering::SeqCst), 3, "three runs, and no more");
    assert_eq!(status(again.info())["schedule"][0]["state"], "paused");
    again.stop();
}

/// `revise`'s packs as it read them before #276: a folder with three packs or more did
/// not load.
struct PacksBefore276;

impl learn::job::Wire for PacksBefore276 {
    fn schema(_: &Db) -> Result<Schema, String> {
        Err("packs/money: the pack does not load:\n  kind _toy/pump is defined twice".into())
    }
}

#[test]
fn a_revise_paused_because_the_packs_did_not_load_together_runs_again_after_the_upgrade() {
    let root = folder("revise-276");
    let clock = clock();
    {
        let db = Db::open(&root).unwrap();
        let before =
            Scheduler::new(Jobs::new(vec![learn::job::module::<PacksBefore276>()]).unwrap());
        let mut now = clock.now();
        before.start(&db, now).unwrap();
        for _ in 0..3 {
            before.run_due(&db, now).unwrap();
            now = now.plus(RETRY_AFTER);
        }
        let revise = scheduled(&db).unwrap();
        let revise = revise.iter().find(|j| j.name == "revise").unwrap();
        assert_eq!((revise.state.as_str(), revise.fails), ("paused", 3));
    }

    // The upgrade: a day later, the server starts with the fixed loader.
    clock.advance(Span(86_400));
    let running =
        start(options(&root, &clock).jobs(vec![learn::job::module::<learn::job::Packs>()]));
    let file = running.info().clone();
    eventually("revise runs again, and passes", || {
        let report: Status = serde_json::from_value(status(&file)).unwrap();
        report.schedule.iter().any(|j| {
            j.name == "revise"
                && j.state == "waiting"
                && j.fails == 0
                && j.last_run_at == Some(clock.now())
        })
    });
    running.stop();
}

#[test]
fn status_shows_the_url_version_and_queue() {
    let root = folder("queue");
    {
        let db = Db::open(&root).unwrap();
        let table = JobTable::new(&db);
        table
            .create("compare-atlas", 3, None, None, t("2026-12-01T08:00:00Z"))
            .unwrap();
        let _in_flight = table.start("compare-atlas", 1).unwrap().unwrap();
        // The server that held this lease died.
    }
    let running = start(options(&root, &clock()));
    let file = running.info().clone();

    let report: Status = serde_json::from_value(status(&file)).unwrap();
    let server = report.server.as_ref().expect("a server answers");
    assert_eq!(server.url, file.url);
    assert_eq!(server.version, VERSION);
    assert_eq!(report.data, root.display().to_string());

    // The seed that was in flight went back in the queue at start.
    assert_eq!(report.queue.len(), 1);
    let job = &report.queue[0];
    assert_eq!(job.id, "compare-atlas");
    assert_eq!(
        (job.queued, job.running, job.done, job.failed),
        (3, 0, 0, 0)
    );
    let text = report.render();
    assert!(text.contains(&file.url), "{text}");
    assert!(text.contains("compare-atlas"), "{text}");
    running.stop();

    let db = Db::open(&root).unwrap();
    let seeds = JobTable::new(&db).seeds("compare-atlas").unwrap();
    assert!(
        seeds
            .iter()
            .all(|s| s.state == SeedState::Queued && s.tries == 0)
    );
}

#[test]
fn with_no_server_status_says_so_and_still_shows_the_queue_and_paused_jobs() {
    let root = folder("offline");
    {
        let db = Db::open(&root).unwrap();
        JobTable::new(&db)
            .create("compare-later", 2, None, None, t("2026-12-01T08:00:00Z"))
            .unwrap();
    }
    let status = server::status::offline(&root).unwrap();
    assert!(status.server.is_none());
    assert_eq!(status.queue.len(), 1);
    let text = status.render();
    assert!(text.contains("No server is running"), "{text}");
    assert!(text.contains("compare-later"), "{text}");

    let empty = scratch("offline-empty");
    let text = server::status::offline(&empty).unwrap().render();
    assert!(text.contains("No server is running"), "{text}");
    assert!(!empty.exists(), "status makes no data folder");
}

#[test]
fn the_daily_snapshot_is_registered_and_taken_at_the_first_start() {
    let root = folder("snapshot");
    let running = start(options(&root, &clock()).jobs(vec![snapshot::module()]));
    let file = running.info().clone();
    eventually("the snapshot runs at the first start", || {
        status(&file)["schedule"][0]["last_run_at"].is_string()
    });
    let row = &status(&file)["schedule"][0];
    assert_eq!(row["name"], "snapshot");
    assert_eq!(row["every"], "1d");
    running.stop();
    assert_eq!(Db::open(&root).unwrap().snapshots().unwrap().len(), 1);
}
