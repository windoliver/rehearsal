//! Package 4.1 over real HTTP, on a server started in this process: `POST /simulate`
//! returns a job id at once and the run set finishes on its own (Build 9); it syncs
//! first when the last sync is over 30 minutes old (Build 12); `GET /simulate/{job}`
//! shows the result in shares of runs (Build 10).
//!
//! The world is the people pack in the data folder's `packs/`, its invented people in
//! the store and its invented fortnight in the observed log. Its reply behaviour is
//! assumed, so no run calls a model.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use advisor::runs::{Ask, Runner};
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{SourceId, Span, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, JobTable, Jobs, ManualClock, Scheduler, SeedState};
use serde_json::{Value, json};
use server::{ServerFile, wire};
use store::Db;
use support::*;

fn pack() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// A data folder with the people pack, its people and its fortnight of records.
fn people_folder(name: &str) -> PathBuf {
    let root = folder(name);
    copy_dir(&pack(), &root.join("packs/people"));
    let db = Db::open(&root).unwrap();
    let packs = wire::packs(&root).expect("the people pack loads");
    let at = t("2026-03-01T00:00:00Z");
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack(), &[]).unwrap()).unwrap();
    for entity in fixtures.world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    let mut by_time: BTreeMap<Time, Vec<Row>> = BTreeMap::new();
    for e in &fixtures.events {
        by_time
            .entry(e.recorded_at)
            .or_default()
            .push(Row::Event(e.clone()));
    }
    for (at, rows) in by_time {
        db.append(LogId::Observed, at, &rows, None).unwrap();
    }
    root
}

/// A sync of one source that ended at `at`, as `ingest` records it.
fn synced_at(root: &Path, at: Time) {
    let db = Db::open(root).unwrap();
    let ingest::job::Claim::Taken(lease) =
        ingest::job::claim(&db, &SourceId::new("mail"), at).unwrap()
    else {
        panic!("no other sync runs");
    };
    ingest::job::finish(&db, lease, Ok(()), at).unwrap();
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::simulate::routes::<ingest::Unwired>(),
    ]))
}

fn ask(wait_ms: u64) -> Value {
    json!({
        "subject": "maya",
        "choices": ["people/person_send_now", "people/person_do_nothing"],
        "situation": "the storage cutover date",
        "seed": 7,
        "runs": {"first": 8, "max": 8},
        "wait_ms": wait_ms,
    })
}

fn show(file: &ServerFile, job: &str) -> Value {
    let (code, body) = get(file, &format!("/simulate/{job}"));
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn done(file: &ServerFile, job: &str) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        let shown = show(file, job);
        if shown["state"] == "done" {
            return shown;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the run set did not finish: {shown}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_simulation_returns_its_job_at_once_and_its_shares_when_done() {
    let root = people_folder("simulate");
    let clock = clock();
    let running = serve(&root, &clock);
    let file = running.info().clone();

    let (code, reply) = send_json(&file, "POST", "/simulate", &ask(0));
    assert_eq!(code, 200, "{reply}");
    let job = reply["job"].as_str().expect("a job id").to_owned();
    assert_ne!(reply["state"], "done", "the reply did not wait: {reply}");
    assert_eq!(reply["shown"]["partial"], true, "{reply}");

    let shown = done(&file, &job);
    assert_eq!(shown["partial"], false, "{shown}");
    assert_eq!(shown["choices"].as_array().unwrap().len(), 2, "{shown}");
    for choice in shown["choices"].as_array().unwrap() {
        assert_eq!(choice["asked"], 8, "{choice}");
        assert_eq!(choice["done"], 8, "{choice}");
    }
    let words = shown["words"].as_array().unwrap();
    let text: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
    assert!(
        text.iter().any(|w| w.contains("of runs")),
        "results are shares of runs: {text:?}"
    );

    // A job that is not there.
    let (code, _) = get(&file, "/simulate/sim-none");
    assert_eq!(code, 404);
    // An ask that does not fit the world is refused, and no job is made.
    let (code, refused) = send_json(
        &file,
        "POST",
        "/simulate",
        &json!({"subject": "nobody", "choices": ["people/person_send_now"]}),
    );
    assert_eq!(code, 400, "{refused}");
}

#[test]
fn a_simulation_syncs_first_when_the_last_sync_is_over_30_minutes_old() {
    let root = people_folder("simulate-sync");
    let clock = clock();
    synced_at(&root, clock.now().plus(Span(-10 * 60)));
    let running = serve(&root, &clock);
    let file = running.info().clone();

    let (code, fresh) = send_json(&file, "POST", "/simulate", &ask(0));
    assert_eq!(code, 200, "{fresh}");
    assert_eq!(
        fresh["synced"],
        Value::Null,
        "a sync 10 minutes old is kept: {fresh}"
    );
    done(&file, fresh["job"].as_str().unwrap());

    clock.advance(Span(21 * 60));
    let (code, stale) = send_json(&file, "POST", "/simulate", &ask(0));
    assert_eq!(code, 200, "{stale}");
    assert!(
        stale["synced"].is_object(),
        "a sync 31 minutes old runs again first: {stale}"
    );
    done(&file, stale["job"].as_str().unwrap());
}

#[test]
fn a_stop_ends_the_scheduled_job_between_two_runs_and_the_next_start_plays_the_rest() {
    let root = people_folder("stop-between-runs");
    let db = Db::open(&root).unwrap();
    let now = clock().now();
    let world = wire::world(&db).unwrap();
    let ask: Ask = serde_json::from_value(json!({
        "subject": "maya",
        "choices": ["people/person_send_now", "people/person_do_nothing"],
        "as_of": now,
        "seed": 7,
        "runs": {"first": 8, "max": 8},
    }))
    .unwrap();
    let runner = Runner::new(&db, &world).unwrap();
    for job in ["one", "two"] {
        runner.create(job, &ask, now).unwrap();
    }
    let table = JobTable::new(&db);
    let count = |job: &str, state| {
        let seeds = table.seeds(job).unwrap();
        seeds.iter().filter(|s| s.state == state).count()
    };
    let scheduler = Scheduler::new(Jobs::new(vec![server::simulate::jobs()]).unwrap());
    scheduler.start(&db, now).unwrap();

    // The server is asked to stop while the third run of the first set plays.
    let asked = || count("one", SeedState::Done) >= 3;
    scheduler.run_due_until(&db, now, &asked).unwrap();
    assert_eq!(count("one", SeedState::Done), 3, "the run in hand is kept");
    assert_eq!(count("one", SeedState::Queued), 13, "the rest wait");
    assert_eq!(count("two", SeedState::Queued), 16, "no other set starts");

    // The next start plays what was left, each run once.
    let restart = now.plus(Span(60));
    table.resume().unwrap();
    scheduler.start(&db, restart).unwrap();
    scheduler.run_due(&db, restart).unwrap();
    for job in ["one", "two"] {
        assert_eq!(table.job_state(job).unwrap().as_deref(), Some("done"));
        for seed in table.seeds(job).unwrap() {
            assert_eq!((seed.state, seed.tries), (SeedState::Done, 1), "{seed:?}");
        }
    }
}
