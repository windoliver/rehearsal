//! Package 4.6 over real HTTP, on a server started in this process with a clock that
//! moves only when told, and the scheduled delivery run as the scheduler runs it: the
//! limit, batch times, review time and notifications are read from `settings.toml`
//! (Build 10); with notifications off nothing is sent to the operating system (Done
//! when 5); the check-in routes list a question and take its answer, stored as an
//! observed event from "you, in the app" (Builds 2 and 9).
//!
//! The world is the people pack in the data folder's `packs/`, its invented people in
//! the store, its invented fortnight in the observed log and a source read past it. No
//! run calls a model. The notifier records what it would show.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use advisor::delivery::{
    self, CheckInKind, Config, Delivery, Note, Notify, NudgeKind, clock as dclock,
};
use advisor::situations::{APP_SOURCE, Advisor, Cue};
use jiff::tz::TimeZone;
use kernel::api::{Cursor, Cut, LogId, Row, Store};
use kernel::nouns::{EntityId, SourceId, Span, Time, Value as Field};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, JobContext, ManualClock};
use serde_json::{Value, json};
use server::{ServerFile, settings, wire};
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

/// A data folder with the people pack, its people, its fortnight of records, and the
/// source "mail" read to `read_to`.
fn people_folder(name: &str, read_to: Time) -> PathBuf {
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
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: read_to.to_string(),
        watermark: read_to,
    };
    db.append(LogId::Observed, read_to, &[], Some(&cursor))
        .unwrap();
    root
}

/// What the notifier would have shown, by data folder.
static SHOWN: Mutex<Vec<(PathBuf, Note)>> = Mutex::new(Vec::new());

thread_local! {
    static FOLDER: std::cell::RefCell<PathBuf> = std::cell::RefCell::new(PathBuf::new());
}

/// Records each note it would show, against the folder the job runs on.
#[derive(Default)]
struct Recording;

impl Notify for Recording {
    fn send(&self, note: &Note) -> Result<(), String> {
        let root = FOLDER.with(|f| f.borrow().clone());
        SHOWN.lock().unwrap().push((root, note.clone()));
        Ok(())
    }
}

fn shown_on(root: &Path) -> Vec<Note> {
    SHOWN
        .lock()
        .unwrap()
        .iter()
        .filter(|(r, _)| r == root)
        .map(|(_, n)| n.clone())
        .collect()
}

/// The scheduled delivery, once, as the scheduler runs it.
fn deliver(root: &Path, now: Time) {
    FOLDER.with(|f| *f.borrow_mut() = root.to_path_buf());
    let db = Db::open(root).unwrap();
    let job = server::delivery::jobs::<Recording>().jobs.remove(0);
    assert_eq!(job.name, "deliver");
    (job.run)(&JobContext::new(&db, now)).unwrap();
}

/// `minutes` after midnight on the machine's clock, on 2 December 2026 (a Wednesday)
/// plus `days`.
fn local(days: i64, minutes: u32) -> Time {
    let date = jiff::civil::date(2026, 12, 2) + jiff::Span::new().days(days);
    dclock::at(&TimeZone::system(), date, minutes)
}

fn describe(root: &Path, who: &str, now: Time) -> String {
    let db = Db::open(root).unwrap();
    let world = wire::world(&db).unwrap();
    Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .describe(&format!("waiting on {who}"), Some(&EntityId::new(who)), now)
        .unwrap()
        .id
}

fn on_board(board: &Value, list: &str) -> Vec<String> {
    board[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["of"].as_str().unwrap().to_owned())
        .collect()
}

fn read(file: &ServerFile, path: &str) -> (u16, Value) {
    let (code, body) = get(file, path);
    (code, serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// Build 10 and Done when 5. The daily limit, the batch times, the review time and
/// notifications come from `settings.toml`; with notifications off, a batch with
/// something due within a day sends nothing to the operating system, and on, it sends one
/// note with counts only.
#[test]
fn the_job_reads_settings_and_with_notifications_off_sends_nothing() {
    let start = local(0, 8 * 60);
    let root = people_folder("settings-notify", start);
    fs::write(
        root.join(server::folder::SETTINGS_FILE),
        "[advisor]\ndaily_limit = 1\nbatch_times = [\"10:15\"]\nreview = \"off\"\n",
    )
    .unwrap();
    // The first run catches up on yesterday's batch time, with nothing to deliver.
    deliver(&root, local(0, 7 * 60));
    let maya = describe(&root, "maya", start);
    let planning = describe(&root, "planning", start);
    {
        let db = Db::open(&root).unwrap();
        let world = wire::world(&db).unwrap();
        let d = Delivery::new(&db, &world, Config::default()).unwrap();
        d.queue(
            NudgeKind::Situation,
            "due-tonight",
            start,
            local(0, 23 * 60),
            true,
            start,
        )
        .unwrap();
    }

    // 10:00: no batch time yet. 10:16: the one batch time, past.
    let db = Db::open(&root).unwrap();
    let world = wire::world(&db).unwrap();
    let d = Delivery::new(&db, &world, Config::default()).unwrap();
    let situations = |list: &[delivery::Nudge]| -> Vec<String> {
        list.iter()
            .filter(|n| n.kind == NudgeKind::Situation)
            .map(|n| n.of.clone())
            .collect()
    };
    deliver(&root, local(0, 10 * 60));
    let board = d.board(local(0, 10 * 60)).unwrap();
    assert!(
        situations(&board.today).is_empty(),
        "not before 10:15: {board:?}"
    );
    deliver(&root, local(0, 10 * 60 + 16));
    let board = d.board(local(0, 10 * 60 + 16)).unwrap();
    // The pack's own trigger raised Tomas's situation too: three wait for one place.
    let today = situations(&board.today);
    assert_eq!(today.len(), 1, "a limit of 1: {board:?}");
    let later = situations(&board.later);
    assert_eq!(later.len(), 2, "{board:?}");
    for described in [&maya, &planning] {
        assert!(
            today.contains(described) || later.contains(described),
            "{board:?}"
        );
    }
    assert_eq!(
        situations(&board.grouped),
        ["due-tonight"],
        "due tonight comes anyway"
    );
    assert!(
        shown_on(&root).is_empty(),
        "notifications off: nothing is sent to the operating system"
    );

    // Review "off": no review across a Monday.
    deliver(&root, local(5, 9 * 60 + 1));
    assert!(
        d.check_ins()
            .unwrap()
            .iter()
            .all(|c| c.kind != CheckInKind::Review),
        "review = \"off\""
    );

    settings::set(&root, "notifications.enabled", "on").unwrap();
    settings::set(&root, "advisor.review", "mon 09:00").unwrap();
    d.queue(
        NudgeKind::Situation,
        "due-tomorrow",
        local(6, 0),
        local(7, 8 * 60),
        true,
        local(6, 0),
    )
    .unwrap();
    deliver(&root, local(6, 10 * 60 + 16));
    let notes = shown_on(&root);
    assert_eq!(notes.len(), 1, "on: one note for the batch: {notes:?}");
    assert!(notes[0].body.contains("1 due within 24 hours"), "{notes:?}");
    assert!(
        d.check_ins()
            .unwrap()
            .iter()
            .any(|c| c.kind == CheckInKind::Review && c.fires_at == local(5, 9 * 60)),
        "review = \"mon 09:00\" from settings"
    );
}

/// Builds 2 and 9 over HTTP. `GET /delivery` and `GET /checkins` list a plan's question
/// once its cue holds; `POST /checkins/{id}/answer` takes one of its fixed answers, stored
/// as an observed event from "you, in the app".
#[test]
fn a_check_in_question_is_listed_and_answered_over_http() {
    let clock: Arc<ManualClock> = Arc::new(ManualClock::new(t("2026-12-02T12:00:00Z")));
    let now = clock.now();
    let root = people_folder("answer", now);
    let maya = describe(&root, "maya", now.plus(Span(-2 * 3_600)));
    let plan = {
        let db = Db::open(&root).unwrap();
        let world = wire::world(&db).unwrap();
        let a = Advisor::new(&db, &world, Vec::new()).unwrap();
        a.take(&maya, "people/person_ask_them", now.plus(Span(-3_600)))
            .unwrap();
        a.plan(
            &maya,
            Cue::After(Span(60)),
            "did Maya answer?",
            now.plus(Span(2 * 86_400)),
            now.plus(Span(-3_600)),
        )
        .unwrap()
    };
    let running = start(
        options(&root, &clock).routes(vec![server::core_routes(), server::delivery::routes()]),
    );
    let file = running.info().clone();

    let (code, empty) = read(&file, "/delivery");
    assert_eq!(code, 200, "{empty}");
    assert_eq!(empty["check_ins"], json!([]), "{empty}");
    assert_eq!(read(&file, "/checkins").1, json!({ "check_ins": [] }));

    deliver(&root, now);
    let (code, board) = read(&file, "/delivery");
    assert_eq!(code, 200, "{board}");
    let asked: Vec<&Value> = board["check_ins"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "plan")
        .collect();
    assert_eq!(asked.len(), 1, "{board}");
    let id = asked[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(asked[0]["plan"], json!(plan.id));
    assert_eq!(asked[0]["question"]["answers"], json!(["yes", "no"]));
    assert!(
        on_board(&board, "today").contains(&id),
        "the check-in went out in the batch: {board}"
    );

    let (code, all) = read(&file, "/checkins");
    assert_eq!(code, 200);
    assert!(
        all["check_ins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == json!(id))
    );
    assert_eq!(read(&file, &format!("/checkins/{id}")).0, 200);
    assert_eq!(read(&file, "/checkins/chk-none").0, 404);

    let path = format!("/checkins/{id}/answer");
    let (code, refused) = send_json(&file, "POST", &path, &json!({ "answer": "maybe" }));
    assert_eq!(code, 400, "only a fixed answer: {refused}");
    let (code, refused) = send_json(&file, "POST", &path, &json!({ "said": "yes" }));
    assert_eq!(code, 400, "{refused}");
    let (code, answered) = send_json(&file, "POST", &path, &json!({ "answer": "yes" }));
    assert_eq!(code, 200, "{answered}");
    assert_eq!(answered["state"], "answered", "{answered}");
    let (code, again) = send_json(&file, "POST", &path, &json!({ "answer": "no" }));
    assert_eq!(code, 409, "answered once: {again}");

    let db = Db::open(&root).unwrap();
    let event_id = answered["answer_event"].as_str().unwrap();
    let rows = db
        .read(
            LogId::Observed,
            &Cut {
                recorded_at: Time(i64::MAX / 2),
            },
        )
        .unwrap()
        .rows;
    let event = rows
        .iter()
        .find_map(|r| match r {
            Row::Event(e) if e.id.as_str() == event_id => Some(e.clone()),
            _ => None,
        })
        .expect("the answer is an observed event");
    assert_eq!(event.kind.as_str(), delivery::checkins::ANSWERED);
    assert_eq!(event.fields["source"], Field::Text(APP_SOURCE.into()));
    assert_eq!(event.fields["answer"], Field::Text("yes".into()));
}

/// #136, sentences 1 to 4, end to end. An invented calendar and an invented mailbox are
/// added through the importers. Before the weekly planning meeting, the scheduled
/// delivery sends one check-in in the batch before it, and `GET /delivery` lists what is
/// open with Maya and Tomas: her promise and yours from the mail, and his ask of
/// 3 March. The cancelled "Storage sync" delivers nothing. The promises are the
/// findings a stored extraction gives; nothing calls a model.
#[test]
fn before_a_meeting_on_an_imported_calendar_its_batch_lists_what_is_open_with_the_people_in_it() {
    use commitments::extract::FoundKind;
    use commitments::records::Record;
    use commitments::{Commitments, Extraction, Found};
    use ingest::{AddFile, NoHooks};
    use kernel::nouns::Event;
    use scoring::observe::Handles;
    use sources::files::{Format, Options as FileOptions};

    let imported = t("2026-03-13T10:00:00Z");
    let root = people_folder("meeting-prep", t("2026-03-13T09:00:00Z"));
    let db = Db::open(&root).unwrap();
    // The invite names Tomas by an address.
    let mut tomas = wire::world(&db).unwrap().entities[&EntityId::new("tomas")].clone();
    tomas
        .keys
        .insert("email".into(), "tomas@example.invalid".into());
    db.put_entity(&tomas, imported).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (file, format, source) in [
        ("calendar/meetings.ics", Format::Calendar, "calendar"),
        ("mail/meeting.mbox", Format::Mbox, "mbox"),
    ] {
        let added = ingest::add_file(
            &db,
            &AddFile {
                path: fixtures.join(file),
                format,
                options: FileOptions {
                    me: vec!["sam@example.com".into()],
                    ..FileOptions::default()
                },
                source: SourceId::new(source),
            },
            &NoHooks,
            imported,
        )
        .expect("the invented file is added");
        assert!(added.counts.added >= 2, "{file}: {:?}", added.counts);
    }

    // What a stored extraction finds in the two messages, confirmed.
    let world = wire::world(&db).unwrap();
    let people = Handles::of_world(&world);
    let observed: Vec<Event> = db
        .read(
            LogId::Observed,
            &Cut {
                recorded_at: imported,
            },
        )
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Event(e) if e.kind.as_str() == "message" => Some(e),
            _ => None,
        })
        .collect();
    let items = Commitments::open(&db).unwrap();
    for (says, what, due) in [
        (
            "I'll review the rollout plan",
            "review the rollout plan",
            None,
        ),
        (
            "I'll send you the venue list",
            "send the venue list",
            Some("2026-03-18"),
        ),
    ] {
        let message = observed
            .iter()
            .find(|e| e.fields["body_text"].as_text().unwrap().contains(says))
            .unwrap_or_else(|| panic!("{says:?} was imported: {observed:#?}"));
        let found = Found {
            sentence: says.into(),
            what: what.into(),
            owner: "author".into(),
            to: "recipient".into(),
            due: due.map(str::to_owned),
            kind: FoundKind::Other,
            confidence: 0.95,
            same_as: None,
        };
        let applied = items
            .apply(
                &Record::of(1, message.clone()),
                &Extraction {
                    found: vec![found],
                    label: "stored".into(),
                },
                &people,
                imported,
            )
            .unwrap();
        items
            .confirm(&applied.items[0], None, &people, imported)
            .unwrap();
    }

    // The scheduled delivery, at the batch before each meeting.
    let config = server::delivery::config(&wire::read_settings(&root));
    let slot = |start: &str| {
        dclock::last_slot(&config.zone, &config.batch_times, Time(t(start).0 - 1)).unwrap()
    };
    let planning = slot("2026-03-16T15:00:00Z");
    let storage = slot("2026-03-16T15:30:00Z");
    deliver(&root, planning);
    deliver(&root, storage);

    let clock: Arc<ManualClock> = Arc::new(ManualClock::new(planning));
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::delivery::routes(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let file = running.info().clone();
    let (code, board) = read(&file, "/delivery");
    assert_eq!(code, 200, "{board}");
    let meetings: Vec<&Value> = board["check_ins"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "before_meeting")
        .collect();
    let [c] = meetings.as_slice() else {
        panic!("one check-in, none for the cancelled meeting: {board:#}");
    };
    let m = &c["meeting"];
    assert_eq!(m["title"], "Weekly planning", "{c:#}");
    let who: Vec<&str> = m["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["entity"].as_str().unwrap())
        .collect();
    assert_eq!(who, ["maya", "tomas"], "{c:#}");
    assert_eq!(
        m["people"][0]["owed_to_you"][0]["what"],
        "review the rollout plan"
    );
    assert_eq!(m["people"][0]["you_owe"][0]["what"], "send the venue list");
    assert_eq!(m["people"][1]["asks"][0]["event"], "ev-06", "{c:#}");
    assert!(
        on_board(&board, "today").contains(&c["id"].as_str().unwrap().to_owned()),
        "it went out in the batch before the meeting: {board:#}"
    );
    let all = read(&file, "/checkins").1;
    assert!(
        all["check_ins"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["meeting"]["title"] != "Storage sync"),
        "a cancelled meeting delivers nothing: {all:#}"
    );

    // Issue #263: the agent's list of decisions gives the check-in only where nothing about
    // the people in the meeting is kept on this machine. A new folder keeps every source.
    let agent = || {
        let door = server::mcp::Door::new(&root, None).unwrap();
        let call = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_situations","arguments":{}}}"#;
        let reply = door.request(call, &mut |_| Err("no question".into()));
        reply.unwrap()["result"]["structuredContent"].clone()
    };
    let v = agent();
    let fired = board["check_ins"].as_array().unwrap().len();
    assert_eq!(v["withheld"]["check_ins"], fired, "{v:#}");
    for words in ["rollout", "venue", "Weekly planning", "maya", "tomas"] {
        assert!(!v.to_string().contains(words), "{words}: {v:#}");
    }
    let set = |key: &str, value: &str| server::settings::set(&root, key, value).unwrap();
    set("endpoints.default", "hosted");
    let v = agent();
    assert_eq!(v["withheld"]["check_ins"], 0, "{v:#}");
    assert!(v.to_string().contains("review the rollout plan"), "{v:#}");
    // Maya's mail stays here, and the calendar does not.
    set("endpoints.mbox", "local");
    let v = agent();
    for words in ["rollout", "venue", "Weekly planning"] {
        assert!(!v.to_string().contains(words), "{words}: {v:#}");
    }
    running.stop();
}

/// An invite names Tomas by an address.
fn name_tomas_by_address(root: &Path, at: Time) {
    let db = Db::open(root).unwrap();
    let mut tomas = wire::world(&db).unwrap().entities[&EntityId::new("tomas")].clone();
    tomas
        .keys
        .insert("email".into(), "tomas@example.invalid".into());
    db.put_entity(&tomas, at).unwrap();
}

/// Add the invented weekly planning meeting of the calendar importer's fixture: Mondays at
/// 15:00 in London with Maya and Tomas, whose ask of 3 March is open. 23 March and
/// 20 April are taken out of its rule, 30 March is cancelled, and 6 April is moved to the
/// Tuesday at 11:00.
fn add_weekly_planning(root: &Path, imported: Time) {
    name_tomas_by_address(root, imported);
    let db = Db::open(root).unwrap();
    let added = ingest::add_file(
        &db,
        &ingest::AddFile {
            path: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../sources/tests/fixtures/calendar/series.ics"),
            format: sources::files::Format::Calendar,
            options: Default::default(),
            source: SourceId::new("calendar"),
        },
        &ingest::NoHooks,
        imported,
    )
    .expect("the invented calendar is added");
    assert_eq!(added.counts.added, 3, "{:?}", added.counts);
}

/// Run the scheduled delivery at every batch after `from` up to `to`, and give the starts
/// of the meetings prepared by then, in order.
fn meetings_prepared(root: &Path, from: &str, to: &str) -> Vec<String> {
    let config = server::delivery::config(&wire::read_settings(root));
    let mut at = t(from);
    while let Some(slot) = dclock::next_slot(&config.zone, &config.batch_times, at) {
        if slot > t(to) {
            break;
        }
        deliver(root, slot);
        at = slot;
    }
    let db = Db::open(root).unwrap();
    let world = wire::world(&db).unwrap();
    let mut made: Vec<Time> = Delivery::new(&db, &world, config)
        .unwrap()
        .check_ins()
        .unwrap()
        .into_iter()
        .filter(|c| c.kind == CheckInKind::BeforeMeeting)
        .map(|c| c.due)
        .collect();
    made.sort();
    made.into_iter().map(|s| s.to_string()).collect()
}

/// #136, sentences 1 and 3, for a repeating meeting, from an imported calendar file: it is
/// prepared before each sitting, a sitting taken out of its rule or cancelled delivers
/// nothing, and a moved one is prepared at its new time and not at its old one.
#[test]
fn a_weekly_meeting_on_an_imported_calendar_is_prepared_before_each_sitting_still_on() {
    let root = people_folder("weekly-file", t("2026-03-13T09:00:00Z"));
    add_weekly_planning(&root, t("2026-03-13T10:00:00Z"));
    assert_eq!(
        meetings_prepared(&root, "2026-03-15T00:00:00Z", "2026-04-28T00:00:00Z"),
        [
            "2026-03-16T15:00:00Z",
            "2026-04-07T10:00:00Z",
            "2026-04-13T14:00:00Z",
            "2026-04-27T14:00:00Z",
        ]
    );
}

/// Sync the invented live calendar once, on the stored replies of `http`.
fn sync_calendar(
    root: &Path,
    kind: sources::live::Kind,
    http: &dyn sources::live::Transport,
    now: Time,
) {
    use sources::live::{Config as Account, Reader};

    let db = Db::open(root).unwrap();
    let source = SourceId::new("live");
    let book = privacy::Book::open(&db).unwrap();
    if book.get(&source).unwrap().is_none() {
        book.add(&source, Default::default(), now).unwrap();
        book.allow(&source, &privacy::Rule::new(privacy::On::All, ""))
            .unwrap();
    }
    let account = Account {
        kind,
        account: "sam@example.com".into(),
        container: "box".into(),
        ..Default::default()
    };
    let reader: Box<dyn kernel::api::Source> = Box::new(Reader::new(account, http, now));
    ingest::sync(&db, vec![(source, reader)], &ingest::NoHooks, now).unwrap();
}

/// The same from a live Google calendar, on stored replies. Google sends a cancelled
/// sitting as little more than its id. One of them comes in a later sync, without its
/// series. The same meeting was also added from a file, so the series is one record seen
/// by two routes, and each route names it by an id of its own.
#[test]
fn a_sitting_cancelled_on_a_synced_calendar_is_never_prepared() {
    use sources::live::{Kind, Request, Response, Transport};

    struct Reply(Value);
    impl Transport for Reply {
        fn send(&self, _: Request) -> Result<Response, String> {
            Ok(Response {
                status: 200,
                bytes: self.0.to_string().into_bytes(),
                ..Default::default()
            })
        }
    }
    let synced = |root: &Path, items: Value, now: &str| {
        let reply = Reply(json!({"items": items, "nextSyncToken": now}));
        sync_calendar(root, Kind::Calendar, &reply, t(now));
    };
    let people = json!([{"email": "sam@example.com"}, {"email": "tomas@example.invalid"}]);
    let series = json!({
        "id": "weekly", "summary": "Weekly planning", "updated": "2026-03-09T09:00:00Z",
        "organizer": {"email": "maya@example.invalid"}, "attendees": people,
        "start": {"dateTime": "2026-02-02T15:00:00Z", "timeZone": "Europe/London"},
        "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=MO", "EXDATE;TZID=Europe/London:20260323T150000"],
    });
    let cancelled = |id: &str, start: &str| {
        json!({"id": id, "status": "cancelled", "recurringEventId": "weekly",
               "originalStartTime": {"dateTime": start, "timeZone": "Europe/London"}})
    };
    let moved = json!({
        "id": "weekly_3", "summary": "Weekly planning", "updated": "2026-03-10T09:30:00Z",
        "organizer": {"email": "maya@example.invalid"}, "attendees": people,
        "recurringEventId": "weekly",
        "originalStartTime": {"dateTime": "2026-04-06T15:00:00+01:00"},
        "start": {"dateTime": "2026-04-07T11:00:00+01:00"},
    });
    for also_from_a_file in [false, true] {
        let root = people_folder(
            &format!("weekly-synced-{also_from_a_file}"),
            t("2026-03-13T09:00:00Z"),
        );
        name_tomas_by_address(&root, t("2026-03-13T10:00:00Z"));
        if also_from_a_file {
            add_weekly_planning(&root, t("2026-03-13T10:00:00Z"));
        }
        synced(
            &root,
            json!([
                cancelled("weekly_1", "2026-03-30T15:00:00+01:00"),
                moved,
                series
            ]),
            "2026-03-13T11:00:00Z",
        );
        assert_eq!(
            meetings_prepared(&root, "2026-03-15T00:00:00Z", "2026-04-08T00:00:00Z"),
            ["2026-03-16T15:00:00Z", "2026-04-07T10:00:00Z"],
            "also from a file: {also_from_a_file}"
        );
        synced(
            &root,
            json!([cancelled("weekly_4", "2026-04-13T15:00:00+01:00")]),
            "2026-04-08T09:00:00Z",
        );
        assert_eq!(
            meetings_prepared(&root, "2026-04-08T09:00:00Z", "2026-04-28T00:00:00Z")[2..],
            // The file took 20 April out as well.
            if also_from_a_file {
                vec!["2026-04-27T14:00:00Z"]
            } else {
                vec!["2026-04-20T14:00:00Z", "2026-04-27T14:00:00Z"]
            },
            "also from a file: {also_from_a_file}"
        );
    }
}

/// The same from a live Microsoft calendar, on stored replies. Its list leaves out what
/// became of a sitting, so the series is asked for. The sitting moved to a Tuesday is then
/// cancelled, and at last the series is deleted: it is no longer listed.
#[test]
fn a_weekly_meeting_on_a_synced_microsoft_calendar_is_prepared_until_it_is_deleted() {
    use sources::live::{Kind, Request, Response, Transport};

    /// The list, and the answer for the series.
    struct Graph(Value, Value);
    impl Transport for Graph {
        fn send(&self, r: Request) -> Result<Response, String> {
            let body = if r.url.contains("/events/weekly?") {
                &self.1
            } else {
                &self.0
            };
            Ok(Response {
                status: 200,
                bytes: body.to_string().into_bytes(),
                ..Default::default()
            })
        }
    }
    let meeting = |id: &str, start: &str| {
        json!({
            "id": id, "subject": "Weekly planning", "isCancelled": false,
            "lastModifiedDateTime": "2026-03-09T09:00:00Z",
            "organizer": {"emailAddress": {"address": "maya@example.invalid"}},
            "attendees": [{"emailAddress": {"address": "sam@example.com"}},
                          {"emailAddress": {"address": "tomas@example.invalid"}}],
            "start": {"dateTime": start, "timeZone": "UTC"},
        })
    };
    let mut series = meeting("weekly", "2026-02-02T15:00:00.0000000");
    series["type"] = json!("seriesMaster");
    series["originalStartTimeZone"] = json!("GMT Standard Time");
    series["recurrence"] = json!({
        "pattern": {"type": "weekly", "interval": 1, "daysOfWeek": ["monday"], "firstDayOfWeek": "sunday"},
        "range": {"type": "noEnd", "startDate": "2026-02-02", "endDate": "0001-01-01"},
    });
    let mut moved = meeting("tuesday", "2026-04-07T10:00:00.0000000");
    moved["originalStart"] = json!("2026-04-06T14:00:00Z");

    let root = people_folder("weekly-microsoft", t("2026-03-13T09:00:00Z"));
    name_tomas_by_address(&root, t("2026-03-13T10:00:00Z"));
    let synced = |listed: Value, off: Value, changed: Value, now: &str| {
        let http = Graph(
            json!({ "value": listed }),
            json!({"cancelledOccurrences": off, "exceptionOccurrences": changed}),
        );
        sync_calendar(&root, Kind::GraphCalendar, &http, t(now));
    };
    synced(
        json!([series]),
        json!(["OID.weekly.2026-03-23"]),
        json!([moved]),
        "2026-03-13T11:00:00Z",
    );
    let mut on = vec!["2026-03-16T15:00:00Z", "2026-03-30T14:00:00Z"];
    assert_eq!(
        meetings_prepared(&root, "2026-03-15T00:00:00Z", "2026-04-01T00:00:00Z"),
        on
    );
    synced(
        json!([series]),
        json!(["OID.weekly.2026-03-23", "OID.weekly.2026-04-06"]),
        json!([]),
        "2026-04-01T09:00:00Z",
    );
    on.push("2026-04-13T14:00:00Z");
    assert_eq!(
        meetings_prepared(&root, "2026-04-01T09:00:00Z", "2026-04-14T00:00:00Z"),
        on,
        "the moved sitting was cancelled"
    );
    synced(json!([]), json!([]), json!([]), "2026-04-14T09:00:00Z");
    assert_eq!(
        meetings_prepared(&root, "2026-04-14T09:00:00Z", "2026-04-28T00:00:00Z"),
        on,
        "the series was deleted"
    );
}

/// #136, sentence 3, end to end. The weekly planning meeting's check-in has gone out when
/// the calendar is added again with that meeting cancelled: the same event, organiser,
/// start and title, now `STATUS:CANCELLED`. The next run closes the check-in, and
/// `GET /delivery` no longer lists it.
#[test]
fn a_meeting_cancelled_in_a_calendar_added_again_closes_its_check_in() {
    use ingest::{AddFile, NoHooks};
    use sources::files::Format;

    let imported = t("2026-03-13T10:00:00Z");
    let root = people_folder("meeting-cancelled-again", t("2026-03-13T09:00:00Z"));
    let db = Db::open(&root).unwrap();
    // The invite names Tomas by an address; his ask of 3 March is open.
    let mut tomas = wire::world(&db).unwrap().entities[&EntityId::new("tomas")].clone();
    tomas
        .keys
        .insert("email".into(), "tomas@example.invalid".into());
    db.put_entity(&tomas, imported).unwrap();
    let add = |path: PathBuf, now: Time| {
        ingest::add_file(
            &db,
            &AddFile {
                path,
                format: Format::Calendar,
                options: Default::default(),
                source: SourceId::new("calendar"),
            },
            &NoHooks,
            now,
        )
        .expect("the invented calendar is added")
        .counts
    };
    let calendar =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/calendar/meetings.ics");
    assert_eq!(add(calendar.clone(), imported).added, 2);

    let config = server::delivery::config(&wire::read_settings(&root));
    let batch = dclock::last_slot(
        &config.zone,
        &config.batch_times,
        Time(t("2026-03-16T15:00:00Z").0 - 1),
    )
    .unwrap();
    deliver(&root, batch);
    let clock: Arc<ManualClock> = Arc::new(ManualClock::new(batch));
    let running = start(
        options(&root, &clock).routes(vec![server::core_routes(), server::delivery::routes()]),
    );
    let file = running.info().clone();
    let planning = || {
        let all = read(&file, "/checkins").1;
        let found: Vec<Value> = all["check_ins"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["meeting"]["title"] == "Weekly planning")
            .cloned()
            .collect();
        let [c] = found.as_slice() else {
            panic!("one check-in for the meeting: {all:#}");
        };
        c.clone()
    };
    let listed = |id: &str| {
        read(&file, "/delivery").1["check_ins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == id)
    };
    let before = planning();
    assert_eq!(before["state"], "open", "{before:#}");
    let id = before["id"].as_str().unwrap().to_owned();
    assert!(listed(&id));

    // Cancelled at the source ten minutes later, and the calendar added again.
    let ics = fs::read_to_string(&calendar).unwrap();
    let (planned, rest) = ics.split_once("END:VEVENT").unwrap();
    assert!(planned.contains("SUMMARY:Weekly planning") && !planned.contains("STATUS:"));
    let again = root.join("meetings-again.ics");
    let cancelled_at = batch.plus(Span(600));
    let stamp = cancelled_at.to_string().replace(['-', ':'], "");
    fs::write(
        &again,
        format!(
            "{}STATUS:CANCELLED\nEND:VEVENT{rest}",
            planned.replace(
                "LAST-MODIFIED:20260310T090000Z",
                &format!("LAST-MODIFIED:{stamp}")
            )
        ),
    )
    .unwrap();
    let counts = add(again, cancelled_at);
    assert_eq!((counts.versions, counts.unchanged), (1, 1), "{counts:?}");

    let later = batch.plus(Span(900));
    clock.set(later);
    deliver(&root, later);
    let after = planning();
    assert_eq!(after["id"], before["id"]);
    assert_eq!(after["state"], "closed", "{after:#}");
    assert_eq!(after["note"], "the meeting was cancelled or moved");
    assert!(!listed(&id));
    running.stop();
}

/// #136, sentence 3. An answer to the invite after the batch makes a new version of the
/// meeting's record. The meeting is still on, so its check-in stays.
#[test]
fn an_answer_to_the_invite_leaves_the_meeting_check_in_open() {
    use advisor::delivery::CheckInState;
    use ingest::{AddFile, NoHooks};
    use sources::files::Format;

    let imported = t("2026-03-13T10:00:00Z");
    let root = people_folder("meeting-answered", t("2026-03-13T09:00:00Z"));
    let db = Db::open(&root).unwrap();
    let mut tomas = wire::world(&db).unwrap().entities[&EntityId::new("tomas")].clone();
    tomas
        .keys
        .insert("email".into(), "tomas@example.invalid".into());
    db.put_entity(&tomas, imported).unwrap();
    let add = |path: PathBuf, now: Time| {
        ingest::add_file(
            &db,
            &AddFile {
                path,
                format: Format::Calendar,
                options: Default::default(),
                source: SourceId::new("calendar"),
            },
            &NoHooks,
            now,
        )
        .expect("the invented calendar is added")
        .counts
    };
    let calendar =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/calendar/meetings.ics");
    add(calendar.clone(), imported);
    let config = server::delivery::config(&wire::read_settings(&root));
    let batch = dclock::last_slot(
        &config.zone,
        &config.batch_times,
        Time(t("2026-03-16T15:00:00Z").0 - 1),
    )
    .unwrap();
    deliver(&root, batch);

    let answered = batch.plus(Span(600));
    let stamp = answered.to_string().replace(['-', ':'], "");
    let again = root.join("meetings-again.ics");
    let ics = fs::read_to_string(&calendar).unwrap();
    fs::write(
        &again,
        ics.replace("PARTSTAT=NEEDS-ACTION", "PARTSTAT=ACCEPTED")
            .replace(
                "LAST-MODIFIED:20260310T090000Z",
                &format!("LAST-MODIFIED:{stamp}"),
            ),
    )
    .unwrap();
    assert_eq!(add(again, answered).versions, 1);
    deliver(&root, batch.plus(Span(900)));

    let world = wire::world(&db).unwrap();
    let d = Delivery::new(&db, &world, config).unwrap();
    let all = d.check_ins().unwrap();
    let [c] = all
        .iter()
        .filter(|c| c.kind == CheckInKind::BeforeMeeting)
        .collect::<Vec<_>>()[..]
    else {
        panic!("one check-in for the meeting: {all:#?}");
    };
    assert_eq!(c.state, CheckInState::Open, "{c:#?}");
}
