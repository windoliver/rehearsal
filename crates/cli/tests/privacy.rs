//! Package 6.3 end to end, with the real `rehearsal` binary: `forget` and `purge` ask
//! twice and print what will go, and after `forget` a search of the data folder finds
//! nothing of the person's (done when 1); `export`, `snapshot` and `wipe`; `service
//! install`; and the key's recovery phrase, shown once, on the first `up` in a terminal.
//!
//! Every name and text is invented. Keys are files: cargo sets `$REHEARSAL_KEYCHAIN`
//! (`.cargo/config.toml`), so no test touches this computer's keychain.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::nouns::{EntityId, Time};
use store::Db;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-privacy")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn rehearsal(root: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", text(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stops the server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"], None);
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Odalys's words, and Teodor's.
const HERS: [&str; 3] = ["lantern audit", "quillwort samples", "odalys@example.org"];
const HIS: &str = "harbour crane";

fn page(source: &str, records: &[(&str, &str, &str)]) -> String {
    let records: Vec<_> = records
        .iter()
        .enumerate()
        .map(|(i, (native, from, body))| {
            serde_json::json!({
                "type": "message", "native_id": native,
                "source_ts": format!("2026-12-08T09:0{i}:00Z"),
                "thread_id": "t", "sender_id": from,
                "recipients": {"to": ["me@example.com"], "cc": []}, "body_text": body,
            })
        })
        .collect();
    serde_json::json!({ "source": source, "account_id": "me@example.com", "records": records })
        .to_string()
}

/// Every place in the folder that holds a word: each database decrypted, blobs unsealed,
/// other files as they are.
fn search(root: &Path, words: &[&str]) -> Vec<String> {
    let db = Db::open(root).expect("the folder opens with its key");
    let mut files = Vec::new();
    walk(root, &mut files);
    let mut found = Vec::new();
    for file in files {
        let rel = file.strip_prefix(root).unwrap().display().to_string();
        let bytes = if file.extension().is_some_and(|x| x == "db") {
            let plain = scratch("plain").with_extension("db");
            fs::create_dir_all(plain.parent().unwrap()).unwrap();
            fs::write(&plain, b"").unwrap();
            let conn = db.open_copy(&file).unwrap();
            conn.execute(
                "ATTACH DATABASE ?1 AS plain KEY ''",
                [plain.to_str().unwrap()],
            )
            .unwrap();
            conn.query_row("SELECT sqlcipher_export('plain')", [], |_| Ok(()))
                .unwrap();
            conn.execute("DETACH DATABASE plain", []).unwrap();
            let b = fs::read(&plain).unwrap();
            fs::remove_file(&plain).unwrap();
            b
        } else if rel.starts_with("blobs/") {
            let name = file.file_name().unwrap().to_str().unwrap();
            store::read_blob(root, name).unwrap().unwrap_or_default()
        } else {
            fs::read(&file).unwrap()
        };
        for w in words {
            if contains(&bytes, w.as_bytes()) {
                found.push(format!("{rel}: {w}"));
            }
        }
    }
    found
}

fn walk(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, into);
        } else {
            into.push(path);
        }
    }
}

/// A folder with Odalys's and Teodor's messages from the chat source, Odalys as a person
/// with her entity file, and her address linked to her. Her id is short, as ids people
/// choose are: three letters, which only a whole value can match.
fn seeded(name: &str) -> Folder {
    let folder = Folder(scratch(name));
    let root = folder.0.clone();
    ok(rehearsal(&root, &["scope", "add", "chat"], None));
    ok(rehearsal(&root, &["scope", "allow", "chat", "all"], None));
    let out = ok(rehearsal(
        &root,
        &["ingest", "--stdin"],
        Some(&page(
            "chat",
            &[
                (
                    "1",
                    "odalys@example.org",
                    "The quarterly lantern audit moves to the annex.",
                ),
                (
                    "2",
                    "odalys@example.org",
                    "Bring the quillwort samples to the annex on Thursday.",
                ),
                (
                    "3",
                    "teodor@example.net",
                    "The harbour crane schedule slips by a week.",
                ),
            ],
        )),
    ));
    assert!(out.contains("added"), "{out}");
    ok(rehearsal(&root, &["down"], None));
    fs::write(
        root.join("kinds/odalys.yaml"),
        "name: Odalys Fenwick\nentity:\n  id: oda\n  kind: people/person\n  keys:\n    email: odalys@example.org\n  stated: {}\n",
    )
    .unwrap();
    let db = Db::open(&root).unwrap();
    ingest::Identities::open(&db)
        .unwrap()
        .link(
            "odalys@example.org",
            &EntityId::new("oda"),
            &["email", "name"],
            Time::parse("2026-12-08T10:00:00Z").unwrap(),
        )
        .unwrap();
    drop(db);
    put_off_jobs(&root);
    folder
}

/// No scheduled job is due again, whether or not it ran yet. The daily snapshot would
/// change what two searches find, and a snapshot or an episode filed between the two asks
/// changes the plan that was shown, so nothing is erased.
fn put_off_jobs(root: &Path) {
    let put_off = Db::open(root)
        .unwrap()
        .write_sql(|tx| tx.execute("UPDATE schedule SET next_due = ?1", [Time::LATEST.0]))
        .unwrap();
    assert!(put_off > 0, "the jobs are scheduled");
}

#[test]
fn forget_asks_twice_prints_what_goes_and_leaves_nothing_of_theirs() {
    let folder = seeded("forget");
    let root = folder.0.clone();
    let out = ok(rehearsal(&root, &["snapshot"], None));
    assert!(out.contains("Snapshot taken"), "{out}");
    let export = root.with_extension("rhx");
    let _ = fs::remove_file(&export);
    let out = ok(rehearsal(
        &root,
        &["export", export.to_str().unwrap()],
        None,
    ));
    assert!(out.contains("Exported to"), "{out}");
    ok(rehearsal(&root, &["down"], None));
    let before = search(&root, &HERS);
    assert!(
        before.iter().any(|p| p.starts_with("rehearsal.db")),
        "{before:#?}"
    );
    assert!(
        before.iter().any(|p| p.starts_with("snapshots/")),
        "{before:#?}"
    );

    // The first ask, answered no: nothing goes.
    let no = rehearsal(&root, &["forget", "Odalys Fenwick"], Some("no\n"));
    assert!(!no.status.success(), "{}", text(&no));
    let said = text(&no);
    assert!(said.contains("2 records"), "it prints what will go: {said}");
    assert!(said.contains("kinds/odalys.yaml deleted"), "{said}");
    assert!(said.contains("Not erased: the export"), "{said}");
    assert!(said.contains("Nothing was erased"), "{said}");
    // The second ask, with the wrong name: nothing goes.
    let wrong = rehearsal(&root, &["forget", "Odalys Fenwick"], Some("yes\nTeodor\n"));
    assert!(!wrong.status.success(), "{}", text(&wrong));
    ok(rehearsal(&root, &["down"], None));
    assert_eq!(search(&root, &HERS), before, "no ask, no erasure");

    // Both asks: it goes from every copy.
    let out = ok(rehearsal(
        &root,
        &["forget", "Odalys Fenwick"],
        Some("yes\nOdalys Fenwick\n"),
    ));
    assert!(out.contains("Checked: nothing of it is left"), "{out}");
    ok(rehearsal(&root, &["down"], None));
    let left = search(&root, &HERS);
    assert!(left.is_empty(), "nothing of hers is left: {left:#?}");
    assert!(!root.join("kinds/odalys.yaml").exists());
    let his = search(&root, &[HIS]);
    assert!(
        his.iter().any(|p| p == "rehearsal.db: harbour crane")
            && his.iter().any(|p| p.starts_with("snapshots/")),
        "his message stays, here and in the snapshot: {his:#?}"
    );
    assert!(export.is_file(), "an export is yours to delete");
}

/// Six invented messages in one mail file: two from Odalys, one to her, three of Teodor's.
fn mail_file() -> String {
    let me = "Me <me@example.com>";
    let odalys = "Odalys Fenwick <odalys@example.org>";
    let teodor = "Teodor Brask <teodor@example.net>";
    [
        (teodor, me, "The harbour crane schedule slips by a week."),
        (
            odalys,
            me,
            "The quarterly lantern audit moves to the annex.",
        ),
        (
            odalys,
            me,
            "Bring the quillwort samples to the annex on Thursday.",
        ),
        (
            me,
            odalys,
            "I will bring the quillwort samples before the lantern audit.",
        ),
        (teodor, me, "The crane is back on Monday, all being well."),
        (teodor, me, "The crane log is in the shared folder."),
    ]
    .iter()
    .enumerate()
    .map(|(i, (from, to, body))| {
        format!(
            "From MAILER-DAEMON Tue Dec  8 09:0{i}:00 2026\nFrom: {from}\nTo: {to}\nSubject: Note {i}\n\
             Date: Tue, 08 Dec 2026 09:0{i}:00 +0000\nMessage-ID: <n{i}@example.org>\n\n{body}\n\n"
        )
    })
    .collect()
}

/// Drop a file as the Sources screen does. Returns the answer.
fn dropped(root: &Path, name: &str, bytes: String) -> serde_json::Value {
    let f = server::folder::read_server_file(root).unwrap();
    let answer = reqwest::blocking::Client::new()
        .post(format!("http://127.0.0.1:{}/drop?name={name}", f.port))
        .header("Authorization", format!("Bearer {}", f.token))
        .header("X-Rehearsal-Me", "me@example.com")
        .body(bytes)
        .send()
        .unwrap();
    let (status, body) = (answer.status(), answer.text().unwrap());
    assert!(status.is_success(), "{body}");
    serde_json::from_str(&body).unwrap()
}

/// A mail file holds everyone's messages at once. Forgetting one person takes the app's
/// copies of the file and the proposal that found them in it. Everyone else's messages stay,
/// and the same file added again brings nothing of theirs back.
#[test]
fn forget_reaches_the_mail_file_they_came_in() {
    let folder = Folder(scratch("forget-mail"));
    let root = folder.0.clone();
    ok(rehearsal(&root, &["up"], None));
    ok(rehearsal(&root, &["down"], None));
    put_off_jobs(&root);
    ok(rehearsal(&root, &["up"], None));
    let added = dropped(&root, "first.mbox", mail_file());
    assert_eq!(added["counts"]["added"], 6, "{added}");
    let drafts = ok(rehearsal(&root, &["intake", "list", "--json"], None));
    let drafts: serde_json::Value = serde_json::from_str(&drafts).unwrap();
    for name in ["Odalys Fenwick", "Teodor Brask"] {
        let of = drafts
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name);
        let id = of.unwrap_or_else(|| panic!("no draft of {name}: {drafts}"))["id"].clone();
        let confirm = ["intake", "confirm", id.as_str().unwrap()];
        ok(rehearsal(&root, &confirm, None));
    }
    let hers = [&HERS[..], &["Odalys Fenwick"]].concat();
    ok(rehearsal(&root, &["down"], None));
    let before = search(&root, &hers).join("\n");
    for place in ["rehearsal.db: ", "blobs/", "inbox/first.mbox: ", "kinds/"] {
        assert!(before.contains(place), "seeded {place}: {before}");
    }

    let out = ok(rehearsal(
        &root,
        &["forget", "Odalys Fenwick"],
        Some("yes\nOdalys Fenwick\n"),
    ));
    ok(rehearsal(&root, &["down"], None));
    let left = search(&root, &hers);
    assert!(left.is_empty(), "nothing of hers is left: {left:#?}");
    assert!(out.contains("Checked: nothing of it is left"), "{out}");
    let his = search(&root, &[HIS]);
    assert!(
        his.contains(&format!("rehearsal.db: {HIS}")),
        "his messages stay: {his:#?}"
    );

    // The same file again, as from an export taken before.
    ok(rehearsal(&root, &["up"], None));
    let again = dropped(&root, "again.mbox", mail_file());
    assert_eq!(again["counts"]["added"], 0, "{again}");
    ok(rehearsal(&root, &["down"], None));
    let back = search(&root, &hers);
    assert!(back.is_empty(), "nothing of hers comes back: {back:#?}");
}

/// A document someone sent goes with them, unless someone else sent it too.
#[test]
fn forget_takes_the_documents_only_they_sent() {
    let folder = Folder(scratch("forget-attached"));
    let root = folder.0.clone();
    ok(rehearsal(&root, &["scope", "add", "mail"], None));
    ok(rehearsal(&root, &["scope", "allow", "mail", "all"], None));
    let rule = ["scope", "allow", "mail", "person", "odalys@example.org"];
    ok(rehearsal(&root, &rule, None));
    let csv = |name: &str, data: &str| serde_json::json!({"name": name, "media_type": "text/csv", "data": data});
    // "item,count\nlantern audit,42\n" and "day,crew\nharbour crane,3\n", in base64.
    let own = csv("tally.csv", "aXRlbSxjb3VudApsYW50ZXJuIGF1ZGl0LDQyCg==");
    let shared = csv("rota.csv", "ZGF5LGNyZXcKaGFyYm91ciBjcmFuZSwzCg==");
    let mut page: serde_json::Value = serde_json::from_str(&page(
        "mail",
        &[
            ("1", "odalys@example.org", "Two files for Thursday."),
            ("2", "teodor@example.net", "The rota again."),
        ],
    ))
    .unwrap();
    page["records"][0]["attachments"] = serde_json::json!([own, shared]);
    page["records"][1]["attachments"] = serde_json::json!([shared]);
    let page = page.to_string();
    ok(rehearsal(&root, &["ingest", "--stdin"], Some(&page)));
    ok(rehearsal(&root, &["down"], None));
    fs::write(
        root.join("kinds/odalys.yaml"),
        "name: Odalys Fenwick\nentity:\n  id: oda\n  kind: people/person\n  keys:\n    email: odalys@example.org\n  stated: {}\n",
    )
    .unwrap();
    put_off_jobs(&root);
    let out = ok(rehearsal(
        &root,
        &["forget", "Odalys Fenwick"],
        Some("yes\nOdalys Fenwick\n"),
    ));
    assert!(
        out.contains("nothing else of it is left in the data folder")
            && out.contains("rehearsal scope remove mail allow person odalys@example.org"),
        "the rule that names her is yours to drop, and is no failure: {out}"
    );
    ok(rehearsal(&root, &["down"], None));
    let left = search(
        &root,
        &["lantern audit", "tally.csv", "Two files for Thursday"],
    );
    assert!(left.is_empty(), "only she sent that file: {left:#?}");
    let his = search(&root, &[HIS]);
    assert!(
        his.contains(&format!("rehearsal.db: {HIS}"))
            && his.iter().any(|p| p.starts_with("blobs/")),
        "he sent the rota too, so it stays: {his:#?}"
    );
}

#[test]
fn purge_erases_a_source_and_turns_it_off() {
    let folder = seeded("purge");
    let root = folder.0.clone();
    let out = ok(rehearsal(&root, &["purge", "chat"], Some("yes\nchat\n")));
    assert!(out.contains("chat is off"), "{out}");
    ok(rehearsal(&root, &["down"], None));
    let left = search(&root, &["lantern audit", HIS]);
    assert!(left.is_empty(), "{left:#?}");
    let scope = ok(rehearsal(&root, &["scope"], None));
    assert!(scope.contains("chat: off"), "{scope}");
}

/// Package 6.3, sentence 3: `set retention.<source> <days>d` gives a source a period,
/// and the daily job erases what that source alone brought in before it.
#[test]
fn retention_erases_what_a_source_brought_in_before_its_period() {
    use schedule::{Clock, JobContext, SystemClock};
    let folder = Folder(scratch("retention"));
    let root = folder.0.clone();
    ok(rehearsal(&root, &["scope", "add", "chat"], None));
    ok(rehearsal(&root, &["scope", "allow", "chat", "all"], None));
    let now = SystemClock.now();
    let days_ago = |d: i64| Time(now.0 - d * 86_400).to_string();
    let page = serde_json::json!({
        "source": "chat", "account_id": "me@example.com",
        "records": [
            {"type": "message", "native_id": "old", "source_ts": days_ago(60),
             "thread_id": "t", "sender_id": "teodor@example.net",
             "recipients": {"to": ["me@example.com"], "cc": []},
             "body_text": "The marsh survey ran long in the autumn."},
            {"type": "message", "native_id": "new", "source_ts": days_ago(2),
             "thread_id": "t", "sender_id": "teodor@example.net",
             "recipients": {"to": ["me@example.com"], "cc": []},
             "body_text": "The orchard survey starts on Monday."},
        ],
    })
    .to_string();
    ok(rehearsal(&root, &["ingest", "--stdin"], Some(&page)));
    ok(rehearsal(&root, &["down"], None));
    ok(rehearsal(&root, &["set", "retention.chat", "30d"], None));
    let settings = fs::read_to_string(root.join("settings.toml")).unwrap();
    assert!(settings.contains("[retention]"), "{settings}");

    // The job, as the schedule runs it each day.
    let job = cli::modules::jobs()
        .into_iter()
        .flat_map(|m| m.jobs)
        .find(|j| j.name == "retention")
        .expect("the retention job is registered");
    assert_eq!(job.every, schedule::cadence::DAILY);
    let db = Db::open(&root).unwrap();
    (job.run)(&JobContext::new(&db, now)).unwrap();
    drop(db);
    let old = search(&root, &["marsh survey"]);
    assert!(
        old.is_empty(),
        "the message older than 30 days is gone: {old:#?}"
    );
    let new = search(&root, &["orchard survey"]);
    assert!(
        new.iter().any(|p| p == "rehearsal.db: orchard survey"),
        "the newer one stays: {new:#?}"
    );
}

#[test]
fn wipe_asks_twice_then_deletes_everything_and_the_key() {
    let folder = seeded("wipe");
    let root = folder.0.clone();
    let id = fs::read_to_string(root.join("key.id")).unwrap();
    let keychain = PathBuf::from(std::env::var("REHEARSAL_KEYCHAIN").unwrap());
    let key = keychain.join(format!("{}.key", id.trim()));
    assert!(key.is_file());
    let name = root.file_name().unwrap().to_str().unwrap().to_owned();

    let no = rehearsal(&root, &["wipe"], Some("yes\nnot the folder\n"));
    assert!(!no.status.success(), "{}", text(&no));
    assert!(text(&no).contains("The key, from"), "{}", text(&no));
    assert!(root.join("rehearsal.db").is_file());

    let out = ok(rehearsal(&root, &["wipe"], Some(&format!("yes\n{name}\n"))));
    assert!(out.contains("Deleted everything"), "{out}");
    let left: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, vec![".lock"], "only the lock wipe held");
    assert!(!key.exists(), "the key is gone too");
}

#[cfg(target_os = "macos")]
#[test]
fn service_install_writes_a_launch_agent_that_starts_the_server() {
    let root = scratch("service");
    let home = scratch("service-home");
    let bin = scratch("service-bin");
    fs::create_dir_all(&bin).unwrap();
    let calls = bin.join("calls");
    let fake = bin.join("launchctl");
    fs::write(
        &fake,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\n", calls.display()),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(&root)
        .args(["service", "install"])
        .env("HOME", &home)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let plist = home.join("Library/LaunchAgents/local.rehearsal.serve.plist");
    let lint = Command::new("plutil")
        .arg("-lint")
        .arg(&plist)
        .output()
        .unwrap();
    assert!(lint.status.success(), "{}", text(&lint));
    let body = fs::read_to_string(&plist).unwrap();
    assert!(
        body.contains(&format!("<string>{}</string>", root.display())),
        "{body}"
    );
    assert!(body.contains("<string>serve</string>"), "{body}");
    assert!(
        body.contains("REHEARSAL_KEYCHAIN"),
        "the service finds its key: {body}"
    );
    let called = fs::read_to_string(&calls).unwrap();
    assert!(
        called
            .lines()
            .any(|l| l.starts_with("bootstrap gui/") && l.ends_with(".plist")),
        "{called}"
    );
}

/// `script` gives the command a terminal, as a person running `up` has.
#[cfg(target_os = "macos")]
fn in_a_terminal(root: &Path, args: &[&str]) -> String {
    let out = Command::new("script")
        .arg("-q")
        .arg("/dev/null")
        .arg(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).replace('\r', "")
}

#[cfg(target_os = "macos")]
#[test]
fn the_recovery_phrase_is_shown_once_on_the_first_up_in_a_terminal() {
    let folder = Folder(scratch("phrase"));
    let root = folder.0.clone();
    // An agent starts the server: no terminal, so the phrase waits.
    let out = ok(rehearsal(&root, &["up"], None));
    assert!(!out.contains("recovery phrase"), "{out}");
    assert!(root.join("key.unshown").is_file());
    let first = in_a_terminal(&root, &["up"]);
    assert!(
        first.contains("recovery phrase of its key, shown this once"),
        "{first}"
    );
    let words: Vec<&str> = first
        .lines()
        .skip_while(|l| !l.contains("shown this once"))
        .skip(1)
        .filter(|l| l.starts_with("    "))
        .flat_map(str::split_whitespace)
        .collect();
    assert_eq!(words.len(), 24, "{first}");
    let k = privacy::keys::from_phrase(&words.join(" ")).unwrap();
    let id = fs::read_to_string(root.join("key.id")).unwrap();
    let keychain = PathBuf::from(std::env::var("REHEARSAL_KEYCHAIN").unwrap());
    let kept = fs::read_to_string(keychain.join(format!("{}.key", id.trim()))).unwrap();
    assert_eq!(k.hex().as_str(), kept.trim(), "the phrase is the key");
    let second = in_a_terminal(&root, &["up"]);
    assert!(!second.contains("recovery phrase"), "shown once: {second}");
}

/// `script` gives the command a terminal, and `typed` is what a person types into it. Its
/// input stays open until the command ends, as a person's terminal does.
#[cfg(target_os = "macos")]
fn typed_in_a_terminal(root: &Path, args: &[&str], typed: &str) -> (bool, String) {
    let mut child = Command::new("script")
        .arg("-q")
        .arg("/dev/null")
        .arg(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut keys = child.stdin.take().unwrap();
    keys.write_all(typed.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    drop(keys);
    (out.status.success(), text(&out).replace('\r', ""))
}

#[cfg(target_os = "macos")]
#[test]
fn an_export_restores_on_another_computer_with_one_command_and_the_phrase() {
    let folder = seeded("restore-from");
    let old = folder.0.clone();
    let archive = old.with_extension("rhx");
    let _ = fs::remove_file(&archive);
    let out = ok(rehearsal(
        &old,
        &["export", archive.to_str().unwrap()],
        None,
    ));
    assert!(out.contains("Exported to"), "{out}");
    ok(rehearsal(&old, &["down"], None));
    let id = fs::read_to_string(old.join("key.id")).unwrap();
    let keychain = PathBuf::from(std::env::var("REHEARSAL_KEYCHAIN").unwrap());
    let kept = keychain.join(format!("{}.key", id.trim()));
    let hex = fs::read_to_string(&kept).unwrap();
    let phrase = privacy::keys::phrase(&store::key::Key::from_hex(hex.trim()).unwrap());
    // The old computer is gone, and its keychain with it.
    fs::remove_file(&kept).unwrap();
    fs::remove_dir_all(&old).unwrap();

    let new = Folder(scratch("restore-to"));
    let root = new.0.clone();
    let file = archive.to_str().unwrap();
    let agent = rehearsal(&root, &["restore", file], None);
    assert!(!agent.status.success(), "{}", text(&agent));
    assert!(text(&agent).contains("in a terminal"), "{}", text(&agent));
    assert!(
        !root.exists(),
        "nothing is restored without a person to type the phrase"
    );

    let wrong = privacy::keys::phrase(&store::key::Key::from_bytes([7; 32]));
    let (done, out) = typed_in_a_terminal(&root, &["restore", file], &format!("{}\n", *wrong));
    assert!(!done, "{out}");
    assert!(out.contains("does not open"), "{out}");
    assert!(
        !root.exists(),
        "a wrong phrase leaves nothing behind: {out}"
    );

    let (done, out) = typed_in_a_terminal(&root, &["restore", file], &format!("{}\n", *phrase));
    assert!(done, "{out}");
    assert!(out.contains("Restored"), "{out}");
    assert!(
        out.contains("Rehearsal is running at"),
        "and it starts: {out}"
    );
    assert_eq!(
        fs::read_to_string(&kept).unwrap(),
        hex,
        "the key is kept again"
    );
    assert!(root.join("kinds/odalys.yaml").is_file(), "{out}");
    let again = rehearsal(&root, &["restore", file], None);
    assert!(!again.status.success(), "{}", text(&again));
    assert!(text(&again).contains("not empty"), "{}", text(&again));
    ok(rehearsal(&root, &["down"], None));
    let found = search(&root, &HERS);
    assert!(
        found.iter().any(|f| f.starts_with("rehearsal.db: ")),
        "the records came across: {found:#?}"
    );
}

/// After an update, macOS asks in a dialog whether the new copy may use the keychain item,
/// and nothing comes back until the person answers. A key file that is a named pipe stands
/// in for that dialog: reading it waits until the test writes the key.
#[cfg(unix)]
#[test]
fn up_says_it_waits_for_the_key_and_starts_once_it_comes() {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;
    use std::time::Duration;

    let folder = Folder(scratch("slow-key"));
    let root = folder.0.clone();
    let first = rehearsal(&root, &["up"], None);
    assert!(first.status.success(), "{}", text(&first));
    assert!(
        !text(&first).contains("Waiting for the key"),
        "a key that comes at once: {}",
        text(&first)
    );
    ok(rehearsal(&root, &["down"], None));
    let id = fs::read_to_string(root.join("key.id")).unwrap();
    let keychain = PathBuf::from(std::env::var("REHEARSAL_KEYCHAIN").unwrap());
    let hex = fs::read_to_string(keychain.join(format!("{}.key", id.trim()))).unwrap();

    let slow = scratch("slow-keychain");
    fs::create_dir_all(&slow).unwrap();
    let pipe = slow.join(format!("{}.key", id.trim()));
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let mut up = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(&root)
        .arg("up")
        .env("REHEARSAL_KEYCHAIN", &slow)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (said, heard) = mpsc::channel();
    for out in [
        Box::new(up.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
        Box::new(up.stderr.take().unwrap()),
    ] {
        let said = said.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = said.send(line);
            }
        });
    }
    drop(said);
    let mut lines = Vec::new();
    let waiting = loop {
        match heard.recv_timeout(Duration::from_secs(30)) {
            Ok(line) => {
                let found = line.contains("Waiting for the key");
                lines.push(line);
                if found {
                    break true;
                }
            }
            Err(_) => break false,
        }
    };
    if !waiting {
        let _ = up.kill();
        let _ = up.wait();
        panic!("up said nothing while the key did not come: {lines:#?}");
    }
    assert!(
        lines.iter().any(|l| l.contains("Always Allow")),
        "it says what to answer: {lines:#?}"
    );

    // The person answers: the key comes, and from now on it comes at once.
    let mut answer = fs::OpenOptions::new().write(true).open(&pipe).unwrap();
    let kept = slow.join("kept.key");
    fs::write(&kept, &hex).unwrap();
    fs::rename(&kept, &pipe).unwrap();
    answer.write_all(hex.as_bytes()).unwrap();
    drop(answer);
    let done = up.wait().unwrap();
    lines.extend(heard.iter());
    assert!(done.success(), "{lines:#?}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Rehearsal is running at")),
        "{lines:#?}"
    );
}
