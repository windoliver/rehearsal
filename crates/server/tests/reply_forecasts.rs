//! Issue #151 over real HTTP: the people pack's reply questions open on the messages you
//! send, and the reply message itself settles them. The server runs in this process with
//! the app's own model, the kernel's engine, over the people pack and its invented people.
//! Mail comes in by `POST /ingest`, `POST /add` and `POST /sync`. No run calls a model.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ingest::Hooks;
use ingest::job::{self, Claim, Wire};
use kernel::api::{LogId, Row, Source, Store, commit, predicate_observers};
use kernel::engine::Frame;
use kernel::ledger::{Forecast, Origin, Resolved};
use kernel::nouns::{Event, EventId, ForecastId, SourceId, Time, Value as Found};
use kernel::questions::{Distribution, VoidReason};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::ManualClock;
use scoring::ledger::{ForecastRow, Ledger, Status};
use serde_json::{Value, json};
use server::wire::{self, Scored};
use server::{Running, ServerFile};
use sources::files::{FileSource, Format, Options};
use store::Db;
use support::*;

const YOU: &str = "sam@example.invalid";
const WITHIN: &str = "people/replies_within-v1";
const AFTER: &str = "people/reply_after-v1";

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

/// A data folder with the people pack and its invented people, and no records.
fn people(name: &str) -> PathBuf {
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
    root
}

/// The server over `root` with wiring `W`, and its sources `mail` and `work` added.
fn serve<W: Wire + 'static>(root: &Path, clock: &Arc<ManualClock>) -> Running {
    let running = start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<W>(),
        server::pack_routes::routes(),
        server::screens::routes::<W>(),
    ]));
    for source in ["mail", "work"] {
        for change in [
            json!({"action": "add", "source": source}),
            json!({"action": "allow", "source": source, "on": "all", "value": ""}),
        ] {
            let (code, body) = send_json(running.info(), "POST", "/scope", &change);
            assert_eq!(code, 200, "{change} → {body}");
        }
    }
    running
}

/// One message of an invented mailbox. `from` is an address; yours makes it one you sent.
fn message(id: &str, at: &str, from: &str, to: &str, thread: &str) -> Value {
    json!({"type": "message", "native_id": id, "source_ts": at, "thread_id": thread,
           "sender_id": from, "is_from_self": from == YOU,
           "recipients": {"to": [to], "cc": []}, "body_text": format!("an invented note, {id}")})
}

fn to_maya(id: &str, at: &str, thread: &str) -> Value {
    message(id, at, YOU, "maya@example.invalid", thread)
}

fn from_maya(id: &str, at: &str, thread: &str) -> Value {
    message(id, at, "maya@example.invalid", YOU, thread)
}

/// Hand in one page of `source`, read to `mark`. Returns the ids its records got.
fn hand_in(file: &ServerFile, source: &str, mark: &str, records: Vec<Value>) -> Vec<EventId> {
    let page = json!({"source": source, "account_id": YOU, "records": records,
                      "cursor": {"position": mark, "watermark": mark}});
    let (code, done) = send_json(file, "POST", "/ingest", &page);
    assert_eq!(code, 200, "{done}");
    done["stored"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| EventId::new(s["id"].as_str().unwrap()))
        .collect()
}

fn ledger(root: &Path) -> Ledger {
    Ledger::read(&Db::open(root).unwrap(), Time::LATEST).unwrap()
}

/// The row of `template`'s only forecast.
fn only(ledger: &Ledger, template: &str) -> ForecastRow {
    let mut rows: Vec<_> = ledger
        .rows()
        .into_iter()
        .filter(|r| r.template.as_str() == template)
        .collect();
    assert_eq!(rows.len(), 1, "{template}: {rows:#?}");
    rows.remove(0)
}

/// Each forecast's template, subject and the record that opened it, sorted.
fn opened(root: &Path) -> Vec<(String, String, String)> {
    let mut out: Vec<_> = ledger(root)
        .forecasts()
        .iter()
        .map(|f| {
            let q = &f.question;
            (
                q.template.to_string(),
                q.subject.to_string(),
                q.stimulus.as_ref().unwrap().to_string(),
            )
        })
        .collect();
    out.sort();
    out
}

/// Both reply questions about Maya, opened by `id`.
fn both(id: &EventId) -> Vec<(String, String, String)> {
    [WITHIN, AFTER]
        .iter()
        .map(|q| (q.to_string(), "maya".to_owned(), id.to_string()))
        .collect()
}

fn yes() -> Status {
    Status::Value(Found::Text("yes".into()))
}

fn no() -> Status {
    Status::Value(Found::Text("no".into()))
}

/// Mail as an mbox file holds it.
fn mbox(root: &Path, name: &str, messages: &[(&str, &str, &str, &str)]) -> PathBuf {
    let text: String = messages
        .iter()
        .map(|(id, date, from, to)| {
            format!(
                "From {from} Mon Nov 30 09:00:00 2026\nMessage-ID: <{id}@example.invalid>\n\
                 Date: {date} +0000\nFrom: {from}\nTo: {to}\nSubject: {id}\n\nAn invented note.\n\n"
            )
        })
        .collect();
    let path = root.join(name);
    fs::write(&path, text).unwrap();
    path
}

fn mail_options() -> Options {
    Options {
        me: vec![YOU.into()],
        account: Some(YOU.into()),
        ..Options::default()
    }
}

/// The app's hooks, and a reader for each mailbox file in the data folder.
struct Synced;

impl Wire for Synced {
    fn readers(db: &Db) -> Vec<(SourceId, Box<dyn Source>)> {
        ["mail", "work"]
            .iter()
            .filter(|s| db.root().join(format!("{s}.mbox")).exists())
            .map(|s| {
                let path = db.root().join(format!("{s}.mbox"));
                let source = SourceId::new(*s);
                let read_at = t("2026-12-10T12:00:00Z");
                let reader = FileSource::new(source.clone(), &path, Format::Mbox, read_at)
                    .with_options(mail_options());
                (source, Box::new(reader) as Box<dyn Source>)
            })
            .collect()
    }

    fn hooks(db: &Db) -> Box<dyn Hooks + '_> {
        <Scored as Wire>::hooks(db)
    }
}

// ---------------------------------------------------------------------------
// 1. What opens, once, whichever way the mail came

#[test]
fn a_message_to_someone_you_model_opens_both_questions_and_the_engine_plays_the_packs_event() {
    let root = people("reply-opens");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = serve::<Scored>(&root, &clock);
    let file = running.info().clone();
    let page = vec![
        from_maya("hello", "2026-11-30T09:00:00Z", "boats"),
        message(
            "stranger",
            "2026-11-30T09:30:00Z",
            YOU,
            "nobody@example.invalid",
            "other",
        ),
        to_maya("request", "2026-11-30T10:00:00Z", "boats"),
    ];
    let ids = hand_in(&file, "mail", "2026-11-30T10:05:00Z", page.clone());
    // Yours to Maya opens both. Hers opens none, and neither does yours to a stranger.
    assert_eq!(opened(&root), sorted(both(&ids[2])));

    let held = ledger(&root);
    for template in [WITHIN, AFTER] {
        let row = only(&held, template);
        assert!(row.live, "{row:?}");
        assert_eq!(row.status, Status::Open);
        assert_eq!(row.opened, t("2026-11-30T10:00:00Z"));
    }
    // The pack's assumption answers half of what reaches them, after a quarter of an hour
    // to a day. A run that was given the raw message instead of the pack's event never
    // sees a reply.
    let Distribution::Outcomes(p) = only(&held, WITHIN).said else {
        panic!("a yes or no");
    };
    assert!((0.2..0.8).contains(&p["yes"]), "{p:?}");
    let Distribution::Quantiles { unit, points } = only(&held, AFTER).said else {
        panic!("a number");
    };
    assert_eq!(unit, "hours");
    assert!(!points.is_empty(), "no delay said");
    assert!(
        points.iter().all(|q| q.value > 0.0 && q.value <= 48.0),
        "{points:?}"
    );

    // Handed in again, and edited at its source: the same request, so nothing new opens.
    hand_in(&file, "mail", "2026-11-30T10:05:00Z", page);
    let mut edited = to_maya("request", "2026-11-30T10:00:00Z", "boats");
    edited["body_text"] = "an invented note, put better".into();
    hand_in(&file, "mail", "2026-11-30T10:05:00Z", vec![edited]);
    assert_eq!(opened(&root), sorted(both(&ids[2])));
    running.stop();
}

fn sorted<T: Ord>(mut rows: Vec<T>) -> Vec<T> {
    rows.sort();
    rows
}

#[test]
fn an_added_file_and_a_sync_open_the_same_questions() {
    for by in ["add", "sync"] {
        let root = people(&format!("reply-by-{by}"));
        let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
        let running = serve::<Synced>(&root, &clock);
        let file = running.info().clone();
        let path = mbox(
            &root,
            "mail.mbox",
            &[
                (
                    "hello",
                    "Mon, 30 Nov 2026 09:00:00",
                    "maya@example.invalid",
                    YOU,
                ),
                (
                    "request",
                    "Mon, 30 Nov 2026 10:00:00",
                    YOU,
                    "maya@example.invalid",
                ),
            ],
        );
        for _ in 0..2 {
            let (code, done) = if by == "add" {
                let add = json!({"path": path, "format": "mbox", "source": "mail",
                                 "me": [YOU], "account": YOU});
                send_json(&file, "POST", "/add", &add)
            } else {
                send_json(&file, "POST", "/sync", &json!({}))
            };
            assert_eq!(code, 200, "{by}: {done}");
            let held = ledger(&root);
            assert_eq!(held.forecasts().len(), 2, "{by}");
            for template in [WITHIN, AFTER] {
                let row = only(&held, template);
                assert!(row.live && row.subject.as_str() == "maya", "{by}: {row:?}");
            }
        }
        running.stop();
    }
}

// ---------------------------------------------------------------------------
// 2. The reply settles both

#[test]
fn the_first_message_in_the_conversation_settles_both_and_is_the_record_cited() {
    let root = people("reply-settles");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = serve::<Scored>(&root, &clock);
    let file = running.info().clone();
    hand_in(
        &file,
        "mail",
        "2026-11-30T10:05:00Z",
        vec![to_maya("request", "2026-11-30T10:00:00Z", "boats")],
    );

    // She writes about something else: neither question has its answer.
    clock.set(t("2026-11-30T12:00:00Z"));
    hand_in(
        &file,
        "mail",
        "2026-11-30T12:00:00Z",
        vec![from_maya("elsewhere", "2026-11-30T11:00:00Z", "oars")],
    );
    assert!(
        ledger(&root)
            .rows()
            .iter()
            .all(|r| r.status == Status::Open)
    );

    // Two in the conversation: the first is the answer, two and a half hours on.
    clock.set(t("2026-11-30T14:00:00Z"));
    let ids = hand_in(
        &file,
        "mail",
        "2026-11-30T14:00:00Z",
        vec![
            from_maya("reply", "2026-11-30T12:30:00Z", "boats"),
            from_maya("again", "2026-11-30T13:00:00Z", "boats"),
        ],
    );
    let held = ledger(&root);
    let (within, after) = (only(&held, WITHIN), only(&held, AFTER));
    assert_eq!(within.status, yes());
    assert_eq!(after.status, Status::Value(Found::Number(2.5)));
    for row in [within, after] {
        assert_eq!(row.cites, vec![ids[0].clone()]);
        assert_eq!(row.corrections, 0);
        assert!(row.score.is_some(), "{row:?}");
    }
    running.stop();
}

// ---------------------------------------------------------------------------
// 3. Silence

#[test]
fn silence_waits_for_the_mail_that_could_carry_a_reply() {
    let root = people("reply-silence");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = serve::<Scored>(&root, &clock);
    let file = running.info().clone();
    // She has written from her work address before, so a reply could come there too.
    hand_in(
        &file,
        "work",
        "2026-11-30T09:00:00Z",
        vec![from_maya("earlier", "2026-11-20T09:00:00Z", "news")],
    );
    hand_in(
        &file,
        "mail",
        "2026-11-30T10:05:00Z",
        vec![to_maya("request", "2026-11-30T10:00:00Z", "boats")],
    );
    // Due on Wednesday at ten. Past it, with only one of the two read that far, then the
    // other: the mailbox the request went from counts although she never wrote there.
    let late = "2026-12-03T12:00:00Z";
    clock.set(t(late));
    hand_in(&file, "work", late, vec![]);
    assert!(
        ledger(&root)
            .rows()
            .iter()
            .all(|r| r.status == Status::Open)
    );
    hand_in(&file, "mail", late, vec![]);
    let held = ledger(&root);
    assert_eq!(only(&held, WITHIN).status, no());
    assert_eq!(
        only(&held, AFTER).status,
        Status::Void(VoidReason::Unanswered)
    );
    running.stop();
}

/// The ledger after one read that held the request, its reply and mail past the due time:
/// answered, with no row that ever said otherwise.
fn answered_at_once(root: &Path, why: &str) {
    let held = ledger(root);
    let (within, after) = (only(&held, WITHIN), only(&held, AFTER));
    assert_eq!(within.status, yes(), "{why}");
    assert_eq!(after.status, Status::Value(Found::Number(5.0)), "{why}");
    for row in [&within, &after] {
        assert_eq!(held.settlements(&row.id).len(), 1, "{why}: {row:?}");
    }
}

#[test]
fn a_reply_in_the_same_read_is_never_first_recorded_as_silence() {
    // Months of old mail at once, long past every grace.
    let now = "2027-03-01T12:00:00Z";
    let old = || {
        vec![
            to_maya("request", "2026-11-30T10:00:00Z", "boats"),
            from_maya("reply", "2026-11-30T15:00:00Z", "boats"),
            from_maya("since", "2026-12-20T10:00:00Z", "oars"),
        ]
    };
    for read_before in [false, true] {
        let root = people("reply-same-read");
        let clock = Arc::new(ManualClock::new(t(now)));
        let running = serve::<Scored>(&root, &clock);
        let file = running.info().clone();
        if read_before {
            // The source was already read past all of it when the old mail turned up.
            hand_in(&file, "mail", now, vec![]);
        }
        hand_in(&file, "mail", now, old());
        answered_at_once(&root, &format!("read before: {read_before}"));
        running.stop();
    }
}

#[test]
fn a_reply_another_mailbox_holds_in_the_same_sync_is_never_first_silence() {
    let root = people("reply-two-mailboxes");
    let clock = Arc::new(ManualClock::new(t("2026-12-10T12:00:00Z")));
    let running = serve::<Synced>(&root, &clock);
    let file = running.info().clone();
    // One mailbox goes from the request straight to mail past the due time; the reply is
    // in the other.
    mbox(
        &root,
        "mail.mbox",
        &[
            (
                "request",
                "Mon, 30 Nov 2026 10:00:00",
                YOU,
                "maya@example.invalid",
            ),
            (
                "since",
                "Wed, 09 Dec 2026 10:00:00",
                "nobody@example.invalid",
                YOU,
            ),
        ],
    );
    let work = mbox(
        &root,
        "work.mbox",
        &[(
            "reply",
            "Mon, 30 Nov 2026 15:00:00",
            "maya@example.invalid",
            YOU,
        )],
    );
    let text = fs::read_to_string(&work).unwrap().replace(
        "Subject: reply",
        "In-Reply-To: <request@example.invalid>\nReferences: <request@example.invalid>\nSubject: reply",
    );
    fs::write(&work, text).unwrap();
    let (code, done) = send_json(&file, "POST", "/sync", &json!({}));
    assert_eq!(code, 200, "{done}");
    answered_at_once(&root, "two mailboxes");
    running.stop();
}

#[test]
fn the_scheduled_settle_leaves_a_read_in_progress_to_settle_itself() {
    let root = people("reply-half-read");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = serve::<Scored>(&root, &clock);
    hand_in(
        running.info(),
        "mail",
        "2026-11-30T10:05:00Z",
        vec![to_maya("request", "2026-11-30T10:00:00Z", "boats")],
    );
    running.stop();

    // A month on, with its mailbox read no further: past observing, unless a read that
    // may hold the reply is still storing when the half-hourly job comes round.
    let db = Db::open(&root).unwrap();
    let now = t("2026-12-30T10:00:00Z");
    let settle = || {
        let job = wire::jobs::<Scored>().jobs.remove(0);
        (job.run)(&schedule::JobContext { db: &db, now }).unwrap();
        only(&ledger(&root), WITHIN).status
    };
    let Claim::Taken(read) = job::claim(&db, &SourceId::new("mail"), now).unwrap() else {
        panic!("nothing else reads the mailbox");
    };
    assert_eq!(settle(), Status::Open);
    job::finish(&db, read, Ok(()), now).unwrap();
    assert_eq!(settle(), Status::Void(VoidReason::NotObservable));
}

// ---------------------------------------------------------------------------
// 4. Old mail

#[test]
fn old_mail_opens_backtest_forecasts_only() {
    let root = people("reply-old");
    let clock = Arc::new(ManualClock::new(t("2027-03-01T12:00:00Z")));
    let running = serve::<Scored>(&root, &clock);
    let file = running.info().clone();
    hand_in(
        &file,
        "mail",
        "2026-12-20T10:00:00Z",
        vec![
            to_maya("answered", "2026-11-30T10:00:00Z", "boats"),
            from_maya("reply", "2026-11-30T15:00:00Z", "boats"),
            to_maya("ignored", "2026-12-07T10:00:00Z", "oars"),
            from_maya("since", "2026-12-20T10:00:00Z", "news"),
        ],
    );
    let rows = ledger(&root).rows();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter().all(|r| r.origin == Origin::Backtest),
        "{rows:?}"
    );
    let within: Vec<_> = rows
        .iter()
        .filter(|r| r.template.as_str() == WITHIN)
        .map(|r| (r.opened, r.status.clone()))
        .collect();
    assert!(within.contains(&(t("2026-11-30T10:00:00Z"), yes())));
    assert!(within.contains(&(t("2026-12-07T10:00:00Z"), no())));
    running.stop();
}

// ---------------------------------------------------------------------------
// 5. An archived pack

#[test]
fn an_archived_people_pack_opens_nothing_new_and_still_settles() {
    let root = people("reply-archived");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = serve::<Scored>(&root, &clock);
    let file = running.info().clone();
    let ids = hand_in(
        &file,
        "mail",
        "2026-11-30T10:05:00Z",
        vec![to_maya("request", "2026-11-30T10:00:00Z", "boats")],
    );
    let (code, body) = send_json(&file, "POST", "/pack/remove", &json!({"pack": "people"}));
    assert_eq!(code, 200, "{body}");
    clock.set(t("2026-11-30T16:00:00Z"));
    hand_in(
        &file,
        "mail",
        "2026-11-30T16:00:00Z",
        vec![
            from_maya("reply", "2026-11-30T15:00:00Z", "boats"),
            to_maya("another", "2026-11-30T15:30:00Z", "oars"),
        ],
    );
    assert_eq!(opened(&root), sorted(both(&ids[0])));
    answered_at_once(&root, "archived");
    running.stop();
}

#[test]
fn an_empty_ledger_counts_an_archived_people_pack_as_no_pack() {
    let root = people("reply-archived-guidance");
    // Still installed afterwards. It opens questions on orders, none on mail.
    copy_dir(
        &pack().with_file_name("delivery"),
        &root.join("packs/delivery"),
    );
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = serve::<Scored>(&root, &clock);
    let file = running.info().clone();
    let stranger = "pat@example.invalid";
    hand_in(
        &file,
        "mail",
        "2026-11-30T10:05:00Z",
        vec![message(
            "request",
            "2026-11-30T10:00:00Z",
            YOU,
            stranger,
            "boats",
        )],
    );
    let guidance = || {
        let (code, body) = get(&file, "/view/ledger");
        assert_eq!(code, 200, "{body}");
        let ledger: Value = serde_json::from_str(&body).unwrap();
        ledger["panels"]["forecasts"]["data"]["guidance"].clone()
    };
    let empty = |setup: &str| json!({"state": "empty", "messages": "sent", "setup": setup});
    assert_eq!(guidance(), empty("noRecipient"));
    let (code, body) = send_json(&file, "POST", "/pack/remove", &json!({"pack": "people"}));
    assert_eq!(code, 200, "{body}");
    assert_eq!(guidance(), empty("noPack"));
    running.stop();
}

// ---------------------------------------------------------------------------
// 6. The forecasts of a choice you took

#[test]
fn a_taken_choices_forecast_waits_for_the_packs_event_and_the_mails_does_not() {
    let root = people("reply-choice");
    let clock = Arc::new(ManualClock::new(t("2026-11-30T10:05:00Z")));
    let running = serve::<Scored>(&root, &clock);
    let file = running.info().clone();
    hand_in(
        &file,
        "mail",
        "2026-11-30T10:05:00Z",
        vec![to_maya("request", "2026-11-30T10:00:00Z", "boats")],
    );

    // The same question, as taking a choice commits it.
    let db = Db::open(&root).unwrap();
    let made = t("2026-11-30T10:05:00Z");
    let mail = ledger(&root)
        .forecasts()
        .iter()
        .find(|f| f.question.template.as_str() == WITHIN)
        .unwrap()
        .clone();
    let template = &wire::world(&db).unwrap().schema.questions[&mail.question.template];
    let question = template.fill("maya".into(), made, Vec::new());
    let frame = Frame {
        as_of: made,
        recorded_at: made,
        horizon: question.due,
        ..mail.frame.clone()
    };
    let choice = Forecast::new(
        question,
        frame,
        mail.distribution.clone(),
        Origin::Simulation,
        made,
    );
    commit(&db, &choice, &*predicate_observers()).unwrap();
    let stands = |id: &ForecastId| {
        ledger(&root)
            .current(id)
            .map(|s| (s.found.clone(), s.cites.clone()))
    };

    clock.set(t("2026-11-30T12:00:00Z"));
    let reply = hand_in(
        &file,
        "mail",
        "2026-11-30T12:00:00Z",
        vec![from_maya("answer", "2026-11-30T11:00:00Z", "boats")],
    );
    let said = Resolved::Value(Found::Text("yes".into()));
    assert_eq!(stands(&mail.id), Some((said.clone(), reply.clone())));
    assert_eq!(stands(&choice.id), None, "no pack event yet");

    // The half-hourly pass reads the reply off as the pack's event.
    let now = t("2026-11-30T12:30:00Z");
    let mut event = Event::draft(
        "people/replied",
        t("2026-11-30T11:00:00Z"),
        vec!["maya".into()],
        Default::default(),
    );
    event.id = EventId::new("read-off");
    event.recorded_at = now;
    db.append(LogId::Observed, now, &[Row::Event(event)], None)
        .unwrap();
    let job = wire::jobs::<Scored>().jobs.remove(0);
    (job.run)(&schedule::JobContext { db: &db, now }).unwrap();
    assert_eq!(
        stands(&choice.id),
        Some((said.clone(), vec![EventId::new("read-off")]))
    );
    assert_eq!(stands(&mail.id), Some((said, reply)));
    running.stop();
}
