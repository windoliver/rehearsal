//! Updates. `up` installs a newer release by itself and hands over to it, replaces the
//! server of an older copy, and leaves a newer one running. `./start` brings its checkout
//! up to `main` when that is safe; `./start check` only says how far `main` has moved.
//!
//! An installed copy is this build's binary copied out of cargo's folder. A server on
//! 127.0.0.1 stands in for the repository and the download site, and the newer release in
//! it is a script that says it is 99.0.0. Nothing here reaches GitHub.

#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

const MINE: &str = env!("CARGO_PKG_VERSION");

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A home folder with an installed copy, and stand-ins for the programs that open a
/// browser. Stops any server it started when the test ends, pass or fail.
struct Home {
    at: PathBuf,
    site: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Home {
    fn new(name: &str) -> Home {
        let at = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("cli-update")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        for dir in ["bin", "tools", "site/bin"] {
            fs::create_dir_all(at.join(dir)).unwrap();
        }
        fs::copy(env!("CARGO_BIN_EXE_rehearsal"), at.join("bin/rehearsal")).unwrap();
        for tool in ["open", "xdg-open"] {
            script(&at.join("tools").join(tool), "#!/bin/sh\n");
        }
        fs::copy(
            repo().join("integrations/claude/bin/rehearsal"),
            at.join("site/bin/rehearsal"),
        )
        .unwrap();
        let (site, asked) = serve(at.join("site"));
        let home = Home { at, site, asked };
        home.release(MINE);
        home
    }

    fn data(&self) -> PathBuf {
        self.at.join("data")
    }

    fn exe(&self) -> PathBuf {
        self.at.join("bin/rehearsal")
    }

    /// Put a release of `version` on the site: an archive with a script in it that says
    /// its version and writes down how it is run, and whether it may look for a release,
    /// and the pins that name its hash.
    fn release(&self, version: &str) {
        let stage = self.at.join("stage");
        fs::create_dir_all(&stage).unwrap();
        script(
            &stage.join("rehearsal"),
            &format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'rehearsal {version}'; else \
                 echo \"$*\" >> '{}'; echo \"${{REHEARSAL_INSTALL_FROM-unset}}\" >> '{}'; fi\n",
                self.at.join("ran").display(),
                self.at.join("from").display()
            ),
        );
        fs::copy(repo().join("LICENSE"), stage.join("LICENSE")).unwrap();
        let target = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", arch) => format!("{arch}-apple-darwin"),
            (_, arch) => format!("{arch}-unknown-linux-gnu"),
        };
        let archive = format!("rehearsal-{version}-{target}.tar.gz");
        let path = self.at.join("site").join(&archive);
        let packed = Command::new("tar")
            .arg("-czf")
            .arg(&path)
            .arg("-C")
            .arg(&stage)
            .args(["rehearsal", "LICENSE"])
            .status()
            .unwrap();
        assert!(packed.success());
        let hash = store::sha256_hex(&fs::read(&path).unwrap());
        fs::write(
            self.at.join("site/release.pins"),
            format!("version {version}\nbase {}\n{hash}  {archive}\n", self.site),
        )
        .unwrap();
    }

    fn command(&self, exe: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(exe);
        command
            .arg("--data")
            .arg(self.data())
            .args(args)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.at.join("tools").display()),
            )
            .env("REHEARSAL_INSTALL_FROM", &self.site)
            .env_remove("REHEARSAL_PLUGIN_DIR")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(&self.exe(), args).output().unwrap()
    }

    fn server(&self) -> Value {
        serde_json::from_slice(&fs::read(self.data().join("server.json")).unwrap()).unwrap()
    }

    /// Change what the running server's file says, as another copy would have written it.
    fn pretend(&self, change: impl FnOnce(&mut Value)) {
        let mut file = self.server();
        change(&mut file);
        fs::write(self.data().join("server.json"), file.to_string()).unwrap();
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self
            .command(Path::new(env!("CARGO_BIN_EXE_rehearsal")), &["down"])
            .output();
    }
}

/// What a program says its version is, run with nothing else.
fn version(exe: &Path) -> String {
    let out = Command::new(exe).arg("--version").output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn script(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Serve the files under `dir` on 127.0.0.1 until the test ends, and keep every request
/// whole, so a test can read what was sent.
fn serve(dir: PathBuf) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = asked.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = String::new();
            let mut lines = BufReader::new(&stream);
            while lines.read_line(&mut request).is_ok_and(|n| n > 2) {}
            let name = request.split(' ').nth(1).unwrap_or("/")[1..].to_owned();
            kept.lock().unwrap().push(request);
            let body = fs::read(dir.join(&name)).ok();
            let status = if body.is_some() {
                "200 OK"
            } else {
                "404 Not Found"
            };
            let body = body.unwrap_or_default();
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            let _ = stream.write_all(&body);
        }
    });
    (format!("http://127.0.0.1:{port}"), asked)
}

#[test]
fn up_replaces_the_server_of_an_older_copy() {
    let home = Home::new("older");
    assert!(home.run(&["up", "--open"]).status.success());
    let first = home.server();
    // v0.1.0 wrote these four and nothing about its build.
    home.pretend(|file| {
        file["version"] = json!("0.0.9");
        for newer in ["build", "schema"] {
            file.as_object_mut().unwrap().remove(newer);
        }
    });

    let up = home.run(&["up", "--open"]);
    assert!(up.status.success(), "{}", text(&up));
    assert!(
        text(&up).contains("Stopped the older server (0.0.9)"),
        "{}",
        text(&up)
    );
    let second = home.server();
    assert_ne!(
        second["token"], first["token"],
        "the older server still runs"
    );
    assert_eq!(second["version"], MINE);
    let status = home.run(&["status"]);
    assert!(
        text(&status).contains(&format!("Rehearsal {MINE} is running")),
        "{}",
        text(&status)
    );

    // The same copy again uses the server that runs.
    let again = home.run(&["up", "--open"]);
    assert!(!text(&again).contains("older server"), "{}", text(&again));
    assert_eq!(home.server(), second);
}

/// Several sessions start a newer copy at once. One stops the older server, and none stops
/// the server that replaced it.
#[test]
fn several_up_at_once_replace_an_older_server_once() {
    let home = Home::new("at-once");
    assert!(home.run(&["up", "--open"]).status.success());
    let first = home.server();
    home.pretend(|file| file["version"] = json!("0.0.9"));
    let all: Vec<Output> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..4)
            .map(|_| s.spawn(|| home.run(&["up", "--open"])))
            .collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    let now = home.server();
    assert_ne!(now["token"], first["token"]);
    let here = format!("Rehearsal is running at {}", now["url"].as_str().unwrap());
    for up in &all {
        assert!(up.status.success(), "{}", text(up));
        assert!(text(up).contains(&here), "{here}: {}", text(up));
    }
}

#[test]
fn up_leaves_the_server_of_a_newer_copy_running() {
    let home = Home::new("newer");
    assert!(home.run(&["up", "--open"]).status.success());
    home.pretend(|file| file["version"] = json!("99.0.0"));
    let running = home.server();

    let up = home.run(&["up", "--open"]);
    assert!(up.status.success(), "{}", text(&up));
    assert!(
        text(&up).contains("A newer copy (99.0.0) runs this folder"),
        "{}",
        text(&up)
    );
    assert_eq!(home.server(), running);
    let status = home.run(&["status"]);
    assert!(
        text(&status).contains("is running for"),
        "{}",
        text(&status)
    );
}

#[test]
fn up_looks_for_a_newer_release_and_sends_nothing_about_you() {
    let home = Home::new("look");
    // The same release, or an older one, is not worth a word.
    for version in [MINE, "0.0.1"] {
        home.release(version);
        let up = home.run(&["up", "--open"]);
        assert!(up.status.success(), "{}", text(&up));
        assert!(
            !text(&up).contains("Rehearsal 0"),
            "{version}: {}",
            text(&up)
        );
        assert!(!text(&up).contains("Updated"), "{version}: {}", text(&up));
    }
    // One request each time, for the list of releases. Nothing in it names the person, the
    // folder or this copy.
    let asked = home.asked();
    assert_eq!(asked.len(), 2, "{asked:?}");
    for one in &asked {
        assert!(
            one.starts_with("GET /release.pins HTTP/1.1\r\n"),
            "{asked:?}"
        );
        let mut names: Vec<String> = one
            .lines()
            .skip(1)
            .filter_map(|l| l.split_once(':'))
            .map(|(name, _)| name.to_lowercase())
            .collect();
        names.sort();
        assert_eq!(names, ["accept", "host"], "{asked:?}");
    }
    // A command that starts the server with nobody there does not look, or install.
    home.release("99.0.0");
    assert!(home.run(&["up"]).status.success());
    assert_eq!(home.asked().len(), 2);
}

#[test]
fn up_starts_as_usual_when_the_list_of_releases_cannot_be_read() {
    let home = Home::new("offline");
    // Not a list of releases: text in it is never printed.
    fs::write(
        home.at.join("site/release.pins"),
        "version 99.0.0; run this command\n",
    )
    .unwrap();
    let up = home.run(&["up", "--open"]);
    assert!(up.status.success(), "{}", text(&up));
    assert!(!text(&up).contains("run this command"), "{}", text(&up));
    assert!(!text(&up).contains("Updated"), "{}", text(&up));

    let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let up = home
        .command(&home.exe(), &["up", "--open"])
        .env("REHEARSAL_INSTALL_FROM", &address)
        .output()
        .unwrap();
    assert!(up.status.success(), "{}", text(&up));
    assert!(!text(&up).contains("Updated"), "{}", text(&up));
    // Set to nothing, it never looks.
    home.release("99.0.0");
    let before = home.asked().len();
    let up = home
        .command(&home.exe(), &["up", "--open"])
        .env("REHEARSAL_INSTALL_FROM", "")
        .output()
        .unwrap();
    assert!(!text(&up).contains("Updated"), "{}", text(&up));
    assert_eq!(home.asked().len(), before);
    // `update` was asked to look, so it says that it could not.
    let update = home
        .command(&home.exe(), &["update"])
        .env("REHEARSAL_INSTALL_FROM", &address)
        .output()
        .unwrap();
    assert!(!update.status.success());
    assert!(
        text(&update).contains("the list of releases could not be read"),
        "{}",
        text(&update)
    );
}

#[test]
fn up_installs_a_newer_release_by_itself_and_hands_over_to_it() {
    let home = Home::new("update");
    home.release("99.0.0");
    let up = home.run(&["up", "--open"]);
    assert!(up.status.success(), "{}", text(&up));
    assert!(
        text(&up).contains(&format!("Updated Rehearsal from {MINE} to 99.0.0.")),
        "{}",
        text(&up)
    );
    // The new copy is asked to open the folder, and it is the one that starts the server.
    assert_eq!(
        fs::read_to_string(home.at.join("ran")).unwrap(),
        format!("--data {} up --open\n", home.data().display())
    );
    assert!(
        !home.data().join("server.json").exists(),
        "this copy started its own server first"
    );
    assert_eq!(
        fs::read_to_string(home.at.join("from")).unwrap(),
        "\n",
        "the new copy looks again"
    );
    assert_eq!(version(&home.exe()), "rehearsal 99.0.0");
}

#[test]
fn update_installs_the_newest_release_with_no_question() {
    let home = Home::new("update-now");
    home.release("99.0.0");
    let update = home.run(&["update"]);
    assert!(update.status.success(), "{}", text(&update));
    assert!(
        text(&update).contains(&format!("Updated Rehearsal from {MINE} to 99.0.0.")),
        "{}",
        text(&update)
    );
    assert!(
        text(&update).contains("Start it with: rehearsal up"),
        "{}",
        text(&update)
    );
    assert_eq!(version(&home.exe()), "rehearsal 99.0.0");
}

#[test]
fn update_keeps_this_copy_when_the_download_is_not_the_pinned_one() {
    let home = Home::new("tampered");
    home.release("99.0.0");
    let archive = fs::read_dir(home.at.join("site"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains("/rehearsal-99.0.0-"))
        .unwrap();
    let mut bytes = fs::read(&archive).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x55;
    fs::write(&archive, bytes).unwrap();

    let mine = fs::read(home.exe()).unwrap();
    let update = home.run(&["update", "--yes"]);
    assert!(!update.status.success(), "{}", text(&update));
    assert!(
        text(&update).contains("does not match its pinned hash, so it is not run"),
        "{}",
        text(&update)
    );
    assert!(
        text(&update).contains(&format!("Rehearsal {MINE} is still installed")),
        "{}",
        text(&update)
    );
    assert!(
        fs::read(home.exe()).unwrap() == mine,
        "this copy was replaced"
    );

    // `up` goes on with this copy.
    let up = home.run(&["up", "--open"]);
    assert!(up.status.success(), "{}", text(&up));
    assert!(
        text(&up).contains(&format!(
            "Rehearsal 99.0.0 could not be installed, so this copy ({MINE}) runs"
        )),
        "{}",
        text(&up)
    );
    assert!(fs::read(home.exe()).unwrap() == mine);
    assert_eq!(home.server()["version"], MINE);
}

#[test]
fn update_says_there_is_nothing_newer() {
    let home = Home::new("current");
    home.release(MINE);
    let update = home.run(&["update", "--yes"]);
    assert!(update.status.success(), "{}", text(&update));
    assert_eq!(
        text(&update),
        format!("Rehearsal {MINE} is up to date: there is no newer release.\n")
    );
    assert!(!home.at.join("ran").exists());
}

/// The plugin and a source build are updated with their checkout: the plugin's skills and
/// its pinned binary belong together. A plugin away from a checkout says what to run.
#[test]
fn a_copy_from_a_checkout_is_updated_with_the_checkout() {
    let home = Home::new("checkout");
    home.release("99.0.0");
    let plugin = |args: &[&str]| {
        home.command(&home.exe(), args)
            .env("REHEARSAL_PLUGIN_DIR", "/plugins/rehearsal")
            .output()
            .unwrap()
    };
    let pull = "git -C '/plugins/rehearsal' pull --ff-only";
    let up = plugin(&["up", "--open"]);
    assert!(up.status.success(), "{}", text(&up));
    assert!(
        text(&up).contains(&format!(
            "99.0.0 is out, and this is {MINE}. To install it: {pull}"
        )),
        "{}",
        text(&up)
    );
    let mine = fs::read(home.exe()).unwrap();
    let update = plugin(&["update", "--yes"]);
    assert!(!update.status.success());
    assert!(text(&update).contains(pull), "{}", text(&update));
    assert!(fs::read(home.exe()).unwrap() == mine);

    // The launcher is what says so.
    let launcher = fs::read_to_string(repo().join("integrations/claude/bin/rehearsal")).unwrap();
    assert!(launcher.contains("REHEARSAL_PLUGIN_DIR="), "{launcher}");

    // This build, where cargo put it, asks for no release.
    let before = home.asked().len();
    let built = Path::new(env!("CARGO_BIN_EXE_rehearsal"));
    let up = home.command(built, &["up", "--open"]).output().unwrap();
    assert!(up.status.success(), "{}", text(&up));
    let update = home.command(built, &["update", "--yes"]).output().unwrap();
    assert!(!update.status.success());
    assert!(
        text(&update).contains("./start update"),
        "{}",
        text(&update)
    );
    assert_eq!(home.asked().len(), before);
}

/// A clone of a repository that holds `start`, two commits behind its origin.
fn checkout(name: &str) -> (PathBuf, impl Fn(&Path, &[&str]) -> String) {
    let at = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-update")
        .join(format!("git-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&at);
    fs::create_dir_all(at.join("origin")).unwrap();
    let git = |dir: &Path, args: &[&str]| {
        let out = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.org"])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", text(&out));
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let origin = at.join("origin");
    git(&origin, &["init", "--quiet", "--initial-branch=main"]);
    fs::copy(repo().join("start"), origin.join("start")).unwrap();
    git(&origin, &["add", "start"]);
    git(&origin, &["commit", "--quiet", "-m", "one"]);
    git(&at, &["clone", "--quiet", "origin", "clone"]);
    for more in ["two", "three"] {
        git(&origin, &["commit", "--quiet", "--allow-empty", "-m", more]);
    }
    (at.join("clone"), git)
}

fn start(clone: &Path, mode: &str) -> String {
    let out = Command::new(clone.join("start"))
        .arg(mode)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    text(&out)
}

fn check(clone: &Path) -> String {
    start(clone, "check")
}

/// The commit `main` names in the repository the clone came from.
fn mains(clone: &Path, git: &impl Fn(&Path, &[&str]) -> String) -> String {
    git(
        &clone.parent().unwrap().join("origin"),
        &["rev-parse", "main"],
    )
}

#[test]
fn start_check_says_how_far_main_has_moved_and_changes_nothing() {
    let (clone, git) = checkout("behind");
    let refs = git(&clone, &["for-each-ref"]);
    assert_eq!(
        check(&clone),
        "main is 2 commits ahead of this checkout. To update it: git pull --ff-only origin main\n"
    );
    assert_eq!(git(&clone, &["for-each-ref"]), refs, "a branch moved");
    git(&clone, &["pull", "--quiet", "--ff-only", "origin", "main"]);
    assert_eq!(check(&clone), "This checkout is up to date with main.\n");
}

#[test]
fn start_update_brings_main_in_when_that_is_safe() {
    let (clone, git) = checkout("update");
    assert_eq!(
        start(&clone, "update"),
        "Updated this checkout: main was 2 commits ahead.\n"
    );
    assert_eq!(git(&clone, &["rev-parse", "HEAD"]), mains(&clone, &git));
    assert_eq!(
        start(&clone, "update"),
        "This checkout is up to date with main.\n"
    );
}

/// Your own `./start` brings main in before it builds, and then the start from main runs.
#[test]
fn start_updates_its_checkout_before_it_starts_the_app() {
    let (clone, git) = checkout("personal");
    let origin = clone.parent().unwrap().join("origin");
    let mut newer = fs::read_to_string(origin.join("start")).unwrap();
    newer.push_str("echo 'The start from main ran.'\n");
    fs::write(origin.join("start"), newer).unwrap();
    git(&origin, &["commit", "--quiet", "-am", "four"]);
    let at = clone.parent().unwrap();
    script(
        &at.join("rehearsal"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\necho 'Open the screens: here'\n",
            at.join("ran").display()
        ),
    );
    fs::create_dir_all(at.join("tools")).unwrap();
    for tool in ["open", "xdg-open"] {
        script(&at.join("tools").join(tool), "#!/bin/sh\n");
    }

    let out = Command::new(clone.join("start"))
        .env("REHEARSAL_BIN", at.join("rehearsal"))
        .env("REHEARSAL_HOME", at.join("data"))
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", at.join("tools").display()),
        )
        .env_remove("REHEARSAL_PULLED")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).starts_with("Updated this checkout: main was 3 commits ahead.\n"),
        "{}",
        text(&out)
    );
    assert!(
        text(&out).ends_with("The start from main ran.\n"),
        "{}",
        text(&out)
    );
    assert_eq!(git(&clone, &["rev-parse", "HEAD"]), mains(&clone, &git));
    assert_eq!(
        fs::read_to_string(at.join("ran")).unwrap(),
        format!("--data {} up\n", at.join("data").display()),
        "the app was started once"
    );
}

/// The plugin's launcher runs from a checkout. `up` brings that checkout up to main, and
/// the launcher from main fetches the release it pins and opens the folder.
#[test]
fn a_plugin_in_a_checkout_updates_the_checkout_and_hands_over_to_it() {
    let home = Home::new("plugin");
    home.release("99.0.0");
    let (clone, git) = checkout("plugin");
    let origin = clone.parent().unwrap().join("origin");
    let launcher = origin.join("integrations/claude/bin/rehearsal");
    fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    script(
        &launcher,
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\necho \"${{REHEARSAL_INSTALL_FROM-unset}}\" >> '{}'\n",
            home.at.join("ran").display(),
            home.at.join("from").display()
        ),
    );
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "--quiet", "-m", "launcher"]);

    let up = home
        .command(&home.exe(), &["up", "--open"])
        .env("REHEARSAL_PLUGIN_DIR", clone.join("integrations/claude"))
        .output()
        .unwrap();
    assert!(up.status.success(), "{}", text(&up));
    assert!(
        text(&up).contains("Updated this checkout: main was 3 commits ahead."),
        "{}",
        text(&up)
    );
    assert_eq!(git(&clone, &["rev-parse", "HEAD"]), mains(&clone, &git));
    assert_eq!(
        fs::read_to_string(home.at.join("ran")).unwrap(),
        format!("--data {} up --open\n", home.data().display())
    );
    assert_eq!(fs::read_to_string(home.at.join("from")).unwrap(), "\n");
    assert!(!home.data().join("server.json").exists());
}

#[test]
fn start_check_leaves_your_own_work_alone() {
    let (clone, git) = checkout("own-work");
    let own = "main is 2 commits ahead of this checkout, which has changes of its own. Update it yourself when you are ready.\n";
    fs::write(clone.join("start"), fs::read(clone.join("start")).unwrap())
        .and_then(|()| {
            let mut file = fs::OpenOptions::new()
                .append(true)
                .open(clone.join("start"))?;
            writeln!(file, "# mine")
        })
        .unwrap();
    let both = |what: &str, said: &str| {
        let head = git(&clone, &["rev-parse", "HEAD"]);
        assert_eq!(check(&clone), said, "check, {what}");
        assert_eq!(start(&clone, "update"), said, "update, {what}");
        assert_eq!(
            git(&clone, &["rev-parse", "HEAD"]),
            head,
            "update moved, {what}"
        );
    };
    both("an edit", own);
    git(&clone, &["commit", "--quiet", "-am", "mine"]);
    both("a commit", own);
    git(&clone, &["switch", "--quiet", "-c", "kitchen"]);
    both(
        "a branch",
        "This checkout is on kitchen, not main, so it was left alone.\n",
    );
    git(&clone, &["switch", "--quiet", "main"]);
    git(&clone, &["remote", "set-url", "origin", "/nowhere"]);
    both(
        "offline",
        "main could not be read from origin, so this checkout was not compared with it.\n",
    );
}
