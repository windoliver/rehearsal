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
    Release { plugin, archives }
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
    assert!(said.contains("fetching rehearsal-"), "{said}");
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
