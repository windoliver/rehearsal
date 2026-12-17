//! Builds 3 and Done when 3: `down` asks the server to stop over its own port, with the
//! token. Nothing is signalled by process id, name or port. A `server.json` with no lock
//! behind it is stale and is deleted.

mod support;

use std::fs;
use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use schedule::{JobContext, JobModule, JobSpec, Stage, cadence, scheduled};
use server::{Down, DownError, ServerFile, folder};
use store::Db;
use support::*;

#[test]
fn down_stops_the_server_over_its_own_port_and_the_lock_is_freed() {
    let root = folder("down");
    let running = start(options(&root, &clock()));
    let url = running.info().url.clone();

    assert_eq!(server::down(&root).unwrap(), Down::Stopped { url });
    assert!(
        folder::lock_is_free(&root),
        "down returns once the server is gone"
    );
    assert!(!root.join(folder::SERVER_FILE).exists());
    assert!(!running.is_running());
    assert_eq!(server::down(&root).unwrap(), Down::NotRunning);
}

/// `up` stops the older server it saw. When another `up` has already replaced that one, the
/// server that runs now is left alone.
#[test]
fn stopping_one_server_leaves_the_one_that_replaced_it_running() {
    let root = folder("replaced");
    let first = start(options(&root, &clock()));
    let seen = folder::read_server_file(&root).unwrap();
    server::stop(&root, &seen).unwrap();
    assert!(!first.is_running());

    let second = start(options(&root, &clock()));
    assert!(
        server::stop(&root, &seen).is_err(),
        "nothing answered for it"
    );
    assert!(second.is_running());
    assert_eq!(
        server::down(&root).unwrap(),
        Down::Stopped {
            url: second.info().url.clone()
        }
    );
}

#[test]
fn down_against_a_stale_server_json_deletes_the_file_and_contacts_nothing() {
    let root = folder("stale");
    // Another program now listens on the port the dead server had.
    let foreign = TcpListener::bind("127.0.0.1:0").unwrap();
    foreign.set_nonblocking(true).unwrap();
    let port = foreign.local_addr().unwrap().port();
    let stale = ServerFile {
        port,
        url: format!("http://127.0.0.1:{port}/"),
        token: "ab".repeat(32),
        version: VERSION.into(),
        build: None,
        schema: None,
    };
    fs::write(
        root.join(folder::SERVER_FILE),
        serde_json::to_vec(&stale).unwrap(),
    )
    .unwrap();

    assert_eq!(server::down(&root).unwrap(), Down::Stale);
    assert!(
        !root.join(folder::SERVER_FILE).exists(),
        "the stale file is deleted"
    );
    match foreign.accept() {
        Err(e) if e.kind() == ErrorKind::WouldBlock => {}
        other => panic!("down must not reach the port a stale file names: {other:?}"),
    }
    assert!(folder::lock_is_free(&root));
}

#[test]
fn an_unreadable_server_json_with_no_lock_behind_it_is_stale_too() {
    let root = folder("garbled");
    fs::write(root.join(folder::SERVER_FILE), b"{ not json").unwrap();
    assert_eq!(server::down(&root).unwrap(), Down::Stale);
    assert!(!root.join(folder::SERVER_FILE).exists());
}

#[test]
fn while_the_lock_is_held_and_no_server_json_is_written_down_deletes_nothing() {
    let root = folder("starting");
    let clock = clock();
    let server::Bind::Bound(bound) = server::bind(options(&root, &clock)).unwrap() else {
        panic!("the lock is free")
    };
    // Bound, not yet published: the lock is held, and there is no server.json yet.
    assert_eq!(server::down(&root), Err(DownError::Starting));
    let running = bound.publish().unwrap();
    assert!(running.is_running(), "down left the starting server alone");
    assert!(matches!(server::down(&root).unwrap(), Down::Stopped { .. }));
}

#[test]
fn a_server_that_holds_the_lock_but_refuses_the_token_is_left_alone() {
    let root = folder("wrong-token");
    let running = start(options(&root, &clock()));
    let mut file = running.info().clone();
    file.token = "cd".repeat(32);
    fs::write(
        root.join(folder::SERVER_FILE),
        serde_json::to_vec(&file).unwrap(),
    )
    .unwrap();

    assert!(matches!(server::down(&root), Err(DownError::NoAnswer(_))));
    assert!(running.is_running(), "nothing else stops it");
    assert!(
        root.join(folder::SERVER_FILE).exists(),
        "nothing is deleted under a held lock"
    );
    running.stop();
}

/// What the jobs of the test below did, in order, on each data folder.
static DID: Mutex<Vec<(PathBuf, &'static str)>> = Mutex::new(Vec::new());
/// Open once the first job may end.
static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn note(ctx: &JobContext<'_>, what: &'static str) {
    DID.lock()
        .unwrap()
        .push((ctx.db.root().to_path_buf(), what));
}

fn did(root: &Path) -> Vec<&'static str> {
    let did = DID.lock().unwrap();
    did.iter()
        .filter(|(on, _)| on == root)
        .map(|(_, what)| *what)
        .collect()
}

/// A job that is still running when the server is asked to stop.
fn first(ctx: &JobContext<'_>) -> Result<(), String> {
    note(ctx, "first starts");
    let open = GATE.0.lock().unwrap();
    let (open, _) = GATE
        .1
        .wait_timeout_while(open, Duration::from_secs(20), |open| !*open)
        .unwrap();
    if !*open {
        return Err("the test never let the first job end".into());
    }
    note(ctx, "first ends");
    Ok(())
}

#[test]
fn a_stop_asked_during_a_job_lets_it_end_and_leaves_the_other_due_jobs_to_the_next_start() {
    let job = |name, stage, run| JobSpec {
        name,
        every: cadence::DAILY,
        stage,
        run,
    };
    let jobs = || {
        vec![JobModule {
            name: "m",
            jobs: vec![
                job("first", Stage::Sync, first),
                job("second", Stage::Settle, |ctx| {
                    note(ctx, "second");
                    Ok(())
                }),
                job("third", Stage::Review, |ctx| {
                    note(ctx, "third");
                    Ok(())
                }),
            ],
        }]
    };
    let root = folder("stop-mid-jobs");

    // All three are due at the first start. Stop is asked while the first one runs.
    let running = start_with(&root, vec![], jobs());
    eventually("the first job starts", || did(&root) == ["first starts"]);
    let file = running.info().clone();
    let (code, _) = raw(file.port, "POST /shutdown", &good(&file));
    assert_eq!(code, 202);
    assert!(
        !folder::lock_is_free(&root),
        "the lock is held while a job still writes to the folder"
    );
    *GATE.0.lock().unwrap() = true;
    GATE.1.notify_all();
    running.wait();

    // The first job ended, and the server let go of the folder without the other two.
    assert!(folder::lock_is_free(&root));
    assert_eq!(did(&root), ["first starts", "first ends"]);
    let rows = scheduled(&Db::open(&root).unwrap()).unwrap();
    let rows: Vec<_> = rows
        .iter()
        .map(|row| (&*row.name, &*row.state, row.last_run_at.is_some()))
        .collect();
    assert_eq!(
        rows,
        [
            ("first", "waiting", true),
            ("second", "waiting", false),
            ("third", "waiting", false)
        ]
    );

    // The next start runs the two that were left, once and in order, and not the first.
    let running = start_with(&root, vec![], jobs());
    eventually("the jobs left over run", || did(&root).len() >= 4);
    running.stop();
    assert_eq!(
        did(&root),
        ["first starts", "first ends", "second", "third"]
    );
}
