//! Package 6.3, done when 2: a fresh machine goes from download to Today with no other
//! install. `release/build` packs the binary (unsigned: signing needs a release
//! identity), a server on 127.0.0.1 stands in for the download site, and the Claude
//! Code plugin's launcher runs on an empty home folder with only the system's own
//! tools on PATH. It fetches the archive, checks its pinned hash, and its `up` serves
//! Today. An archive that does not match its pinned hash is never run. `install.sh` puts
//! the same checked binary in `~/.local/bin`.
//!
//! Keys are files: cargo sets `$REHEARSAL_KEYCHAIN`, so nothing touches this computer's
//! keychain. Needs the screens built first (web/dist), as the binary embeds them.

#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

mod machine;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-release")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Serve the files of `dir` over HTTP on 127.0.0.1, one request at a time, until the
/// test ends. Returns the base address.
fn serve(dir: PathBuf) -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut line = String::new();
            if BufReader::new(&stream).read_line(&mut line).is_err() {
                continue;
            }
            let name = line
                .split(' ')
                .nth(1)
                .unwrap_or("/")
                .trim_start_matches('/');
            let found = (!name.contains('/') && !name.is_empty())
                .then(|| fs::read(dir.join(name)).ok())
                .flatten();
            let _ = match found {
                Some(body) => stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .and_then(|()| stream.write_all(&body)),
                None => stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ),
            };
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// One GET. Returns the status, the head and the body.
fn get(port: u16, path: &str, cookie: Option<&str>) -> (u16, String, Vec<u8>) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    req.push_str("Connection: close\r\n\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head, raw[split + 4..].to_vec())
}

/// The plugin, as a download leaves it, with its hashes pinned by `release/build`.
struct Release {
    plugin: PathBuf,
    archives: PathBuf,
}

fn release(at: &Path) -> Release {
    let plugin = at.join("plugin");
    let archives = at.join("archives");
    fs::create_dir_all(plugin.join("bin")).unwrap();
    let src = repo().join("integrations/claude");
    fs::copy(src.join("bin/rehearsal"), plugin.join("bin/rehearsal")).unwrap();
    let out = Command::new(repo().join("release/build"))
        .args(["--unsigned", "--binary", env!("CARGO_BIN_EXE_rehearsal")])
        .arg("--out")
        .arg(&archives)
        .arg("--pins")
        .arg(plugin.join("release.pins"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    named_for(&plugin.join("release.pins"), &archives, &machine::target());
    Release { plugin, archives }
}

/// `release/build` names the archive after the host of the `rustc` on PATH, which is
/// right on a release machine, and these tests hold it to that: the name must be the one
/// the launcher asks for on this machine. The one exception is Rosetta (issue 325,
/// sentence 3): there cargo, this test and the binary can all be x86_64 on an Apple
/// Silicon Mac, whose launcher rightly asks for the Apple Silicon archive. Only then is
/// the archive renamed, with its pinned hash unchanged; the x86_64 binary in it still runs.
fn named_for(pins: &Path, archives: &Path, target: &str) {
    let pinned = fs::read_to_string(pins).unwrap();
    let version = pinned
        .lines()
        .find_map(|l| l.strip_prefix("version "))
        .unwrap();
    let name = |target: &str| format!("rehearsal-{version}-{target}.tar.gz");
    let want = name(target);
    let built = pinned
        .lines()
        .find_map(|l| l.split_once("  ").map(|(_, name)| name.to_owned()))
        .unwrap();
    if built == want {
        return;
    }
    assert!(
        built == name("x86_64-apple-darwin") && target == "aarch64-apple-darwin",
        "release/build named the archive {built}, and the launcher here asks for {want}"
    );
    fs::rename(archives.join(&built), archives.join(&want)).unwrap();
    for file in [pins.to_path_buf(), archives.join("SHA256SUMS")] {
        let was = fs::read_to_string(&file).unwrap();
        fs::write(
            &file,
            was.replace(&format!("  {built}"), &format!("  {want}")),
        )
        .unwrap();
    }
}

/// The launcher, as a fresh machine runs it: an empty home folder, the system's own
/// tools only, and the download site at `site`.
fn launcher(r: &Release, home: &Path, site: &str, args: &[&str]) -> Output {
    Command::new(r.plugin.join("bin/rehearsal"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("CLAUDE_PLUGIN_DATA", home.join("plugin-data"))
        .env("REHEARSAL_RELEASE_URL", site)
        .env("REHEARSAL_KEYCHAIN", home.join("keychain"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn from_download_to_today_with_nothing_else_installed() {
    let at = scratch("fresh");
    let r = release(&at);
    let pins = fs::read_to_string(r.plugin.join("release.pins")).unwrap();
    let pinned = pins.lines().filter(|l| l.contains(".tar.gz")).count();
    assert_eq!(pinned, 1, "{pins}");
    let site = serve(r.archives.clone());
    let home = at.join("home");
    fs::create_dir_all(&home).unwrap();

    let up = launcher(&r, &home, &site, &["up"]);
    // Stops the server this test started, pass or fail: the binary it fetched, over
    // the server's own port.
    struct Down(PathBuf, PathBuf);
    impl Drop for Down {
        fn drop(&mut self) {
            let _ = Command::new(&self.0)
                .arg("--data")
                .arg(&self.1)
                .arg("down")
                .env("REHEARSAL_KEYCHAIN", self.1.with_file_name("keychain"))
                .output();
        }
    }
    let fetched = walk(&home.join("plugin-data"))
        .into_iter()
        .find(|p| p.ends_with("rehearsal"));
    let _down = fetched.map(|bin| Down(bin, home.join("Rehearsal")));
    assert!(up.status.success(), "{}", text(&up));
    let license = walk(&home.join("plugin-data"))
        .into_iter()
        .find(|p| p.ends_with("LICENSE"))
        .expect("the plugin installation must include the Apache license");
    assert_eq!(
        fs::read(license).unwrap(),
        fs::read(repo().join("LICENSE")).unwrap()
    );
    let said = text(&up);
    // The archive for this machine as it is now, not for the target this test was built for.
    let version = pins
        .lines()
        .find_map(|l| l.strip_prefix("version "))
        .unwrap();
    let archive = format!("rehearsal-{version}-{}.tar.gz", machine::target());
    assert!(said.contains(&format!("fetching {archive}")), "{said}");
    let link = said
        .lines()
        .find_map(|l| l.strip_prefix("Open the screens: "))
        .unwrap_or_else(|| panic!("no link in {said}"))
        .to_owned();
    // Its data is under the new home folder, encrypted with a key of its own.
    assert!(home.join("Rehearsal/rehearsal.db").is_file());
    assert_eq!(fs::read_dir(home.join("keychain")).unwrap().count(), 1);

    let port: u16 = link
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.split('/').next())
        .unwrap()
        .parse()
        .unwrap();
    let token = link.split("token=").nth(1).unwrap();
    let (code, head, _) = get(port, &format!("/?token={token}"), None);
    assert_eq!(code, 303, "{head}");
    let cookie = head
        .split("\r\n")
        .find_map(|l| {
            l.strip_prefix("set-cookie: ")
                .or_else(|| l.strip_prefix("Set-Cookie: "))
        })
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let (code, _, page) = get(port, "/today", Some(&cookie));
    assert_eq!(code, 200);
    let page = String::from_utf8_lossy(&page);
    assert!(page.contains(r#"content="live""#), "{page}");
    assert!(page.contains("today"), "{page}");
    let (code, _, view) = get(port, "/view/today", Some(&cookie));
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&view));

    // A second run uses the binary it fetched: nothing is fetched again.
    let again = launcher(&r, &home, &site, &["down"]);
    assert!(again.status.success(), "{}", text(&again));
    assert!(!text(&again).contains("fetching"), "{}", text(&again));
}

#[test]
fn an_archive_that_does_not_match_its_pinned_hash_is_never_run() {
    let at = scratch("tampered");
    let r = release(&at);
    tamper(&r);
    let site = serve(r.archives.clone());
    let home = at.join("home");
    fs::create_dir_all(&home).unwrap();

    let out = launcher(&r, &home, &site, &["up"]);
    assert!(!out.status.success());
    assert!(
        text(&out).contains("does not match its pinned hash, so it is not run"),
        "{}",
        text(&out)
    );
    let installed: Vec<_> = walk(&home.join("plugin-data"));
    assert!(
        installed.iter().all(|p| !p.ends_with("rehearsal")),
        "nothing was installed: {installed:?}"
    );
    assert!(!home.join("Rehearsal").exists(), "nothing ran");
}

/// `install.sh` as a fresh machine runs it: an empty home folder and the system's own
/// tools only. The plugin's folder stands in for the repository, `site` for the download.
fn installer(r: &Release, home: &Path, site: &str) -> Output {
    Command::new("/bin/sh")
        .arg(repo().join("install.sh"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env(
            "REHEARSAL_INSTALL_FROM",
            format!("file://{}", r.plugin.canonicalize().unwrap().display()),
        )
        .env("REHEARSAL_RELEASE_URL", site)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn the_installer_keeps_the_checked_binary_when_an_update_does_not_match() {
    let at = scratch("installer");
    let r = release(&at);
    let home = at.join("home");
    fs::create_dir_all(&home).unwrap();
    let site = serve(r.archives.clone());
    let bin = home.join(".local/bin/rehearsal");

    let out = installer(&r, &home, &site);
    assert!(out.status.success(), "{}", text(&out));
    // Nothing else is left in the home folder, and no data folder is made.
    assert_eq!(walk(&home), [bin.clone()]);
    let run = Command::new(&bin).arg("--version").output().unwrap();
    assert!(text(&run).starts_with("rehearsal "), "{}", text(&run));
    // The folder is not on PATH, so it says how to put it there.
    assert!(
        text(&out).contains(&format!(
            "export PATH=\"{}:$PATH\"",
            home.join(".local/bin").display()
        )),
        "{}",
        text(&out)
    );

    // The same command updates it, unless the download is not the pinned one.
    tamper(&r);
    fs::write(&bin, "the installed binary").unwrap();
    let out = installer(&r, &home, &site);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("does not match its pinned hash, so it is not run"),
        "{}",
        text(&out)
    );
    assert_eq!(walk(&home), [bin.clone()]);
    assert_eq!(fs::read_to_string(&bin).unwrap(), "the installed binary");
}

/// The download site serves a different archive under the same name.
fn tamper(r: &Release) {
    let archive = fs::read_dir(&r.archives)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().ends_with(".tar.gz"))
        .unwrap();
    let mut bytes = fs::read(&archive).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x55;
    fs::write(&archive, bytes).unwrap();
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// First run in one chat, sentence 7: on macOS `~/Rehearsal` is the same folder as a
/// checkout cloned to `~/rehearsal`. With no `--data` and no `$REHEARSAL_HOME`, the
/// binary keeps its data out of a checkout and uses `~/.rehearsal`, as `./start` does.
#[test]
fn the_default_folder_is_never_a_checkout() {
    let home = scratch("default-folder");
    let down = || {
        let out = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("down")
            .env_clear()
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .env("REHEARSAL_KEYCHAIN", home.join("keychain"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let says = |folder: &str| {
        format!(
            "No server is running for {}.\n",
            home.join(folder).display()
        )
    };
    assert_eq!(down(), says("Rehearsal"), "an empty home uses ~/Rehearsal");
    fs::create_dir_all(home.join("Rehearsal/.git")).unwrap();
    assert_eq!(down(), says(".rehearsal"), "a checkout there is left alone");
    // A worktree's `.git` is a file.
    fs::remove_dir_all(home.join("Rehearsal/.git")).unwrap();
    fs::write(home.join("Rehearsal/.git"), "gitdir: elsewhere\n").unwrap();
    assert_eq!(down(), says(".rehearsal"), "a worktree there is left alone");
}

/// The archive the plugin's launcher asks for on a machine that `uname` and `sysctl`
/// describe. Both are stand-ins put first on PATH; the pins name no archive, so the
/// launcher stops before fetching and says which one it wanted.
fn archive_for(name: &str, os: &str, arch: &str, translated: Option<&str>) -> String {
    let at = scratch(name);
    let fake = at.join("fake");
    fs::create_dir_all(at.join("plugin/bin")).unwrap();
    fs::create_dir_all(&fake).unwrap();
    let src = repo().join("integrations/claude/bin/rehearsal");
    fs::copy(&src, at.join("plugin/bin/rehearsal")).unwrap();
    fs::write(at.join("plugin/release.pins"), "version 0.0.0\nbase \n").unwrap();
    let script = |file: &str, body: String| {
        use std::os::unix::fs::PermissionsExt;
        let path = fake.join(file);
        fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    script(
        "uname",
        format!("case $1 in -s) echo {os} ;; -m) echo {arch} ;; *) exit 1 ;; esac\n"),
    );
    // `None` is a machine with no such name, as an Intel Mac may have; any other name is
    // unknown too. With `-n` only the value is printed.
    let known = match translated {
        Some(v) => format!(
            "*sysctl.proc_translated*) case $1 in -n) echo {v} ;; \
             *) echo 'sysctl.proc_translated: {v}' ;; esac ;;\n"
        ),
        None => String::new(),
    };
    script(
        "sysctl",
        format!(
            "case \"$*\" in\n{known}*) echo \"sysctl: unknown oid '$*'\" >&2; exit 1 ;;\nesac\n"
        ),
    );
    let home = at.join("home");
    fs::create_dir_all(&home).unwrap();
    let out = Command::new(at.join("plugin/bin/rehearsal"))
        .arg("--version")
        .env_clear()
        .env("HOME", &home)
        .env("PATH", format!("{}:/usr/bin:/bin", fake.display()))
        .env("CLAUDE_PLUGIN_DATA", home.join("plugin-data"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", text(&out));
    // One line, and nothing from `sysctl`: a machine that does not know the name hears
    // nothing of it.
    let said = text(&out);
    let archive = said
        .strip_prefix("rehearsal: no hash is pinned for ")
        .and_then(|rest| rest.strip_suffix(", so nothing is fetched.\n"))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(!archive.contains('\n'), "{said}");
    archive.to_owned()
}

/// Issue 325, sentence 1: a shell translated by Rosetta on Apple Silicon says
/// `x86_64`, and the launcher still asks for the Apple Silicon archive.
#[test]
fn a_translated_shell_on_apple_silicon_gets_the_apple_silicon_archive() {
    assert_eq!(
        archive_for("rosetta", "Darwin", "x86_64", Some("1")),
        "rehearsal-0.0.0-aarch64-apple-darwin.tar.gz"
    );
    assert_eq!(
        archive_for("apple-silicon", "Darwin", "arm64", Some("0")),
        "rehearsal-0.0.0-aarch64-apple-darwin.tar.gz"
    );
}

/// Issue 325, sentence 2: an Intel Mac, which has no such name or answers 0, still gets
/// the Intel archive.
#[test]
fn an_intel_mac_still_gets_the_intel_archive() {
    assert_eq!(
        archive_for("intel", "Darwin", "x86_64", None),
        "rehearsal-0.0.0-x86_64-apple-darwin.tar.gz"
    );
    assert_eq!(
        archive_for("intel-untranslated", "Darwin", "x86_64", Some("0")),
        "rehearsal-0.0.0-x86_64-apple-darwin.tar.gz"
    );
    assert_eq!(
        archive_for("linux", "Linux", "x86_64", Some("1")),
        "rehearsal-0.0.0-x86_64-unknown-linux-gnu.tar.gz"
    );
}

/// The rename in `named_for` is for Rosetta alone (issue 325, sentence 3). Built for
/// x86_64 on an Apple Silicon Mac, the archive takes the Apple Silicon name and keeps its
/// hash, in the pins and in SHA256SUMS.
#[test]
fn under_rosetta_the_x86_64_archive_takes_the_apple_silicon_name() {
    let at = scratch("rosetta-name");
    let line = "00ff  rehearsal-9.9.9-x86_64-apple-darwin.tar.gz\n";
    fs::write(at.join("pins"), format!("version 9.9.9\nbase \n{line}")).unwrap();
    fs::write(at.join("SHA256SUMS"), line).unwrap();
    fs::write(
        at.join("rehearsal-9.9.9-x86_64-apple-darwin.tar.gz"),
        "bytes",
    )
    .unwrap();

    named_for(&at.join("pins"), &at, "aarch64-apple-darwin");
    let renamed = "00ff  rehearsal-9.9.9-aarch64-apple-darwin.tar.gz\n";
    assert_eq!(
        fs::read_to_string(at.join("pins")).unwrap(),
        format!("version 9.9.9\nbase \n{renamed}")
    );
    assert_eq!(fs::read_to_string(at.join("SHA256SUMS")).unwrap(), renamed);
    assert_eq!(
        fs::read_to_string(at.join("rehearsal-9.9.9-aarch64-apple-darwin.tar.gz")).unwrap(),
        "bytes"
    );
    assert!(
        !at.join("rehearsal-9.9.9-x86_64-apple-darwin.tar.gz")
            .exists()
    );

    // The name the launcher asks for already: nothing changes.
    named_for(&at.join("pins"), &at, "aarch64-apple-darwin");
    assert_eq!(fs::read_to_string(at.join("SHA256SUMS")).unwrap(), renamed);
}

/// Any other name than the launcher's is a fault of `release/build`, and the release
/// tests stop on it rather than rename it away. The archive is there, so a rename that
/// should not happen would succeed rather than fail on a missing file.
fn wrongly_named(name: &str, built: &str, target: &str) {
    let at = scratch(name);
    let archive = format!("rehearsal-9.9.9-{built}.tar.gz");
    let line = format!("00ff  {archive}\n");
    fs::write(at.join("pins"), format!("version 9.9.9\nbase \n{line}")).unwrap();
    fs::write(at.join("SHA256SUMS"), &line).unwrap();
    fs::write(at.join(&archive), "bytes").unwrap();
    named_for(&at.join("pins"), &at, target);
}

#[test]
#[should_panic(expected = "the launcher here asks for rehearsal-9.9.9-x86_64-unknown-linux-gnu")]
fn a_wrongly_named_archive_is_not_renamed_away() {
    wrongly_named(
        "wrong-name",
        "x86_64-unknown-linux-musl",
        "x86_64-unknown-linux-gnu",
    );
}

/// The rename goes one way only: an Apple Silicon build is never given the Intel name.
#[test]
#[should_panic(expected = "the launcher here asks for rehearsal-9.9.9-x86_64-apple-darwin")]
fn an_apple_silicon_archive_is_never_given_the_intel_name() {
    wrongly_named(
        "reverse-name",
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
    );
}

/// An Apple Silicon Mac is no reason by itself: only the Intel Mac's archive is renamed.
#[test]
#[should_panic(expected = "the launcher here asks for rehearsal-9.9.9-aarch64-apple-darwin")]
fn only_the_intel_mac_archive_takes_the_apple_silicon_name() {
    wrongly_named(
        "linux-name",
        "x86_64-unknown-linux-gnu",
        "aarch64-apple-darwin",
    );
}
