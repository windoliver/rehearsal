//! End to end, with the real `rehearsal` binary: `up` from several sessions at once,
//! `down` against a live and a stale server, `status` and `set`.
//!
//! Every test runs on its own data folder and stops any server it started, through
//! `rehearsal down`, even when it fails.

use std::fs;
use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kernel::nouns::Time;
use schedule::{Jobs, PAUSE_AFTER, RETRY_AFTER, Scheduler, snapshot};
use server::folder;
use store::Db;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// Runs a program to its end and returns what it printed. The output goes to files, not
/// pipes: on macOS a pipe made on one thread can leak into a child spawned at that moment
/// on another. A server that `up` leaves running then keeps a copy of some other call's
/// pipe open, and reading that pipe to its end would wait as long as the server runs.
fn run(command: &mut Command) -> Output {
    let dir = scratch("output");
    fs::create_dir_all(&dir).unwrap();
    let (stdout, stderr) = (dir.join("stdout"), dir.join("stderr"));
    let status = command
        .stdin(Stdio::null())
        .stdout(fs::File::create(&stdout).unwrap())
        .stderr(fs::File::create(&stderr).unwrap())
        .status()
        .expect("the program runs");
    let out = Output {
        status,
        stdout: fs::read(&stdout).unwrap(),
        stderr: fs::read(&stderr).unwrap(),
    };
    let _ = fs::remove_dir_all(&dir);
    out
}

fn rehearsal(root: &Path, args: &[&str]) -> Output {
    run(Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args))
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Stops any server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        Folder(scratch(name))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"]);
    }
}

/// The server processes running on this folder, from the process list.
fn servers(root: &Path) -> usize {
    let out = run(Command::new("ps").args(["-ax", "-o", "command="]));
    let marker = root.display().to_string();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| line.contains(&marker) && line.contains(" serve"))
        .count()
}

fn eventually(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn url_in(out: &Output) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .split_whitespace()
        .find(|w| w.starts_with("http://127.0.0.1:"))
        .unwrap_or_else(|| panic!("no URL in {stdout:?}"))
        .to_owned()
}

#[test]
fn four_up_at_once_leave_one_server_and_down_stops_it() {
    let folder = Folder::new("four");
    let root = folder.0.clone();

    let launches: Vec<_> = (0..4)
        .map(|_| {
            let root = root.clone();
            std::thread::spawn(move || rehearsal(&root, &["up"]))
        })
        .collect();
    let outs: Vec<Output> = launches.into_iter().map(|h| h.join().unwrap()).collect();
    for out in &outs {
        assert!(out.status.success(), "{}", text(out));
    }
    let urls: Vec<String> = outs.iter().map(url_in).collect();
    assert!(
        urls.iter().all(|u| *u == urls[0]),
        "one server, one URL: {urls:?}"
    );
    eventually("the losers exit", || servers(&root) == 1);

    let file = folder::read_server_file(&root).expect("server.json");
    assert_eq!(file.url, urls[0]);
    assert!(server::client::healthy(&file));
    assert!(!folder::lock_is_free(&root));

    // `up` again reuses it.
    let again = rehearsal(&root, &["up"]);
    assert!(again.status.success(), "{}", text(&again));
    assert_eq!(url_in(&again), urls[0]);
    assert_eq!(servers(&root), 1);

    let down = rehearsal(&root, &["down"]);
    assert!(down.status.success(), "{}", text(&down));
    assert!(text(&down).contains("Stopped"), "{}", text(&down));
    eventually("the server process ends", || servers(&root) == 0);
    assert!(!root.join(folder::SERVER_FILE).exists());
    assert!(folder::lock_is_free(&root));
}

/// What a leak does, made certain: `up` gets a copy of its own output as descriptor 3, and
/// the server it starts inherits it and keeps it open. Reading `up` must still end.
#[test]
fn reading_up_to_the_end_does_not_wait_for_the_server_it_started() {
    let folder = Folder::new("held");
    let up = run(Command::new("/bin/sh")
        .args(["-c", r#"exec "$0" --data "$1" up 3>&1"#])
        .arg(env!("CARGO_BIN_EXE_rehearsal"))
        .arg(&folder.0));
    assert!(up.status.success(), "{}", text(&up));
    url_in(&up);
}

#[test]
fn down_against_a_stale_server_json_deletes_it_and_signals_nothing() {
    let folder = Folder::new("stale");
    let root = folder.0.clone();
    fs::create_dir_all(&root).unwrap();

    // The dead server's process id now belongs to another program, and its port too.
    let mut stranger = Command::new("sleep").arg("30").spawn().unwrap();
    let port_taker = TcpListener::bind("127.0.0.1:0").unwrap();
    port_taker.set_nonblocking(true).unwrap();
    let port = port_taker.local_addr().unwrap().port();
    let stale = serde_json::json!({
        "port": port,
        "url": format!("http://127.0.0.1:{port}/"),
        "token": "ab".repeat(32),
        "version": "0.0.9",
        "pid": stranger.id(),
    });
    fs::write(root.join(folder::SERVER_FILE), stale.to_string()).unwrap();

    let down = rehearsal(&root, &["down"]);
    assert!(down.status.success(), "{}", text(&down));
    assert!(text(&down).contains("stale"), "{}", text(&down));
    assert!(
        !root.join(folder::SERVER_FILE).exists(),
        "the stale file is deleted"
    );

    std::thread::sleep(Duration::from_millis(200));
    assert!(
        stranger.try_wait().unwrap().is_none(),
        "the process with the old id lives"
    );
    match port_taker.accept() {
        Err(e) if e.kind() == ErrorKind::WouldBlock => {}
        other => panic!("down must not reach the old port: {other:?}"),
    }
    stranger.kill().unwrap();
    stranger.wait().unwrap();
}

#[test]
fn status_says_whether_a_server_runs_its_url_and_version() {
    let folder = Folder::new("status");
    let root = folder.0.clone();

    let before = rehearsal(&root, &["status"]);
    assert!(before.status.success(), "{}", text(&before));
    assert!(
        text(&before).contains("No server is running"),
        "{}",
        text(&before)
    );

    let up = rehearsal(&root, &["up"]);
    assert!(up.status.success(), "{}", text(&up));
    let url = url_in(&up);
    let during = rehearsal(&root, &["status"]);
    let shown = text(&during);
    assert!(during.status.success(), "{shown}");
    assert!(shown.contains(&url), "{shown}");
    assert!(shown.contains(env!("CARGO_PKG_VERSION")), "{shown}");
    assert!(
        shown.contains("snapshot"),
        "the scheduled jobs are listed: {shown}"
    );
}

#[test]
fn a_job_paused_after_three_failures_shows_in_status_and_up_does_not_run_it() {
    let folder = Folder::new("paused");
    let root = folder.0.clone();
    let t0 = Time::parse("2026-12-01T09:00:00Z").unwrap();
    {
        // Three snapshot runs that each find their file already there.
        let db = Db::create(&root).unwrap();
        let scheduler = Scheduler::new(Jobs::new(vec![snapshot::module()]).unwrap());
        scheduler.start(&db, t0).unwrap();
        let mut at = t0;
        for _ in 0..PAUSE_AFTER {
            let name = format!("{}.db", at.to_string().replace(':', "-"));
            fs::write(
                root.join(store::folder::SNAPSHOTS).join(name),
                b"in the way",
            )
            .unwrap();
            scheduler.run_due(&db, at).unwrap();
            at = at.plus(RETRY_AFTER);
        }
        assert_eq!(scheduler.list(&db).unwrap()[0].state, "paused");
    }

    let up = rehearsal(&root, &["up"]);
    assert!(up.status.success(), "{}", text(&up));
    let status = rehearsal(&root, &["status"]);
    let shown = text(&status);
    assert!(shown.contains("Paused"), "{shown}");
    assert!(shown.contains("snapshot"), "{shown}");
    assert!(
        shown.contains("there is already a snapshot at 2026-12-01T09:20:00Z"),
        "{shown}"
    );

    let down = rehearsal(&root, &["down"]);
    assert!(down.status.success(), "{}", text(&down));
    let db = Db::open(&root).unwrap();
    let scheduler = Scheduler::new(Jobs::new(vec![snapshot::module()]).unwrap());
    let row = &scheduler.list(&db).unwrap()[0];
    assert_eq!(
        (row.state.as_str(), row.fails),
        ("paused", 3),
        "it did not run again"
    );
}

#[test]
fn set_with_an_unknown_key_changes_nothing_and_exits_non_zero() {
    let folder = Folder::new("set");
    let root = folder.0.clone();
    let path = root.join(folder::SETTINGS_FILE);

    let out = rehearsal(&root, &["set", "advisor.daily_limt", "5"]);
    assert!(!out.status.success());
    assert!(text(&out).contains("advisor.daily_limt"), "{}", text(&out));
    assert!(!path.exists(), "no file is made");

    let out = rehearsal(&root, &["set", "advisor.daily_limit", "5"]);
    assert!(out.status.success(), "{}", text(&out));
    let written = fs::read(&path).unwrap();
    assert!(String::from_utf8_lossy(&written).contains("daily_limit = 5"));

    for args in [
        &["set", "handoff.unknown", "on"][..],
        &["set", "advisor.daily_limit", "lots"],
        &["set", "advisor.daily_limit"],
    ] {
        let out = rehearsal(&root, args);
        assert!(!out.status.success(), "{args:?}: {}", text(&out));
        assert_eq!(
            fs::read(&path).unwrap(),
            written,
            "{args:?} changed nothing"
        );
    }
}

#[test]
fn up_refuses_a_damaged_database_and_says_why() {
    let folder = Folder::new("damaged");
    let root = folder.0.clone();
    drop(Db::create(&root).unwrap());
    let db = root.join(store::folder::DB_FILE);
    let mut bytes = fs::read(&db).unwrap();
    for b in bytes.iter_mut().skip(4096) {
        *b = 0x5a;
    }
    fs::write(&db, &bytes).unwrap();

    let up = rehearsal(&root, &["up"]);
    assert!(!up.status.success());
    assert!(text(&up).contains("integrity check"), "{}", text(&up));
    assert_eq!(servers(&root), 0);
    assert!(!root.join(folder::SERVER_FILE).exists());
}

#[test]
fn the_commands_of_the_server_shell_are_listed_and_an_unknown_one_is_refused() {
    let folder = Folder::new("help");
    let out = rehearsal(&folder.0, &["help"]);
    assert!(out.status.success(), "{}", text(&out));
    let shown = text(&out);
    for command in ["up", "down", "status", "set"] {
        assert!(
            shown.lines().any(|l| l.trim_start().starts_with(command)),
            "{command} in {shown}"
        );
    }
    assert!(
        !shown.lines().any(|l| l.trim_start().starts_with("serve")),
        "the detached server's own command is not listed: {shown}"
    );

    let out = rehearsal(&folder.0, &["fly"]);
    assert!(!out.status.success());
    assert!(text(&out).contains("fly"), "{}", text(&out));
}

#[test]
fn slash_prefix_uses_the_existing_registry_and_only_changes_the_command() {
    let root = scratch("slash");
    for name in [
        "status",
        "intake",
        "methods",
        "context",
        "simulate",
        "recommend",
        "rehearse",
        "ledger",
    ] {
        let ordinary = rehearsal(&root, &[name, "--help"]);
        let slash = rehearsal(&root, &[&format!("/{name}"), "--help"]);
        assert!(slash.status.success(), "{}", text(&slash));
        assert_eq!(text(&ordinary), text(&slash));
    }
    let help = rehearsal(&root, &["/"]);
    assert!(help.status.success() && text(&help).contains("/context"));
    assert!(!rehearsal(&root, &["//status"]).status.success());
    assert!(!rehearsal(&root, &["/tmp/status"]).status.success());
    assert!(!root.exists());
}
