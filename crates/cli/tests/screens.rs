//! Package 2.4 end to end with the real `rehearsal` binary: the binary copied alone into
//! an empty folder serves every screen (done when 4); `up` prints the link that opens
//! them; scoring is wired into the binary's sync; and `rehearsal ledger` prints the rows
//! the Ledger screen shows (sentence 7).
//!
//! Every test runs on its own data folder and stops any server it started, through
//! `rehearsal down`, even when it fails.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kernel::nouns::{Entity, EntityId, KindId, Time};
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

fn run(exe: &Path, root: &Path, args: &[&str]) -> Output {
    Command::new(exe)
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs")
}

fn rehearsal(root: &Path, args: &[&str]) -> Output {
    run(Path::new(env!("CARGO_BIN_EXE_rehearsal")), root, args)
}

fn ok(out: Output) -> String {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stops any server on this folder when the test ends, pass or fail, with the binary
/// that started it.
struct Folder {
    root: PathBuf,
    exe: PathBuf,
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = run(&self.exe, &self.root, &["down"]);
    }
}

/// One GET with these headers. Returns the status, the head and the body.
fn get(port: u16, path: &str, headers: &[(&str, String)]) -> (u16, String, Vec<u8>) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let mut text = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for (k, v) in headers {
        text.push_str(&format!("{k}: {v}\r\n"));
    }
    text.push_str("Connection: close\r\n\r\n");
    s.write_all(text.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head, raw[split + 4..].to_vec())
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

fn dist() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist")
}

#[test]
fn the_binary_alone_serves_every_screen_and_up_prints_the_link_that_opens_them() {
    // The binary, copied into a folder with nothing else in it.
    let alone = scratch("alone");
    fs::create_dir_all(&alone).unwrap();
    let exe = alone.join("rehearsal");
    fs::copy(env!("CARGO_BIN_EXE_rehearsal"), &exe).unwrap();
    assert_eq!(fs::read_dir(&alone).unwrap().count(), 1);
    let folder = Folder {
        root: scratch("alone-data"),
        exe: exe.clone(),
    };

    let out = ok(run(&exe, &folder.root, &["up"]));
    let link = out
        .lines()
        .find_map(|l| l.strip_prefix("Open the screens: "))
        .unwrap_or_else(|| panic!("no link in {out:?}"))
        .to_owned();
    let file = folder::read_server_file(&folder.root).unwrap();
    // The link opens the first screen, not a screen by name (issue 54): the page picks
    // Today once the server fills it, and Sources until then.
    assert_eq!(link, format!("{}?token={}", file.url, file.token));
    // Again, with the server running: the same link.
    let again = ok(run(&exe, &folder.root, &["up"]));
    assert!(again.contains(&link), "{again}");

    // The link sets the cookie, and the cookie opens every screen.
    let (code, head, _) = get(file.port, &format!("/?token={}", file.token), &[]);
    assert_eq!(code, 303);
    assert_eq!(header(&head, "location"), Some("/"));
    let cookie = header(&head, "set-cookie").unwrap();
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let jar = [("Cookie", cookie)];
    // The binary now serves all eight live screens, and the answers World shows (#173).
    let (_, _, home) = get(file.port, "/", &jar);
    assert!(
        String::from_utf8_lossy(&home)
            .contains(r#"<meta name="rehearsal-views" content="agent compare entity ledger map rehearse runs sources today world">"#),
        "{}",
        String::from_utf8_lossy(&home)
    );
    for path in [
        "/",
        "/today",
        "/s/x",
        "/s/x/runs/y",
        "/chat/x",
        "/world",
        "/world/person/x",
        "/ledger",
        "/sources",
    ] {
        let (code, _, body) = get(file.port, path, &jar);
        assert_eq!(code, 200, "{path}");
        assert!(
            String::from_utf8_lossy(&body).contains(r#"content="live""#),
            "{path}"
        );
    }
    for entry in fs::read_dir(dist().join("assets")).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        let (code, _, body) = get(file.port, &format!("/assets/{name}"), &jar);
        assert_eq!(code, 200, "{name}");
        assert_eq!(body, fs::read(entry.path()).unwrap(), "{name}");
    }
    for view in ["ledger", "sources"] {
        let (code, _, body) = get(file.port, &format!("/view/{view}"), &jar);
        assert_eq!(code, 200, "{view}: {}", String::from_utf8_lossy(&body));
    }
    // Without the token or the cookie, nothing.
    assert_eq!(get(file.port, "/ledger", &[]).0, 401);
}

/// An mbox of two messages, a minute and two minutes before `now`: Maya writes to you,
/// and you write back to Maya and Dan. Invented.
fn recent_mbox(now: Time) -> String {
    let at = |t: Time| {
        jiff::Timestamp::from_second(t.0)
            .unwrap()
            .strftime("%a, %d %b %Y %H:%M:%S +0000")
            .to_string()
    };
    let maya = Time(now.0 - 120);
    let sam = Time(now.0 - 60);
    format!(
        "From maya@example.org\n\
         Message-ID: <r1.maya@example.org>\n\
         Date: {}\n\
         From: Maya Fenn <maya@example.org>\n\
         To: sam@example.com\n\
         Subject: The river survey\n\
         \n\
         Section two is ready.\n\
         \n\
         From sam@example.com\n\
         Message-ID: <r2.sam@example.com>\n\
         Date: {}\n\
         From: Sam Ode <sam@example.com>\n\
         To: maya@example.org, dan@example.org\n\
         Subject: Re: The river survey\n\
         \n\
         Thanks, I will read it today.\n",
        at(maya),
        at(sam)
    )
}

#[test]
fn a_sync_in_the_binary_opens_forecasts_and_ledger_prints_them() {
    let folder = Folder {
        root: scratch("ledger"),
        exe: PathBuf::from(env!("CARGO_BIN_EXE_rehearsal")),
    };
    let root = folder.root.clone();

    // The world: the invented pack in packs/, and its two people in the store.
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures/packs/fx");
    for rel in ["pack.yaml", "kinds/person.yaml", "questions/replies.yaml"] {
        let to = root.join("packs/fx").join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(pack.join(rel), to).unwrap();
    }
    {
        let db = Db::create(&root).unwrap();
        let packs = server::wire::packs(&root).unwrap();
        let at = Time(0);
        for kind in packs[0].schema.kinds.values() {
            db.put_kind(kind, at).unwrap();
        }
        for (id, email) in [("maya", "maya@example.org"), ("dan", "dan@example.org")] {
            db.put_entity(
                &Entity {
                    id: EntityId::new(id),
                    kind: KindId::new("fx/person"),
                    keys: BTreeMap::from([("email".to_owned(), email.into())]),
                    stated: BTreeMap::new(),
                },
                at,
            )
            .unwrap();
        }
    }

    // No forecast yet.
    let out = ok(rehearsal(&root, &["ledger"]));
    assert!(out.contains("No forecasts yet"), "{out}");

    // Mail you just sent: the binary's sync opens a forecast for each recipient.
    let now = Time(jiff::Timestamp::now().as_second());
    let mbox = root.join("recent.mbox");
    fs::write(&mbox, recent_mbox(now)).unwrap();
    let added = ok(rehearsal(
        &root,
        &[
            "add",
            mbox.to_str().unwrap(),
            "--source",
            "mail",
            "--me",
            "sam@example.com",
        ],
    ));
    assert!(added.contains("mail: 2 added"), "{added}");

    let out = ok(rehearsal(&root, &["ledger"]));
    let lines: Vec<&str> = out.lines().collect();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Open forecasts") && l.contains(" 2 ")),
        "{out}"
    );
    let header = lines
        .iter()
        .position(|l| l.starts_with("Forecast "))
        .expect(&out);
    let rows = &lines[header + 1..];
    assert_eq!(rows.len(), 2, "{out}");
    for who in ["Maya", "Dan"] {
        let row = rows
            .iter()
            .find(|r| r.starts_with(&format!("{who}: replies within a working day")))
            .unwrap_or_else(|| panic!("no row for {who} in {out}"));
        assert!(row.contains(" open"), "{row}");
    }

    // The same rows as the screen's view model.
    let json: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["ledger", "--json"]))).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 2);
    assert!(
        json.as_array()
            .unwrap()
            .iter()
            .all(|r| r["result"] == "open")
    );
}

#[path = "../../server/tests/fixtures/history.rs"]
mod history;

#[test]
fn both_ledger_commands_keep_the_entire_history_in_screen_order() {
    let folder = Folder {
        root: scratch("ledger-history"),
        exe: PathBuf::from(env!("CARGO_BIN_EXE_rehearsal")),
    };
    let root = &folder.root;
    let db = Db::create(root).unwrap();
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures/packs/fx");
    for rel in ["pack.yaml", "kinds/person.yaml", "questions/replies.yaml"] {
        let to = root.join("packs/fx").join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(pack.join(rel), to).unwrap();
    }
    history::populate(&db, Time(jiff::Timestamp::now().as_second()), 103);
    drop(db);
    let json: Vec<serde_json::Value> =
        serde_json::from_str(&ok(rehearsal(root, &["ledger", "--json"]))).unwrap();
    let table = ok(rehearsal(root, &["ledger"]));
    let text: Vec<_> = table.lines().filter(|l| l.starts_with("Reader")).collect();
    assert_eq!((json.len(), text.len()), (104, 104));
    for (index, i) in (1..=103)
        .rev()
        .flat_map(|i| std::iter::repeat_n(i, if i == 54 { 2 } else { 1 }))
        .enumerate()
    {
        let question = format!("Reader{i}: replies within a working day");
        assert_eq!(json[index]["text"], question);
        assert!(text[index].starts_with(&question));
    }
    assert_eq!(json[0]["outcome"], "Yes");
    assert_eq!(json[49]["correction"], true);
    assert!(text[49].ends_with("correction"));
    assert!(text[50].ends_with("superseded"));
}

#[test]
fn decimal_quantiles_print_as_committed() {
    let view = serde_json::json!({"panels":{"forecasts":{"data":{"rows":[{
        "said":{"shape":"decimal","lo":"-1.20","hi":"9007199254740993.01","unit":"USD"}
    }]}}}});
    assert!(cli::ledger::table(&view).contains("-1.20–9007199254740993.01 USD"));
}

#[test]
fn interview_in_the_terminal_waits_for_yes_and_context_checks_access() {
    let f = Folder {
        root: scratch("intake"),
        exe: PathBuf::from(env!("CARGO_BIN_EXE_rehearsal")),
    };
    let mut child = Command::new(&f.exe)
        .arg("--data")
        .arg(&f.root)
        .arg("intake")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"A renewal quote for our storage.\nnumber\nOrbit\nvendor\nprice rise\n3\n15\n8\n80\nyes\n").unwrap();
    let out = ok(child.wait_with_output().unwrap());
    assert!(
        out.contains("lowest")
            && out.contains("highest")
            && out.contains("Confirm")
            && out.contains("Orbit"),
        "{out}"
    );
    let link = ok(rehearsal(&f.root, &["context", "orbit"]));
    assert!(
        link.trim().starts_with("http://127.0.0.1:")
            && link.trim().ends_with("/world/vendor/orbit")
            && link.lines().count() == 1,
        "{link}"
    );
    ok(rehearsal(&f.root, &["set", "endpoints.default", "hosted"]));
    let text = ok(rehearsal(&f.root, &["context", "orbit"]));
    assert!(
        text.contains("Orbit") && text.contains("price rise") && text.contains("8"),
        "{text}"
    );
}

#[test]
fn a_real_reply_forecast_can_only_see_confirmed_recipients() {
    let f = Folder {
        root: scratch("intake-reply"),
        exe: PathBuf::from(env!("CARGO_BIN_EXE_rehearsal")),
    };
    let root = &f.root;
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures/packs/fx");
    for rel in ["pack.yaml", "kinds/person.yaml", "questions/replies.yaml"] {
        let to = root.join("packs/fx").join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(pack.join(rel), to).unwrap();
    }
    let db = Db::create(root).unwrap();
    let at = Time(jiff::Timestamp::now().as_second());
    let schema = server::wire::schema(&server::wire::packs(root).unwrap()).unwrap();
    let mut intake = intake::Intake::open(&db, schema, at).unwrap();
    for name in ["Dan", "Maya"] {
        let d=intake.propose(serde_json::from_value(serde_json::json!({
            "mode":"person","kind":"fx/person","name":name,"sentence":"A survey reviewer.",
            "answers":["We discussed the survey.","a section changes","requests a fresh review",format!("{}@example.org",name.to_lowercase()),"mail"]
        })).unwrap()).unwrap();
        if name == "Maya" {
            intake.confirm(&d.id).unwrap();
        }
    }
    let world = server::wire::world(&db).unwrap();
    assert_eq!(
        world
            .entities
            .keys()
            .map(|k| k.as_str())
            .collect::<Vec<_>>(),
        ["maya"]
    );
    assert!(
        memory::Memory::open(&db)
            .unwrap()
            .beliefs(&"dan".into(), at)
            .unwrap()
            .is_empty()
    );
    drop(intake);
    drop(db);
    let mbox = root.join("two.mbox");
    fs::write(&mbox, recent_mbox(at)).unwrap();
    ok(rehearsal(
        root,
        &[
            "add",
            mbox.to_str().unwrap(),
            "--source",
            "mail",
            "--me",
            "sam@example.com",
        ],
    ));
    let ledger = ok(rehearsal(root, &["ledger"]));
    assert!(
        ledger.contains("Maya: replies") && !ledger.contains("Dan: replies"),
        "{ledger}"
    );
}

#[path = "screens/packs.rs"]
mod packs;

#[path = "screens/delivery_pack.rs"]
mod delivery_pack;
