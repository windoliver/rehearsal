//! End to end, with the real `rehearsal` binary: `add <file>`, `scope`, `ingest --stdin`
//! and `sync`, each through the server it starts, and the sync job on its schedule.
//!
//! Every test runs on its own data folder and stops its server through `rehearsal down`,
//! even when it fails.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-records")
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

fn fixture(rel: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures")
        .join(rel)
        .display()
        .to_string()
}

#[test]
fn add_scope_ingest_and_sync_from_the_command_line() {
    let folder = Folder(scratch("records"));
    let root = folder.0.clone();

    // A file: the server is started for it, and the source is added.
    let out = ok(rehearsal(
        &root,
        &[
            "add",
            &fixture("mail/plain.mbox"),
            "--me",
            "sam@example.com",
        ],
        None,
    ));
    assert!(out.contains("mbox: 3 added"), "{out}");
    assert!(out.contains("Added source mbox"), "{out}");
    // The same file again adds nothing.
    let out = ok(rehearsal(
        &root,
        &["add", &fixture("mail/plain.mbox")],
        None,
    ));
    assert!(out.contains("mbox: 0 added, 0 linked"), "{out}");
    // A file whose importer its name does not say is refused with how to say it.
    let unsure = rehearsal(&root, &["add", &fixture("chat/whatsapp-ios.txt")], None);
    assert_eq!(unsure.status.code(), Some(2), "{}", text(&unsure));
    assert!(text(&unsure).contains("--as"), "{}", text(&unsure));

    // A hand-off source, scoped to Maya, then a page handed in on standard input.
    ok(rehearsal(&root, &["scope", "add", "chat"], None));
    ok(rehearsal(
        &root,
        &["scope", "allow", "chat", "person", "maya@example.org"],
        None,
    ));
    let out = ok(rehearsal(
        &root,
        &["scope", "block", "chat", "channel", "private"],
        None,
    ));
    assert!(out.contains("never read: channel private"), "{out}");
    let page = serde_json::json!({
        "source": "chat", "account_id": "me@example.com",
        "records": [
            {"type": "message", "native_id": "1", "source_ts": "2026-12-08T09:00:00Z",
             "thread_id": "t", "sender_id": "maya@example.org",
             "recipients": {"to": ["me@example.com"], "cc": []}, "body_text": "Hello."},
            {"type": "message", "native_id": "2", "source_ts": "2026-12-08T09:01:00Z",
             "thread_id": "t", "sender_id": "bob@example.net",
             "recipients": {"to": ["me@example.com"], "cc": []}, "body_text": "Not Maya."},
        ],
    })
    .to_string();
    let out = ok(rehearsal(&root, &["ingest", "--stdin"], Some(&page)));
    let done: serde_json::Value = serde_json::from_str(&out).unwrap();
    let id = done["stored"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(done["stored"][0]["outcome"], "added");
    assert_eq!(done["stored"][1]["outcome"], "out_of_scope");
    assert_eq!(done["stored"][1]["id"], serde_json::Value::Null);
    // Sent again: the same id, and nothing new.
    let again: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["ingest", "--stdin"], Some(&page)))).unwrap();
    assert_eq!(again["stored"][0]["id"], id.as_str());
    assert_eq!(again["stored"][0]["outcome"], "unchanged");

    // Scope as JSON, for the agent's get_scope.
    let shown: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["scope", "--json"], None))).unwrap();
    let names: Vec<&str> = shown["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["source"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["chat", "mbox"]);
    assert_eq!(shown["sources"][1]["allow"], serde_json::json!(["all"]));

    // A sync: nothing reads by itself in this package, so it settles and says so.
    let out = ok(rehearsal(&root, &["sync"], None));
    assert!(out.contains("settled"), "{out}");

    // The sync job is on the schedule.
    let status = ok(rehearsal(&root, &["status"], None));
    assert!(
        status
            .lines()
            .any(|l| l.contains("sync") && l.contains("30m")),
        "{status}"
    );
}

#[test]
fn sync_finds_asks_even_when_no_source_reads_by_itself() {
    let folder = Folder(scratch("sync-asks"));
    let root = &folder.0;
    ok(rehearsal(
        root,
        &["intake"],
        Some(
            "Maya reviews surveys.\nperson\nMaya\nI asked for notes.\nWhen asked for notes\nSent a draft\nmaya@example.invalid\nMail\nyes\n",
        ),
    ));
    // Import a file so the hand-off timer cannot do the command's work for it.
    // Delivery also runs a pass on the first scheduler tick.
    let start = std::time::Instant::now();
    while !ok(rehearsal(root, &["status"], None))
        .lines()
        .any(|line| line.contains("deliver ") && line.contains("last run"))
    {
        assert!(start.elapsed().as_secs() < 30, "waiting for the first tick");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // Mail 14 days old when first read is not read for asks, so the sample moves from its
    // own Monday to the last one.
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures/mail/asks.mbox");
    let sample = fs::read_to_string(sample).unwrap();
    assert_eq!(sample.matches("Mon, 30 Nov 2026").count(), 3);
    let now = jiff::Timestamp::now().as_second();
    let monday = (1..=7)
        .map(|days| jiff::Timestamp::from_second(now - days * 86_400).unwrap())
        .map(|day| day.strftime("%a, %d %b %Y").to_string())
        .find(|day| day.starts_with("Mon"))
        .unwrap();
    let mail = tempfile::tempdir().unwrap();
    let path = mail.path().join("asks.mbox");
    fs::write(&path, sample.replace("Mon, 30 Nov 2026", &monday)).unwrap();
    ok(rehearsal(
        root,
        &["add", path.to_str().unwrap(), "--me", "sam@example.invalid"],
        None,
    ));
    let items = || ok(rehearsal(root, &["items", "--json"], None));
    let ask = "Could you send me the cedar survey notes before Thursday?";
    assert!(!items().contains(ask));
    let out = ok(rehearsal(root, &["sync"], None));
    assert!(items().contains(ask), "{out}");
    assert!(out.contains("Checked for asks and situations"), "{out}");
}

#[test]
fn a_bad_page_is_refused_and_says_which_record() {
    let folder = Folder(scratch("bad-page"));
    let root = folder.0.clone();
    ok(rehearsal(&root, &["scope", "add", "chat"], None));
    let page = serde_json::json!({
        "source": "chat",
        "records": [{"type": "message", "native_id": "1", "source_ts": "yesterday"}],
    })
    .to_string();
    let out = rehearsal(&root, &["ingest", "--stdin"], Some(&page));
    assert!(!out.status.success());
    assert!(text(&out).contains("record 1"), "{}", text(&out));
    let shown = ok(rehearsal(&root, &["scope"], None));
    assert!(shown.contains("chat: on"), "{shown}");
    assert!(shown.contains("not read yet"), "{shown}");
}

// #64. A real unrestricted import has the old shared raw_ref and one attachment,
// even though two records cite it. Tighten scope *after* a snapshot was taken.
#[test]
fn retention_reviews_before_erasing_and_preserves_allowed_citations() {
    use kernel::api::{Cut, LogId, Row, Store};
    use kernel::nouns::{EntityId, SourceId, Time};
    use store::Db;

    let folder = Folder(scratch("retention"));
    let root = &folder.0;
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures/mail/first.mbox");
    let original = fs::read(&path).unwrap();
    ok(rehearsal(
        root,
        &["add", path.to_str().unwrap(), "--source", "mail"],
        None,
    ));
    ok(rehearsal(root, &["down"], None));
    let inbox = root.join("inbox");
    let matched = inbox.join("confidential.mbox");
    fs::write(&matched, &original).unwrap();
    fs::write(inbox.join("first.mbox"), "unrelated").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&path, inbox.join("link.mbox")).unwrap();

    let db = Db::open(root).unwrap();
    let cut = Cut {
        recorded_at: Time::LATEST,
    };
    let before = db.read(LogId::Observed, &cut).unwrap();
    let [Row::Event(allowed), Row::Event(blocked)] = before.rows.as_slice() else {
        panic!()
    };
    let raw = allowed.fields["raw_ref"]
        .as_text()
        .unwrap()
        .strip_prefix("blob://")
        .unwrap();
    assert_eq!(db.blob(raw).unwrap().unwrap(), original);
    assert_eq!(blocked.fields["raw_ref"], allowed.fields["raw_ref"]);
    db.put_vector(&blocked.id, "fixture", &[0.14, 0.31])
        .unwrap();
    db.put_vector(&allowed.id, "fixture", &[0.7, 0.9]).unwrap();
    let secret = blocked.fields["body_text"].as_text().unwrap();
    let memory = memory::Memory::open(&db).unwrap();
    memory
        .store_episode(
            &memory::Episode {
                id: "ep".into(),
                thread: "thread".into(),
                importance: 0.5,
                about: vec![EntityId::new("invented")],
                lines: vec![memory::Line {
                    record: blocked.id.clone(),
                    source: SourceId::new("mail"),
                    at: blocked.at,
                    from: "me".into(),
                    text: secret.into(),
                }],
            },
            blocked.recorded_at,
        )
        .unwrap();
    db.write_sql(|tx| {
        tx.execute_batch("CREATE TABLE gateway_cache(key TEXT PRIMARY KEY,text TEXT);
          INSERT INTO gateway_cache VALUES ('cached','Could you both');
          INSERT INTO memory_cards VALUES ('invented',1,'{}','Could you both',0);
          INSERT INTO memory_claims VALUES ('claim','invented','Could you both','reply','inferred',NULL,0);
          INSERT INTO runs (frame,run,as_of,cut,recorded_at) VALUES ('{}',1,0,0,0),
           ('{}',2,9999999999,9999999999,9999999999);")?;
        tx.execute("INSERT INTO memory_links VALUES ('claim',?1,'ep',0,0,0)",[blocked.id.as_str()])?;
        tx.execute("INSERT INTO ingest_keeps VALUES (?1,'mail',?2,NULL,?3)",store::rusqlite::params![blocked.id.as_str(),raw,original])?;
        Ok(())
    }).unwrap();
    let snapshot = db.snapshot(Time(123)).unwrap();
    drop(db);
    ok(rehearsal(
        root,
        &["scope", "block", "mail", "person", "dan@example.org"],
        None,
    ));
    let busy = rehearsal(root, &["retention", "--apply"], None);
    assert!(
        !busy.status.success() && text(&busy).contains("rehearsal down"),
        "{}",
        text(&busy)
    );
    ok(rehearsal(root, &["down"], None));

    let live = root.join("rehearsal.db");
    let saved = [fs::read(&live).unwrap(), fs::read(&snapshot).unwrap()];
    let dry = ok(rehearsal(root, &["retention", "--dry-run"], None));
    for expected in [
        raw,
        allowed.id.as_str(),
        blocked.id.as_str(),
        "inbox=1",
        "blobs=1",
        "snapshots=",
    ] {
        assert!(dry.contains(expected), "missing {expected} in {dry}");
    }
    assert!(!dry.contains("snapshots=0"), "{dry}");
    for private in [
        "confidential",
        "example.org",
        "shared folder",
        "Could you both",
    ] {
        assert!(!dry.contains(private), "{dry}");
    }
    assert!(
        !rehearsal(root, &["retention", "--apply"], Some("no\n"))
            .status
            .success()
    );
    assert_eq!(fs::read(&live).unwrap(), saved[0]);
    assert_eq!(fs::read(&snapshot).unwrap(), saved[1]);
    assert_eq!(fs::read(&matched).unwrap(), original);

    ok(rehearsal(root, &["retention", "--apply"], Some("erase\n")));
    assert!(!matched.exists());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(inbox.join("first.mbox")).unwrap(), b"unrelated");
    #[cfg(unix)]
    assert!(inbox.join("link.mbox").is_symlink());
    // The folder is encrypted (6.3): each copy opens with its key.
    let keyed = Db::open(root).unwrap();
    for path in [&live, &snapshot] {
        let c = keyed.open_copy(path).unwrap();
        let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT count(*) FROM observed"), 2);
        assert_eq!(
            count(
                "SELECT count(*) FROM observed WHERE erased AND fields='{}' AND content_key IS NULL"
            ),
            1
        );
        assert_eq!(
            count(
                "SELECT count(*) FROM runs WHERE (run=1 AND replayable) OR (run=2 AND NOT replayable)"
            ),
            2
        );
        for table in [
            "ingest_keeps",
            "memory_lines",
            "memory_vectors",
            "memory_search",
            "memory_claims",
            "memory_cards",
            "gateway_cache",
        ] {
            assert_eq!(
                count(&format!("SELECT count(*) FROM {table}")),
                0,
                "{table}"
            );
        }
        assert_eq!(
            count("SELECT count(*) FROM vectors WHERE embedding IS NOT NULL"),
            1
        );
        assert_eq!(
            count("SELECT count(*) FROM search WHERE search MATCH 'both'"),
            0
        );
    }
    fn scan(dir: &Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_symlink() {
                continue;
            }
            if p.is_dir() {
                scan(&p);
                continue;
            }
            assert!(
                !fs::read(&p)
                    .unwrap()
                    .windows(b"Could you both".len())
                    .any(|w| w == b"Could you both"),
                "{}",
                p.display()
            );
        }
    }
    scan(root);
    let db = Db::open(root).unwrap();
    assert!(db.blob(raw).unwrap().is_none());
    let after = db.read(LogId::Observed, &cut).unwrap();
    let Row::Event(event) = &after.rows[0] else {
        panic!()
    };
    assert_eq!(event.id, allowed.id);
    let hash = event.fields["raw_ref"]
        .as_text()
        .unwrap()
        .strip_prefix("blob://")
        .unwrap();
    let evidence = db.blob(hash).unwrap().unwrap();
    let stored: kernel::nouns::Event = serde_json::from_slice(&evidence).unwrap();
    assert_eq!(stored.id, event.id);
    assert_eq!(stored.fields["body_text"], allowed.fields["body_text"]);
    assert_eq!(db.search("shared").unwrap(), vec![allowed.id.clone()]);
    let projections = db.projections().unwrap();
    db.rebuild_projections().unwrap();
    assert_eq!(db.projections().unwrap(), projections);
    assert!(ok(rehearsal(root, &["retention"], None)).contains("originals=0"));
}

#[test]
fn help_never_creates_a_source_or_runs_a_command() {
    let folder = Folder(scratch("nested-help"));
    for cmd in [
        &["scope", "add", "--help"][..],
        &["scope", "allow", "-h"],
        &["intake", "--help"],
        &["recommend", "--help"],
        &["add", "--help"],
    ] {
        let help = ok(rehearsal(&folder.0, cmd, None));
        assert!(help.contains(cmd[0]), "{help}");
        assert!(!folder.0.exists(), "asking for help ran {cmd:?}");
    }
}

#[test]
fn an_agent_can_use_the_confirmed_entity_without_guessing_its_id() {
    let dir = Folder(scratch("agent-ids"));
    let cli = |args: &[&str]| ok(rehearsal(&dir.0, args, None));
    cli(&["scope", "add", "demo-mail"]);
    cli(&["scope", "allow", "demo-mail", "person", "maya@example.org"]);
    ok(rehearsal(
        &dir.0,
        &["ingest", "--stdin"],
        Some(include_str!(
            "../../../integrations/examples/cedar-review.json"
        )),
    ));
    let review: serde_json::Value =
        serde_json::from_str(&cli(&["intake", "list", "--json"])).unwrap();
    assert_eq!(review[0]["name"], "maya@example.org");
    let draft = review[0]["id"].as_str().unwrap();
    let saved: serde_json::Value =
        serde_json::from_str(&cli(&["intake", "confirm", draft, "--json"])).unwrap();
    let id = saved["entity"].as_str().expect("confirmed entity id");
    assert_ne!(id, draft);
    let answer: serde_json::Value = serde_json::from_str(&cli(&[
        "recommend",
        "Ask for section two?",
        "--about",
        id,
        "--wait",
        "0",
        "--json",
    ]))
    .unwrap();
    assert!(answer["described"].as_str().is_some(), "{answer}");
}

#[test]
fn an_agent_can_discover_the_next_command_without_trial_writes() {
    let folder = Folder(scratch("discovery"));
    let help = ok(rehearsal(&folder.0, &["intake", "--help"], None));
    assert!(
        help.contains("kind") && help.contains("dependencies") && help.contains("keep"),
        "{help}"
    );
    let error = rehearsal(&folder.0, &["recommend", "--job", "example"], None);
    assert!(!error.status.success());
    assert!(text(&error).contains("simulate --job"), "{}", text(&error));
    assert!(!folder.0.exists());
}

#[test]
fn session_preview_selects_user_text_and_requires_scoped_import() {
    let folder = Folder(scratch("session"));
    let root = &folder.0;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("selected conversation.jsonl");
    fs::write(&log, r#"{"type":"session_meta","payload":{"id":"private-id","cwd":"private-folder"}}
{"type":"response_item","payload":{"role":"user","content":[{"type":"input_text","text":"private-injected"}]}}
{"type":"event_msg","payload":{"type":"agent_message","message":"private-guess"}}
{"type":"event_msg","timestamp":"2026-12-08T09:00:00.123Z","payload":{"type":"user_message","message":"I need feedback by Friday. password=private-value","images":["private-image"]}}"#).unwrap();
    let page = ok(rehearsal(root, &["session", log.to_str().unwrap()], None));
    assert!(
        !root.exists(),
        "A preview must not start a server or store records"
    );
    assert!(!page.contains("private-"));
    let v: serde_json::Value = serde_json::from_str(&page).unwrap();
    let source = v["source"].as_str().unwrap();
    assert!(source.starts_with("session-"));
    assert_eq!(v["records"].as_array().unwrap().len(), 1);
    let note = &v["records"][0];
    assert_eq!(note["type"], "document");
    assert_eq!(note["source_ts"], "2026-12-08T09:00:00Z");
    assert_eq!(
        note["body_text"],
        "I need feedback by Friday. password=[masked credential]"
    );
    assert!(note["title"].as_str().unwrap().contains("Codex"));
    assert!(
        !rehearsal(root, &["ingest", "--stdin"], Some(&page))
            .status
            .success()
    );
    ok(rehearsal(root, &["scope", "add", source], None));
    ok(rehearsal(root, &["scope", "allow", source, "all"], None));
    for expected in ["added", "unchanged"] {
        let result = ok(rehearsal(root, &["ingest", "--stdin"], Some(&page)));
        let receipt: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(receipt["stored"][0]["outcome"], expected);
    }
}

#[test]
fn session_preview_omits_tool_turns_and_rejects_ambiguous_input() {
    let root = scratch("claude-session");
    let preview = |s: &str| rehearsal(&root, &["session", "--stdin"], Some(s));
    let sample = r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"private-meta"}}
{"type":"user","isSidechain":true,"message":{"role":"user","content":"private-child"}}
{"type":"assistant","message":{"role":"assistant","content":"private-assistant"}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"private-result"},{"type":"text","text":"private-reminder"}]}}
{"type":"user","message":{"role":"user","content":"<system-reminder>private-context</system-reminder>"}}
{"type":"user","timestamp":"2026-12-08T09:00:00Z","message":{"role":"user","content":[{"type":"text","text":"Maya reviews the report."}]}}"#;
    let page = ok(preview(sample));
    assert!(!page.contains("private-"));
    assert!(page.contains("Claude Code"));
    assert!(page.contains("Maya reviews the report."));
    let current = ok(preview(
        r#"{"role":"user","text":"The survey closes Friday."}"#,
    ));
    assert!(current.contains("The survey closes Friday."));
    assert!(current.contains("filing time"));
    for invalid in [
        r#"{"role":"assistant","text":"private-guess"}"#,
        r#"{"type":"user","message":{"role":"user","content":"private"},"timestamp":"invalid"}"#,
        &format!("{sample}\nprivate-broken"),
        &format!("{sample}\n{{\"role\":\"user\",\"text\":\"private-mixed\"}}"),
    ] {
        let out = preview(invalid);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!text(&out).contains("private"));
    }
    assert!(!root.exists());
}

#[test]
fn session_preview_bounds_the_selection_and_never_repeats_a_statement() {
    let root = scratch("recent-session");
    let input = (0..14)
        .chain([13])
        .map(|index| {
            serde_json::json!({"role":"user","text":format!("Update {index}")}).to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    let page = ok(rehearsal(&root, &["session", "--stdin"], Some(&input)));
    let v: serde_json::Value = serde_json::from_str(&page).unwrap();
    let rows = v["records"].as_array().unwrap();
    assert_eq!(rows.len(), 12);
    assert_eq!(rows[0]["body_text"], "Update 2");
    assert_eq!(rows[11]["body_text"], "Update 13");
    let big = serde_json::json!({"role":"user","text":"a".repeat(8193)}).to_string();
    let out = rehearsal(&root, &["session", "--stdin"], Some(&big));
    assert!(!out.status.success() && out.stdout.is_empty());
}
