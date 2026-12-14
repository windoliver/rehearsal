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
    (job.run)(&JobContext { db: &db, now }).unwrap();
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
    let running = start(
        options(&root, &clock).routes(vec![server::core_routes(), server::delivery::routes()]),
    );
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
    running.stop();
}
