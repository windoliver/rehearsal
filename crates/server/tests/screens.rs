//! Package 2.4 over real HTTP, on a server started in this process: the screens served
//! from inside the binary, the browser's door (a link that becomes a cookie), scoring
//! wired into a sync and a scheduled settle, and the Ledger and Sources view models,
//! each checked against the screen's JSON Schema in `web/schema/`.
//!
//! The world is an invented pack in the data folder's `packs/` and two invented people
//! in the store. A fixed model says 62% for Maya and 27% for Dan, so a test sees which
//! probability reached the screen; the app's own model is the kernel's engine.

#[path = "screens/settlement.rs"]
mod settlement;
mod support;

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kernel::api::Store;
use kernel::engine::Frame;
use kernel::nouns::{Entity, EntityId, Event, KindId, Time};
use kernel::questions::{Distribution, Question};
use scoring::{Predictor, Scoring, Seen};
use server::ServerFile;
use server::wire::{self, Model, Scored};
use store::Db;
use support::*;

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture(rel: &str) -> PathBuf {
    manifest().join("tests/fixtures").join(rel)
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

/// A data folder with the invented pack and its two people.
fn world_folder(name: &str) -> PathBuf {
    let root = folder(name);
    copy_dir(&fixture("packs/fx"), &root.join("packs/fx"));
    let db = Db::open(&root).unwrap();
    let packs = wire::packs(&root).expect("the fixture pack loads");
    let at = t("2026-12-01T09:00:00Z");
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
    root
}

/// The fixed model: 62% that Maya replies, 27% that Dan does.
struct Fixed;

struct Says;

impl Predictor for Says {
    fn predict(&self, q: &Question, _: &Frame, _: &Seen) -> Result<Option<Distribution>, String> {
        let yes = match q.subject.as_str() {
            "maya" => 0.62,
            "dan" => 0.27,
            _ => 0.5,
        };
        Ok(Some(Distribution::Outcomes(BTreeMap::from([
            ("yes".into(), yes),
            ("no".into(), 1.0 - yes),
        ]))))
    }
}

impl Model for Fixed {
    fn open(
        scoring: &Scoring<'_>,
        db: &Db,
        record: &Event,
        now: Time,
    ) -> Result<Vec<server::remember::Cite>, String> {
        scoring
            .open(db, record, now, &Says)
            .map(|_| Vec::new())
            .map_err(|e| e.to_string())
    }
}

type W = Scored<Fixed>;

fn screens_server(root: &Path, clock: &std::sync::Arc<schedule::ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<W>(),
        server::screens::routes::<W>(),
    ]))
}

fn add(file: &ServerFile, archive: &str, source: &str) -> serde_json::Value {
    let (code, body) = send_json(
        file,
        "POST",
        "/add",
        &serde_json::json!({
            "path": fixture(archive),
            "format": "mbox",
            "source": source,
            "me": ["sam@example.com"],
        }),
    );
    assert_eq!(code, 200, "{body}");
    body
}

fn schema(screen: &str) -> serde_json::Value {
    let path = manifest().join(format!("../../web/schema/{screen}.schema.json"));
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The view model of `screen`, checked against the screen's JSON Schema.
fn view(file: &ServerFile, screen: &str) -> serde_json::Value {
    let (code, body) = get(file, &format!("/view/{screen}"));
    assert_eq!(code, 200, "{body}");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    let validator = jsonschema::validator_for(&schema(screen)).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&json)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "{screen} does not fit its schema: {errors:#?}\n{json:#}"
    );
    json
}

fn rows(ledger: &serde_json::Value) -> Vec<serde_json::Value> {
    ledger["panels"]["forecasts"]["data"]["rows"]
        .as_array()
        .cloned()
        .unwrap()
}

fn tile<'a>(ledger: &'a serde_json::Value, label: &str) -> &'a serde_json::Value {
    ledger["panels"]["tiles"]["data"]["tiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["label"] == label)
        .unwrap_or_else(|| panic!("no tile {label} in {ledger:#}"))
}

fn row<'a>(rows: &'a [serde_json::Value], who: &str) -> &'a serde_json::Value {
    rows.iter()
        .find(|r| r["text"].as_str().unwrap().starts_with(who))
        .unwrap_or_else(|| panic!("no row for {who} in {rows:#?}"))
}

/// An open event stream, as the screens hold one.
struct Stream(BufReader<TcpStream>);

impl Stream {
    fn open(file: &ServerFile) -> Stream {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(
            s,
            "GET /events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: rehearsal-{}={}\r\n\r\n",
            file.port, file.port, file.token
        )
        .unwrap();
        let mut reader = BufReader::new(s);
        let mut status = String::new();
        reader.read_line(&mut status).unwrap();
        assert!(status.starts_with("HTTP/1.1 200"), "{status}");
        Stream(reader)
    }

    /// The next event's name and data.
    fn next(&mut self) -> (String, serde_json::Value) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut name = None;
        loop {
            assert!(Instant::now() < deadline, "no event within ten seconds");
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            let line = line.trim_end();
            if let Some(n) = line.strip_prefix("event: ") {
                name = Some(n.to_owned());
            } else if let Some(d) = line.strip_prefix("data: ") {
                return (
                    name.take().expect("a named event"),
                    serde_json::from_str(d).unwrap(),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sentence 1, done when 4: the screens come from inside the binary.

#[test]
fn every_screen_and_its_files_are_served_from_inside_the_binary() {
    let dist = manifest().join("../../web/dist");
    assert!(
        server::screens::file("index.html").is_some(),
        "this binary was built without web/dist"
    );
    let root = folder("screens-served");
    let running = start_with(&root, vec![server::screens::routes::<W>()], vec![]);
    let file = running.info().clone();

    let built = fs::read_to_string(dist.join("index.html")).unwrap();
    let script = built
        .split('"')
        .find(|s| s.starts_with("/assets/index-") && s.ends_with(".js"))
        .unwrap()
        .to_owned();
    for path in [
        "/",
        "/today",
        "/s/a-situation",
        "/s/a-situation/runs/r1",
        "/chat/someone",
        "/world",
        "/world/person/someone",
        "/ledger",
        "/sources",
    ] {
        let (code, head, body) = exchange(file.port, &format!("GET {path}"), &good(&file), b"");
        let body = String::from_utf8(body).unwrap();
        assert_eq!(code, 200, "{path}: {body}");
        assert_eq!(header(&head, "cache-control"), Some("no-store"), "{path}");
        assert!(
            header(&head, "content-type")
                .unwrap()
                .starts_with("text/html"),
            "{path}"
        );
        assert!(
            body.contains(r#"<meta name="rehearsal-data" content="live">"#),
            "{path} is not marked live: {body}"
        );
        assert!(body.contains(&script), "{path} does not load {script}");
    }

    // Every built file is served byte for byte, under its path.
    let mut assets = 0;
    for entry in fs::read_dir(dist.join("assets")).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        let (code, head, body) =
            exchange(file.port, &format!("GET /assets/{name}"), &good(&file), b"");
        assert_eq!(code, 200, "{name}");
        assert_eq!(body, fs::read(entry.path()).unwrap(), "{name} differs");
        if name.ends_with(".js") {
            assert_eq!(
                header(&head, "content-type"),
                Some("text/javascript; charset=utf-8")
            );
        }
        assets += 1;
    }
    assert!(assets > 0);
    assert_eq!(
        server::screens::files()
            .filter(|p| p.starts_with("assets/"))
            .count(),
        assets
    );
    // The illustrations shared with the offline tour have stable names.
    if dist.join("pixel").exists() {
        for entry in fs::read_dir(dist.join("pixel")).unwrap().flatten() {
            let name = entry.file_name().into_string().unwrap();
            let (code, head, body) =
                exchange(file.port, &format!("GET /pixel/{name}"), &good(&file), b"");
            assert_eq!(code, 200, "{name}");
            assert_eq!(body, fs::read(entry.path()).unwrap());
            assert_eq!(header(&head, "cache-control"), Some("no-store"));
        }
    }
    // The screens' own fixtures are invented data and stay out.
    assert!(server::screens::files().all(|p| !p.starts_with("fixtures/")));
    assert_eq!(get(&file, "/fixtures/ledger/filled.json").0, 404);
    assert_eq!(get(&file, "/assets/none.js").0, 404);
}

/// The `rehearsal-views` line of the page at `/`.
fn views_named(file: &ServerFile) -> String {
    let (code, _, body) = exchange(file.port, "GET /", &good(file), b"");
    let body = String::from_utf8(body).unwrap();
    assert_eq!(code, 200, "{body}");
    body.lines()
        .find(|l| l.contains(r#"name="rehearsal-views""#))
        .unwrap_or_else(|| panic!("the page names no views: {body}"))
        .trim()
        .to_owned()
}

/// Issue 54: the page names the views this server fills, so the screens link only to
/// those and open on one that works. A view a later package registers is named too.
#[test]
fn the_page_names_the_views_this_server_fills_and_no_others() {
    let root = folder("screens-views");
    let running = start_with(&root, vec![server::screens::routes::<W>()], vec![]);
    assert_eq!(
        views_named(running.info()),
        r#"<meta name="rehearsal-views" content="ledger sources">"#
    );
    drop(running);

    // A later package registers Today and Compare in its own module.
    async fn empty() -> &'static str {
        "{}"
    }
    let later = server::RouteModule {
        name: "later",
        routes: vec![
            server::Route::get("/view/today", empty),
            server::Route::get("/view/compare/{situation}", empty),
            server::Route::get("/view/{anything}/raw", empty),
            server::Route::get("/viewer", empty),
        ],
    };
    let root = folder("screens-views-later");
    let running = start_with(&root, vec![server::screens::routes::<W>(), later], vec![]);
    assert_eq!(
        views_named(running.info()),
        r#"<meta name="rehearsal-views" content="compare ledger sources today">"#
    );
}

// ---------------------------------------------------------------------------
// The browser's door: the link `up` prints becomes a cookie.

#[test]
fn the_link_from_up_becomes_a_cookie_that_opens_the_screens_and_nothing_else_does() {
    let root = folder("screens-cookie");
    let running = start_with(&root, vec![server::screens::routes::<W>()], vec![]);
    let file = running.info().clone();
    let host = ("Host", format!("127.0.0.1:{}", file.port));
    let name = format!("rehearsal-{}", file.port);

    let (code, head, _) = exchange(
        file.port,
        &format!("GET /ledger?token={}&fixture=x", file.token),
        std::slice::from_ref(&host),
        b"",
    );
    assert_eq!(code, 303);
    assert_eq!(header(&head, "location"), Some("/ledger?fixture=x"));
    let cookie = header(&head, "set-cookie").unwrap();
    assert_eq!(
        cookie,
        format!("{name}={}; Path=/; HttpOnly; SameSite=Strict", file.token)
    );
    assert_eq!(header(&head, "referrer-policy"), Some("no-referrer"));

    let with = |cookie: String| vec![host.clone(), ("Cookie", cookie)];
    let call =
        |line: &str, headers: Vec<(&str, String)>| exchange(file.port, line, &headers, b"").0;
    assert_eq!(
        call(
            "GET /view/ledger",
            with(format!("a=b; {name}={}", file.token))
        ),
        200
    );
    assert_eq!(call("GET /view/ledger", with(format!("{name}=wrong"))), 401);
    assert_eq!(
        call(
            "GET /view/ledger",
            with(format!("rehearsal-1={}", file.token))
        ),
        401,
        "another server's cookie"
    );
    assert_eq!(
        call("GET /view/ledger?token=wrong", vec![host.clone()]),
        401
    );
    assert_eq!(
        call(
            &format!("POST /drop?name=a.mbox&token={}", file.token),
            vec![host.clone()]
        ),
        401,
        "the token in a query opens a GET only"
    );
    let mut elsewhere = with(format!("{name}={}", file.token));
    elsewhere.push(("Origin", "http://example.net".into()));
    assert_eq!(call("GET /view/ledger", elsewhere), 403);
}

// ---------------------------------------------------------------------------
// Sentences 2, 3, 5; done when 1 and 2.

#[test]
fn empty_ledger_checks_the_actual_recipients_and_does_not_guess_why_a_forecast_is_missing() {
    let root = world_folder("ledger-guidance");
    let clock = clock();
    clock.set(t("2026-12-07T10:30:00Z"));
    let running = screens_server(&root, &clock);
    let file = running.info();
    let guidance = || {
        let ledger = view(file, "ledger");
        assert!(rows(&ledger).is_empty());
        ledger["panels"]["forecasts"]["data"]["guidance"].clone()
    };

    // These messages are to someone other than either person in the pack.
    let mut headers = good(file);
    headers.push(("X-Rehearsal-Me", "pat@example.net".into()));
    let (code, _, _) = exchange(
        file.port,
        "POST /drop?name=mailbox.mbox",
        &headers,
        &fs::read(fixture("mail/mailbox.mbox")).unwrap(),
    );
    assert_eq!(code, 200);
    assert_eq!(guidance()["setup"], "noRecipient");

    // No scoring rule at import. Restoring it cannot turn a previous send
    // into a live forecast, even though the recipients now match.
    let pack = root.join("packs/fx");
    let away = root.join("away");
    fs::rename(&pack, &away).unwrap();
    add(file, "mail/first.mbox", "custom-source");
    assert_eq!(guidance()["setup"], "noPack");
    fs::rename(&away, &pack).unwrap();
    assert_eq!(
        guidance(),
        serde_json::json!({"state":"empty", "messages":"sent", "setup":"available"})
    );

    // A pack that cannot be read is not evidence that the pack is absent.
    fs::write(pack.join("pack.yaml"), "invalid: [").unwrap();
    assert_eq!(guidance()["setup"], "unknown");
}

#[test]
fn empty_ledger_uses_only_stored_messages_and_keeps_scope_and_mail_out_of_diagnostics() {
    let root = folder("ledger-scope");
    let running = screens_server(&root, &clock());
    let file = running.info();
    for change in [
        serde_json::json!({"action":"add","source":"mail"}),
        serde_json::json!({"action":"allow","source":"mail","on":"all","value":""}),
        serde_json::json!({"action":"block","source":"mail","on":"person","value":"dan@example.org"}),
    ] {
        let (code, body) = send_json(file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{body}");
    }
    let added = add(file, "mail/first.mbox", "mail");
    assert_eq!(added["counts"]["blocked"], 1, "{added}");
    let ledger = view(file, "ledger");
    assert_eq!(
        ledger["panels"]["forecasts"]["data"]["guidance"],
        serde_json::json!({"state":"empty", "messages":"unrecognized", "setup":"noPack"})
    );
    let text = ledger.to_string();
    for private in [
        "@",
        "Dan",
        "Maya",
        "river survey",
        "shared folder",
        "section two",
    ] {
        assert!(!text.contains(private), "{text}");
    }
}

#[test]
fn forecasts_open_on_one_archive_and_settle_on_a_later_one() {
    let root = world_folder("screens-loop");
    let clock = clock();
    clock.set(t("2026-12-07T10:30:00Z"));
    let running = screens_server(&root, &clock);
    let file = running.info().clone();

    // No forecast yet: the ledger is empty, and says so in its empty state.
    let empty = view(&file, "ledger");
    assert!(rows(&empty).is_empty());
    assert!(
        empty["panels"]["tiles"]["data"]["tiles"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    add(&file, "mail/first.mbox", "mail");
    let ledger = view(&file, "ledger");
    let open = rows(&ledger);
    assert_eq!(open.len(), 2, "{ledger:#}");
    let (maya, dan) = (row(&open, "Maya"), row(&open, "Dan"));
    assert_eq!(maya["text"], "Maya: replies within a working day");
    assert_eq!(maya["result"], "open");
    assert_eq!(dan["result"], "open");
    assert_eq!(
        ledger["panels"]["forecasts"]["data"]["guidance"]["state"],
        "awaitingReply"
    );
    assert_eq!(tile(&ledger, "Open forecasts")["value"], "2");

    // The probability on the screen is the one committed.
    let db = Db::open(&root).unwrap();
    let committed = scoring::ledger::Ledger::read(&db, Time::LATEST).unwrap();
    for f in committed.rows() {
        let Distribution::Outcomes(p) = &f.said else {
            panic!("a reply forecast is yes or no")
        };
        let shown = row(
            &open,
            if f.subject.as_str() == "maya" {
                "Maya"
            } else {
                "Dan"
            },
        );
        assert_eq!(shown["said"]["p"].as_f64().unwrap(), p["yes"] * 100.0);
    }
    assert_eq!(maya["said"]["p"], 62.0);
    assert_eq!(dan["said"]["p"], 27.0);

    // A later archive: Maya replied at noon; Dan did not, and the mail was read past
    // his window.
    clock.set(t("2026-12-10T12:00:00Z"));
    add(&file, "mail/later.mbox", "mail");
    let ledger = view(&file, "ledger");
    let settled = rows(&ledger);
    assert_eq!(settled.len(), 2, "{ledger:#}");
    let (maya, dan) = (row(&settled, "Maya"), row(&settled, "Dan"));
    assert_eq!(maya["result"], "yes", "{maya:#}");
    assert_eq!(maya["outcome"], "Yes, 2 h");
    assert_eq!(maya["said"]["p"], 62.0);
    assert_eq!(dan["result"], "silent", "{dan:#}");
    assert_eq!(dan["outcome"], "No reply");
    // Brier, (p − y)² for a yes or no question: (0.62 − 1)² = 0.1444; (0.27 − 0)² =
    // 0.0729. Beside each, the best baseline's: even odds, 0.25.
    assert_eq!(maya["score"], "0.14");
    assert_eq!(dan["score"], "0.07");
    assert_eq!(maya["baseline"], "best baseline 0.25 (global base rate)");
    assert_eq!(tile(&ledger, "Open forecasts")["value"], "0");
    assert!(
        ledger["panels"]["forecasts"]["data"]
            .get("guidance")
            .is_none()
    );
    let brier = tile(&ledger, "How close the forecasts were");
    assert_eq!(brier["value"], "0.109");
    assert_eq!(
        brier["note"],
        "Better than the simple estimate: global base rate scored 0.250 · Brier score over 2 forecasts with named outcomes, lower is better"
    );
    assert_eq!(
        tile(&ledger, "How honest the percentages were")["note"],
        "Calibration error over the 2 scored forecasts with two outcomes, lower is better"
    );
    let bins = ledger["panels"]["reliability"]["data"]["bins"]
        .as_array()
        .unwrap();
    assert_eq!(
        bins.iter().map(|b| b["n"].as_u64().unwrap()).sum::<u64>(),
        2
    );

    // The same rows as CSV, with the values unrounded.
    let (code, head, csv) = exchange(file.port, "GET /export/ledger.csv", &good(&file), b"");
    assert_eq!(code, 200);
    assert_eq!(
        header(&head, "content-type"),
        Some("text/csv; charset=utf-8")
    );
    let csv = String::from_utf8(csv).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        lines[0],
        "forecast,question,subject,template,said,due,row,result,outcome,score,best_baseline,best_baseline_score,changed"
    );
    assert_eq!(lines.len(), 3, "{csv}");
    assert!(csv.contains(",maya,fx/replies-v1,0.62,"), "{csv}");
    assert!(csv.contains(",dan,fx/replies-v1,0.27,"), "{csv}");
}

// ---------------------------------------------------------------------------
// Issue #53: two requests to the same people in the same second are four questions.

/// `archive` added through the importer `format`, as source `mail`.
fn add_as(file: &ServerFile, archive: &str, format: &str) -> serde_json::Value {
    let (code, body) = send_json(
        file,
        "POST",
        "/add",
        &serde_json::json!({
            "path": fixture(archive),
            "format": format,
            "source": "mail",
            "me": ["sam@example.com"],
        }),
    );
    assert_eq!(code, 200, "{body}");
    body
}

/// Each forecast's subject and the Message-ID of the request that opened it, sorted.
fn requests(root: &Path) -> Vec<(String, String)> {
    let db = Db::open(root).unwrap();
    let ingest = ingest::Ingest::open(&db).unwrap();
    let ledger = scoring::ledger::Ledger::read(&db, Time::LATEST).unwrap();
    let mut out: Vec<(String, String)> = ledger
        .forecasts()
        .iter()
        .map(|f| {
            let request = match &f.question.stimulus {
                Some(id) => ingest.seen_via(id).unwrap().remove(0).native_id,
                None => "no request named".to_owned(),
            };
            (f.question.subject.to_string(), request)
        })
        .collect();
    out.sort();
    out
}

fn four() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for who in ["dan", "maya"] {
        for id in ["<s1.sam@example.com>", "<s3.sam@example.com>"] {
            out.push((who.to_owned(), id.to_owned()));
        }
    }
    out
}

#[test]
fn two_requests_in_the_same_second_open_four_forecasts_once_through_replays_and_a_restart() {
    let root = world_folder("screens-same-second");
    let clock = clock();
    clock.set(t("2026-12-07T10:30:00Z"));
    let running = screens_server(&root, &clock);
    let file = running.info().clone();

    // Two requests sent at 10:00:00 to Maya and Dan, in two conversations.
    let body = add_as(&file, "mail/same-second.mbox", "mbox");
    assert_eq!(body["counts"]["added"], 3, "{body}");
    assert_eq!(requests(&root), four());
    let open = rows(&view(&file, "ledger"));
    assert_eq!(open.len(), 4, "{open:#?}");
    assert_eq!(tile(&view(&file, "ledger"), "Open forecasts")["value"], "4");

    // The same file again, then the same mail as Gmail's export: nothing new.
    for format in ["mbox", "takeout"] {
        let body = add_as(&file, "mail/same-second.mbox", format);
        assert_eq!(body["counts"]["added"], 0, "{format}: {body}");
        assert_eq!(requests(&root), four(), "{format}");
    }

    // After a restart, the same file once more: nothing new.
    drop(running);
    let running = screens_server(&root, &clock);
    let file = running.info().clone();
    let body = add_as(&file, "mail/same-second.mbox", "mbox");
    assert_eq!(body["counts"]["added"], 0, "{body}");
    assert_eq!(requests(&root), four());

    // Maya answers the river survey at noon; Dan answers neither request, and the mail
    // is read past his window. Each forecast is settled by a row of its own.
    clock.set(t("2026-12-10T12:00:00Z"));
    add(&file, "mail/later.mbox", "mail");
    let db = Db::open(&root).unwrap();
    let ingest = ingest::Ingest::open(&db).unwrap();
    let ledger = scoring::ledger::Ledger::read(&db, Time::LATEST).unwrap();
    let native = |id: &kernel::nouns::EventId| ingest.seen_via(id).unwrap().remove(0).native_id;
    let mut settled = Vec::new();
    for f in ledger.forecasts() {
        let rows = ledger.settlements(&f.id);
        assert_eq!(rows.len(), 1, "one row for {}", f.id);
        let request = native(f.question.stimulus.as_ref().unwrap());
        let value = match &rows[0].found {
            kernel::ledger::Resolved::Value(v) => v.as_text().unwrap().to_owned(),
            other => panic!("{other:?}"),
        };
        let cites: Vec<String> = rows[0].cites.iter().map(native).collect();
        settled.push((f.question.subject.to_string(), request, value, cites));
    }
    settled.sort();
    let dan: Vec<_> = settled.iter().filter(|s| s.0 == "dan").collect();
    assert!(
        dan.iter().all(|s| s.2 == "no" && s.3.is_empty()),
        "{dan:#?}"
    );
    let survey = settled
        .iter()
        .find(|s| s.0 == "maya" && s.1 == "<s1.sam@example.com>")
        .unwrap();
    assert_eq!(survey.2, "yes");
    assert_eq!(survey.3, ["<m2.maya@example.org>"]);
    // Her reply is in the survey's conversation, so it does not answer the other request
    // (issue #52): that forecast resolves on its own, as Dan's do.
    let other = settled
        .iter()
        .find(|s| s.0 == "maya" && s.1 == "<s3.sam@example.com>")
        .unwrap();
    assert_eq!((other.2.as_str(), other.3.len()), ("no", 0), "{other:#?}");
    assert_eq!(settled.len(), 4);
}

/// The app's hooks with the fixed model, in a process that stops right after the first
/// forecasts are committed, before the request that opened them is stored.
struct StopsAfterForecasts<'d>(Box<dyn ingest::Hooks + 'd>);

impl ingest::Hooks for StopsAfterForecasts<'_> {
    fn open(&self, db: &Db, record: &Event, now: Time) -> Result<(), String> {
        self.0.open(db, record, now)?;
        let ledger = scoring::ledger::Ledger::read(db, Time::LATEST).map_err(|e| e.0)?;
        if ledger.forecasts().is_empty() {
            Ok(())
        } else {
            Err("the process stopped".into())
        }
    }

    fn settle(&self, db: &Db, now: Time) -> Result<(), String> {
        self.0.settle(db, now)
    }
}

#[test]
fn forecasts_made_before_a_crash_are_not_made_again_when_the_mail_comes_back_through_takeout() {
    let root = world_folder("screens-same-second-crash");
    let now = t("2026-12-07T10:30:00Z");
    let db = Db::open(&root).unwrap();
    let stopped = ingest::add_file(
        &db,
        &ingest::AddFile {
            path: fixture("mail/same-second.mbox"),
            format: sources::files::Format::Mbox,
            options: sources::files::Options {
                me: vec!["sam@example.com".into()],
                ..Default::default()
            },
            source: kernel::nouns::SourceId::new("mail"),
        },
        &StopsAfterForecasts(wire::hooks::<Fixed>(&db)),
        now,
    );
    assert!(stopped.is_err());
    // The first request's two forecasts are in; the request is not stored.
    let ledger = scoring::ledger::Ledger::read(&db, Time::LATEST).unwrap();
    assert_eq!(ledger.forecasts().len(), 2);
    let stored = kernel::api::Store::read(
        &db,
        kernel::api::LogId::Observed,
        &kernel::api::Cut {
            recorded_at: Time::LATEST,
        },
    )
    .unwrap()
    .rows
    .len();
    assert_eq!(stored, 1, "only Maya's draft is stored");
    drop(db);

    // The app starts again, and the same mail is added as Gmail's export.
    let clock = clock();
    clock.set(now);
    let running = screens_server(&root, &clock);
    let file = running.info().clone();
    let body = add_as(&file, "mail/same-second.mbox", "takeout");
    assert_eq!(body["counts"]["added"], 2, "{body}");
    assert_eq!(requests(&root), four());
}

// ---------------------------------------------------------------------------
// Issue #52: a message in another conversation does not settle a reply forecast.

#[test]
fn a_message_in_another_conversation_leaves_the_request_open_until_the_reply() {
    let root = world_folder("screens-conversation");
    let clock = clock();
    clock.set(t("2026-12-07T10:30:00Z"));
    let running = screens_server(&root, &clock);
    let file = running.info().clone();
    add(&file, "mail/first.mbox", "mail");

    // Maya's lunch order, fifteen minutes after your request, in a thread of its own.
    let lunch = fs::read(fixture("mail/unrelated.mbox")).unwrap();
    let drop_lunch = || {
        let (code, _, body) = exchange(
            file.port,
            "POST /drop?name=unrelated.mbox",
            &good(&file),
            &lunch,
        );
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(code, 200, "{body}");
        body
    };
    assert_eq!(drop_lunch()["counts"]["added"], 1);
    let ledger = view(&file, "ledger");
    let maya = row(&rows(&ledger), "Maya").clone();
    assert_eq!(maya["result"], "open", "{maya:#}");

    // Her answer, In-Reply-To your request with no References header.
    clock.set(t("2026-12-10T12:00:00Z"));
    add(&file, "mail/later.mbox", "mail");
    let settled = rows(&view(&file, "ledger"));
    let maya = row(&settled, "Maya");
    assert_eq!(maya["result"], "yes", "{maya:#}");
    assert_eq!(maya["outcome"], "Yes, 2 h");
    assert_eq!(row(&settled, "Dan")["result"], "silent");

    // Both files again add nothing, and the Ledger stays as it was.
    let db = Db::open(&root).unwrap();
    let ledger_rows = || {
        use kernel::api::{Cut, LogId, Store};
        db.read(
            LogId::Ledger,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap()
        .rows
        .len()
    };
    let before = ledger_rows();
    assert_eq!(drop_lunch()["counts"]["added"], 0);
    assert_eq!(add(&file, "mail/later.mbox", "mail")["counts"]["added"], 0);
    assert_eq!(rows(&view(&file, "ledger")), settled);
    assert_eq!(ledger_rows(), before);
}

// ---------------------------------------------------------------------------
// Sentence 2: settling runs as a scheduled job.

#[test]
fn the_scheduled_settle_closes_a_forecast_past_its_grace_with_no_new_record() {
    let root = world_folder("screens-job");
    let clock = clock();
    clock.set(t("2026-12-07T10:30:00Z"));
    let running = start(
        options(&root, &clock)
            .routes(vec![
                server::core_routes(),
                server::ingest_routes::routes::<W>(),
                server::screens::routes::<W>(),
            ])
            .jobs(vec![wire::jobs::<W>()]),
    );
    let file = running.info().clone();
    add(&file, "mail/first.mbox", "mail");
    assert!(
        rows(&view(&file, "ledger"))
            .iter()
            .all(|r| r["result"] == "open")
    );

    // Nothing more is read. A week and more past the window, the job voids both.
    clock.set(t("2026-12-18T12:00:00Z"));
    eventually("the settle job voids both forecasts", || {
        let rows = rows(&view(&file, "ledger"));
        rows.len() == 2 && rows.iter().all(|r| r["result"] == "void")
    });
    let rows = rows(&view(&file, "ledger"));
    assert!(
        rows.iter()
            .all(|r| r["reason"].as_str().is_some_and(|s| !s.is_empty()))
    );
}

// ---------------------------------------------------------------------------
// Sentence 4: Sources.

#[test]
fn sources_show_state_scope_records_and_a_stale_mark() {
    let root = world_folder("screens-sources");
    let clock = clock();
    clock.set(t("2026-12-07T10:30:00Z"));
    let running = screens_server(&root, &clock);
    let file = running.info().clone();

    add(&file, "mail/first.mbox", "mail");
    for change in [
        serde_json::json!({"action": "add", "source": "chat"}),
        serde_json::json!({"action": "add", "source": "slack", "work": true}),
        serde_json::json!({"action": "block", "source": "chat", "on": "channel", "value": "private"}),
    ] {
        let (code, body) = send_json(&file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{change}: {body}");
    }

    let sources = view(&file, "sources");
    let list = sources["panels"]["sources"]["data"]["rows"]
        .as_array()
        .unwrap();
    let by = |name: &str| list.iter().find(|r| r["name"] == name).unwrap().clone();
    let mail = by("mail");
    assert_eq!(mail["state"]["text"], "Synced", "{mail:#}");
    assert_eq!(mail["records"], "2");
    assert_eq!(mail["how"], "Export files you added");
    assert_eq!(by("chat")["state"]["text"], "Not read yet");
    assert_eq!(by("chat")["records"], "0");
    let slack = by("slack");
    assert_eq!(slack["state"]["text"], "Off");
    assert_eq!(slack["area"], "work");
    let never = sources["panels"]["never"]["data"]["items"]
        .as_array()
        .unwrap();
    assert!(
        never.iter().any(|i| i == "channel private on chat"),
        "{never:?}"
    );
    assert!(
        never
            .iter()
            .any(|i| i.as_str().unwrap().starts_with("slack: a work source"))
    );
    let home = &sources["panels"]["home"]["data"];
    assert!(
        home["figures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["label"] == "Outbound actions" && f["value"] == "none")
    );

    // Six days on, nothing new from mail: it is stale, and the ledger says what that
    // means for its forecasts.
    clock.set(t("2026-12-13T10:30:00Z"));
    let sources = view(&file, "sources");
    let list = sources["panels"]["sources"]["data"]["rows"]
        .as_array()
        .unwrap();
    let mail = list.iter().find(|r| r["name"] == "mail").unwrap();
    assert_eq!(mail["state"]["text"], "Stale", "{mail:#}");
    assert_eq!(mail["state"]["tone"], "warn");
    let ledger = view(&file, "ledger");
    let caveat = &ledger["panels"]["forecasts"]["caveat"];
    assert_eq!(caveat["kind"], "stale", "{ledger:#}");
    assert!(caveat["text"].as_str().unwrap().contains("mail"));
}

/// Issue #128, sentence 3: Sources counts the records marked automated by sender, says
/// why, and takes your word on a sender either way.
#[test]
fn sources_count_automated_senders_and_take_your_word_on_one_either_way() {
    let root = world_folder("screens-automated");
    let clock = clock();
    clock.set(t("2026-12-09T10:30:00Z"));
    let running = screens_server(&root, &clock);
    let file = running.info().clone();

    let mail = |n: usize, from: &str, header: &str, body: &str| {
        format!(
            "From {from} Tue Dec  8 10:{n:02}:00 2026\nFrom: {from}\nTo: sam@example.com\n\
             Date: Tue, 08 Dec 2026 10:{n:02}:00 +0000\nMessage-ID: <a{n}@example.org>\n\
             Subject: Note {n}\n{header}\n{body}\n\n"
        )
    };
    let mbox = root.join("notices.mbox");
    fs::write(
        &mbox,
        [
            mail(
                1,
                "builds@code.test",
                "List-Id: <builds.code.test>\n",
                "Build 1 passed.",
            ),
            mail(
                2,
                "builds@code.test",
                "List-Id: <builds.code.test>\n",
                "Build 2 passed.",
            ),
            mail(3, "noreply@example.org", "", "Your password expires."),
            mail(4, "maya@example.org", "", "Lunch on Friday?"),
        ]
        .concat(),
    )
    .unwrap();
    let (code, body) = send_json(
        &file,
        "POST",
        "/add",
        &serde_json::json!({"path": mbox, "format": "mbox", "source": "mail", "me": ["sam@example.com"]}),
    );
    assert_eq!(code, 200, "{body}");

    let panel = |file: &ServerFile| view(file, "sources")["panels"]["automated"]["data"].clone();
    let row = |panel: &serde_json::Value, who: &str| {
        panel["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["sender"] == who)
            .cloned()
    };
    let p = panel(&file);
    assert_eq!(
        p["summary"],
        "3 records from 2 senders are read as automated"
    );
    assert_eq!(
        row(&p, "builds@code.test").unwrap(),
        serde_json::json!({"sender": "builds@code.test", "records": "2", "why": "List-Id",
                           "readsAs": "automated", "yours": false})
    );
    assert_eq!(
        row(&p, "noreply@example.org").unwrap()["why"],
        "no-reply address"
    );
    assert_eq!(row(&p, "maya@example.org"), None, "a person is not listed");

    let say = |sender: &str, read_as: &str| {
        send_json(
            &file,
            "POST",
            "/senders",
            &serde_json::json!({"sender": sender, "as": read_as}),
        )
    };
    let (code, body) = say("builds@code.test", "person");
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["line"], "builds@code.test is read as a person.");
    let (code, body) = say("Maya@Example.org", "automated");
    assert_eq!(code, 200, "{body}");
    let p = panel(&file);
    assert_eq!(
        p["summary"],
        "2 records from 2 senders are read as automated"
    );
    let builds = row(&p, "builds@code.test").unwrap();
    assert_eq!(
        (&builds["readsAs"], &builds["yours"], &builds["why"]),
        (
            &serde_json::json!("person"),
            &serde_json::json!(true),
            &serde_json::json!("you said it is a person · marked for List-Id")
        )
    );
    let maya = row(&p, "maya@example.org").unwrap();
    assert_eq!(
        (&maya["readsAs"], &maya["why"], &maya["records"]),
        (
            &serde_json::json!("automated"),
            &serde_json::json!("you said it is a machine"),
            &serde_json::json!("1")
        )
    );

    let (code, _) = say("builds@code.test", "detected");
    assert_eq!(code, 200);
    assert_eq!(
        row(&panel(&file), "builds@code.test").unwrap()["yours"],
        false,
        "taking your word back lets the marks stand"
    );
    for bad in [
        serde_json::json!({"sender": "builds@code.test", "as": "maybe"}),
        serde_json::json!({"sender": "  ", "as": "person"}),
        serde_json::json!({"sender": "builds@code.test"}),
    ] {
        let (code, body) = send_json(&file, "POST", "/senders", &bad);
        assert_eq!(code, 400, "{bad}: {body}");
    }
}

// ---------------------------------------------------------------------------
// Sentence 4: a file dropped on Sources.

#[test]
fn a_dropped_file_is_kept_in_the_inbox_read_and_announced() {
    let root = world_folder("screens-drop");
    let clock = clock();
    clock.set(t("2026-12-07T10:30:00Z"));
    let running = screens_server(&root, &clock);
    let file = running.info().clone();
    // You are known from a file added before, so the drop opens your forecasts.
    add(&file, "mail/first.mbox", "mail");
    let mut events = Stream::open(&file);
    assert_eq!(events.next().0, "hello");

    let bytes = fs::read(fixture("mail/later.mbox")).unwrap();
    clock.set(t("2026-12-10T12:00:00Z"));
    let (code, _, body) = exchange(
        file.port,
        "POST /drop?name=later%20export.mbox&source=mail",
        &good(&file),
        &bytes,
    );
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["file"], "later export.mbox");
    assert_eq!(body["counts"]["added"], 2, "{body}");
    assert_eq!(
        fs::read(root.join("inbox/later export.mbox")).unwrap(),
        bytes
    );
    let (kind, data) = events.next();
    assert_eq!(kind, "drop");
    assert_eq!(data["source"], "mail");
    assert!(
        rows(&view(&file, "ledger"))
            .iter()
            .all(|r| r["result"] != "open")
    );

    // A name with no importer stores nothing.
    let (code, _, _) = exchange(
        file.port,
        "POST /drop?name=notes.txt",
        &good(&file),
        b"hello",
    );
    assert_eq!(code, 415);
    assert!(!root.join("inbox/notes.txt").exists());
}

#[path = "fixtures/history.rs"]
mod history;

#[test]
fn ledger_pages_keep_groups_ties_citations_and_whole_history_scores() {
    let root = world_folder("ledger-pages");
    let clock = clock();
    let running = screens_server(&root, &clock);
    let now = running.shared().now();
    let db = running.shared().db();
    history::populate(db, now, 103);
    let file = running.info();
    let first = view(file, "ledger");
    for bad in ["0", "not-a-number", "3&through=12"] {
        assert_eq!(get(file, &format!("/view/ledger?through={bad}")).0, 400);
    }
    let top = rows(&first);
    assert_eq!(top.len(), 51, "50 forecasts plus the superseded resolution");
    assert_eq!(top[0]["outcome"], "Yes", "the erased citation has no delay");
    assert_eq!(top[1]["outcome"], "Yes, 3 m");
    assert_eq!(top[2]["outcome"], "Yes, 2 m");
    assert_eq!(top[49]["correction"], true);
    assert_eq!(top[50]["superseded"], true);
    assert_eq!(top[50]["result"], "silent");
    let page = &first["panels"]["forecasts"]["data"]["page"];
    assert_eq!(
        page,
        &serde_json::json!({"total":103, "through":103, "size":50})
    );
    let read = |through| {
        let (code, body) = get(file, &format!("/view/ledger?through={through}"));
        assert_eq!(code, 200);
        serde_json::from_str::<serde_json::Value>(&body).unwrap()
    };
    let middle = read(53);
    let end = read(3);
    for v in [&first, &middle, &end] {
        assert_eq!(tile(v, "Scored, last 30 days")["value"], "102");
        assert_eq!(tile(v, "How close the forecasts were")["value"], "0.125");
        assert_eq!(tile(v, "How honest the percentages were")["value"], "0.25");
        let data = &v["panels"]["reliability"]["data"];
        let tracks = data["tracks"].as_array().expect("per-setup history");
        assert_eq!(tracks.len(), 1);
        let track = &tracks[0];
        assert_eq!(track["count"], 103, "no backtest or superseded answers");
        let months = track["months"].as_array().unwrap();
        assert_eq!(months.len(), 2);
        assert_eq!(months[0]["count"], 1);
        assert_eq!(months[1]["count"], 102);
        assert_eq!(months[1]["error"], 0.25);
        assert_eq!(months[1]["brier"], 0.125);
        let bins = &data["bins"];
        assert_eq!(
            bins[0],
            serde_json::json!({"n":103,"stated":75.0,"observed":100.0})
        );
    }
    let all: Vec<_> = top
        .into_iter()
        .chain(rows(&middle))
        .chain(rows(&end))
        .collect();
    let order = (1..=103)
        .rev()
        .flat_map(|i| std::iter::repeat_n(i, if i == 54 { 2 } else { 1 }));
    let expected: Vec<_> = order
        .map(|i| format!("Reader{i}: replies within a working day"))
        .collect();
    let questions = |rows: &[serde_json::Value]| {
        rows.iter()
            .map(|r| r["text"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(questions(&all), expected);
    let (code, csv) = get(file, "/export/ledger.csv");
    assert_eq!(code, 200);
    let csv_rows: Vec<_> = csv.lines().skip(1).collect();
    assert_eq!(
        csv_rows
            .iter()
            .map(|l| l.split(',').nth(1).unwrap())
            .collect::<Vec<_>>(),
        expected
    );
    assert!(csv_rows[0].contains(",resolved,yes,Yes,0.125,"));
    assert!(csv_rows[49].contains(",correction,yes,"));
    assert!(csv_rows[50].contains(",superseded,silent,"));
    // The original scoring view is the oracle for visibility at each commit.
    let ledger = scoring::ledger::Ledger::read(db, now).unwrap();
    for (row, forecast) in all
        .iter()
        .filter(|r| r["superseded"] != true)
        .zip(ledger.rows().into_iter().filter(|r| r.live))
    {
        assert_eq!(row["context"].is_null(), forecast.shown, "{}", row["text"]);
    }
    assert!(all[0]["context"].is_null());
    assert!(
        !tile(&read(53), "Scored, last 30 days")["note"]
            .as_str()
            .unwrap()
            .contains("shadow")
    );
    assert_eq!(
        all.last().unwrap()["context"],
        "No outcome was clearly ahead when this was saved"
    );
    // A second connection can append a future row. At the cut the snapshot
    // must advance even without a further write on the server connection.
    let later = now.plus(kernel::nouns::Span(30));
    history::newest(&Db::open(&root).unwrap(), later);
    assert_eq!(tile(&read(53), "Open forecasts")["value"], "0");
    clock.set(later);
    assert_eq!(tile(&read(53), "Open forecasts")["value"], "1");
    // The same anchored page still has the same rows after a tied append.
    let mut extra = ledger.forecasts()[0].clone();
    extra.id = "extra".into();
    extra.committed_at = later;
    db.append(
        kernel::api::LogId::Ledger,
        later,
        &[kernel::api::Row::Forecast(extra)],
        None,
    )
    .unwrap();
    let refreshed = read(53);
    assert_eq!(rows(&refreshed), rows(&middle));
    assert_eq!(tile(&refreshed, "Open forecasts")["value"], "2");
    clock.set(now.plus(kernel::nouns::Span(30 * 86_400)));
    let aged = read(53);
    assert_eq!(tile(&aged, "Scored, last 30 days")["value"], "0");
    assert_eq!(
        aged["panels"]["reliability"], first["panels"]["reliability"],
        "an open forecast and aging out of the tile leave the comparison intact"
    );
}

#[test]
fn calibration_keeps_setup_changes_apart_and_corrects_the_original_month() {
    use kernel::api::{LogId, Row};
    use kernel::ledger::{
        Correction, Loss, Resolution, Resolved, Rule, Score, SettledBy, SetupKey,
    };
    use kernel::nouns::Value;

    let root = world_folder("calibration-history");
    let clock = clock();
    let running = screens_server(&root, &clock);
    let db = running.shared().db();
    let world = wire::Loop::read(db).unwrap();
    let template = world.world.schema.questions.values().next().unwrap();
    let mut setup = SetupKey::for_template(
        &world.world.schema,
        &template.question,
        &world.scoring().observer_keys,
        None,
        None,
    )
    .unwrap();
    // Thirteen months followed by a new model answering the same question.
    // A late correction then changes the first visible month of the old model.
    let mut replace = None;
    for i in 0..14 {
        let at = t(&format!("{}-{:02}-05T12:00:00Z", 2027 + i / 12, 1 + i % 12));
        if i == 13 {
            setup.model = Some("revised".into());
        }
        let f = history::forecast(template, &setup, i, at);
        let answer = Resolution {
            id: format!("answer-{i}"),
            forecast: f.id.clone(),
            found: Resolved::Value(Value::Text("yes".into())),
            by: SettledBy::Rule,
            cites: vec![],
            as_of: at,
            recorded_at: at,
        };
        let score = Score {
            id: format!("score-{i}"),
            forecast: f.id.clone(),
            of: answer.id.clone(),
            rule: Rule::Brier,
            value: Loss::Number(0.0625),
            baselines: BTreeMap::new(),
            setup: setup.digest(),
            recorded_at: at,
        };
        if i == 1 {
            replace = Some(score.clone());
        }
        db.append(
            LogId::Ledger,
            at,
            &[Row::Forecast(f), Row::Resolution(answer), Row::Score(score)],
            None,
        )
        .unwrap();
    }
    let at = t("2028-03-01T12:00:00Z");
    let mut score = replace.unwrap();
    let correction = Correction {
        id: "revised".into(),
        forecast: score.forecast.clone(),
        replaces: score.of,
        found: Resolved::Value(Value::Text("no".into())),
        by: SettledBy::Rule,
        cites: vec![],
        as_of: at,
        recorded_at: at,
    };
    score.id = "corrected-score".into();
    score.of = correction.id.clone();
    score.value = Loss::Number(0.5625);
    score.recorded_at = at;
    db.append(
        LogId::Ledger,
        at,
        &[Row::Correction(correction), Row::Score(score)],
        None,
    )
    .unwrap();
    clock.set(at);
    let v = view(running.info(), "ledger");
    let tracks = v["panels"]["reliability"]["data"]["tracks"]
        .as_array()
        .unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["count"], 1);
    assert_eq!(tracks[1]["count"], 13);
    let months = tracks[1]["months"].as_array().unwrap();
    assert_eq!(months.len(), 12);
    assert_eq!(months[0]["month"], "2027-02");
    assert_eq!(months[0]["count"], 1);
    assert_eq!(months[0]["error"], 0.75);
    assert_eq!(months[0]["brier"], 0.5625);
    assert_eq!(months[11]["month"], "2028-01");
    assert_eq!(months[11]["error"], 0.25);
}
