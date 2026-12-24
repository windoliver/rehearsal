//! Shared by the ingest tests: fresh data folders, invented records in the envelope of
//! section 10, stub sources, hooks that write down what they saw, and ways to look at
//! what is stored. None of this is crate code. Every name and text here is invented.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use ingest::Hooks;
use kernel::api::{Cursor, Cut, LogId, Page, Row, Source, SourceError, Store};
use kernel::nouns::{Event, EventId, SourceId, Time, Value};
use privacy::{Book, Marks, On, Rule};
use sources::files::envelope::{self, Body, Message, Origin, Recipients, Record};
use store::Db;
use store::rusqlite::OptionalExtension;

pub const ME: &str = "me@example.com";
pub const MAYA: &str = "maya@example.org";
pub const BOB: &str = "bob@example.net";

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

pub fn hours(n: i64) -> kernel::nouns::Span {
    kernel::nouns::Span(n * 3600)
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("ingest")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder holding an empty database, copied from one made once per test binary.
pub fn folder(name: &str) -> Db {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        let root = scratch("template");
        drop(Db::create(&root).expect("a template data folder"));
        root
    });
    let root = scratch(name);
    fs::create_dir_all(&root).unwrap();
    fs::copy(
        template.join(store::folder::DB_FILE),
        root.join(store::folder::DB_FILE),
    )
    .unwrap();
    Db::open(&root).expect("the copied data folder opens")
}

pub fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

/// A fixture of the file importers of package 1.2.
pub fn importer_fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures")
        .join(rel)
}

/// Add a source that reads everything.
pub fn open_source(db: &Db, source: &str) -> SourceId {
    let id = SourceId::new(source);
    let book = Book::open(db).unwrap();
    book.add(&id, Marks::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    book.allow(&id, &Rule::new(On::All, "")).unwrap();
    id
}

/// A message in the envelope, as a reader of `source` hands it over.
pub fn message(
    source: &str,
    native: &str,
    at: Time,
    from: &str,
    to: &[&str],
    thread: &str,
    body: &str,
) -> Event {
    let record = Record {
        source_ts: at,
        account_id: "acct".into(),
        native_id: native.into(),
        edited_at: None,
        body: Body::Message(Message {
            thread_id: thread.into(),
            sender_id: from.into(),
            sender_name: None,
            recipients: Recipients {
                to: to.iter().map(|s| (*s).to_owned()).collect(),
                cc: vec![],
            },
            subject: None,
            body_text: body.into(),
            is_from_self: from == ME,
            automated: None,
            channel_id: None,
        }),
    };
    let mut e = envelope::envelope(
        record,
        0,
        &Origin {
            source: source.into(),
            fetched_at: t("2026-12-10T12:00:00Z"),
            raw_ref: String::new(),
        },
    );
    e.fields.remove("raw_ref");
    e.fields.insert("method".into(), Value::Text("api".into()));
    e
}

/// A reader over a fixed list of events, `page` at a time. Its position is the number of
/// events handed on; its watermark, the latest source time handed on.
pub struct Stub {
    pub id: SourceId,
    pub events: Vec<Event>,
    pub page: usize,
}

impl Stub {
    pub fn new(id: &SourceId, events: Vec<Event>, page: usize) -> Stub {
        Stub {
            id: id.clone(),
            events,
            page,
        }
    }
}

impl Source for Stub {
    fn read(&self, cursor: &Cursor) -> Result<Page, SourceError> {
        let from: usize = if cursor.position.is_empty() {
            0
        } else {
            cursor
                .position
                .parse()
                .map_err(|_| SourceError("bad".into()))?
        };
        let to = (from + self.page).min(self.events.len());
        let events = self.events[from..to].to_vec();
        let watermark = events
            .iter()
            .map(|e| e.at)
            .max()
            .unwrap_or(cursor.watermark)
            .max(cursor.watermark);
        Ok(Page {
            events,
            next: Cursor {
                source: self.id.clone(),
                position: to.to_string(),
                watermark,
            },
        })
    }
}

/// A reader that always fails.
pub struct Broken(pub SourceId);

impl Source for Broken {
    fn read(&self, _: &Cursor) -> Result<Page, SourceError> {
        Err(SourceError("the invented service is down".into()))
    }
}

/// What a hook saw.
#[derive(Clone, Debug, PartialEq)]
pub enum Saw {
    /// `open` for a record: whether it was already visible, and every source's watermark
    /// at that moment.
    Open {
        record: EventId,
        at: Time,
        visible: bool,
        watermarks: BTreeMap<SourceId, Time>,
    },
    /// `settle`: the records visible, and every source's watermark.
    Settle {
        visible: Vec<EventId>,
        watermarks: BTreeMap<SourceId, Time>,
    },
}

/// Hooks that write down what they saw. `open` also commits one stub forecast per record
/// into a table of the test's own, keyed by the record, as the forecaster of 2.2 keeps
/// one forecast per question.
#[derive(Default)]
pub struct Recorder {
    pub saw: RefCell<Vec<Saw>>,
}

pub fn stub_forecasts(db: &Db) -> Vec<String> {
    db.write_sql(|tx| {
        tx.execute(
            "CREATE TABLE IF NOT EXISTS stub_forecasts (record TEXT PRIMARY KEY, n INTEGER)",
            [],
        )
    })
    .unwrap();
    db.read_sql(|c| {
        let mut q = c.prepare("SELECT record FROM stub_forecasts ORDER BY record")?;
        let rows = q.query_map([], |r| r.get(0))?;
        rows.collect()
    })
    .unwrap()
}

impl Hooks for Recorder {
    fn open(&self, db: &Db, record: &Event, now: Time) -> Result<(), String> {
        let visible = observed(db).iter().any(|e| e.id == record.id);
        self.saw.borrow_mut().push(Saw::Open {
            record: record.id.clone(),
            at: record.at,
            visible,
            watermarks: watermarks(db, now),
        });
        stub_forecasts(db);
        db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO stub_forecasts (record, n) VALUES (?1, 1)",
                [record.id.as_str()],
            )
        })
        .map_err(|e| e.0)?;
        Ok(())
    }

    fn settle(&self, db: &Db, now: Time) -> Result<(), String> {
        self.saw.borrow_mut().push(Saw::Settle {
            visible: observed(db).into_iter().map(|e| e.id).collect(),
            watermarks: watermarks(db, now),
        });
        Ok(())
    }
}

/// Every row of the observed log, in the order stored.
pub fn observed(db: &Db) -> Vec<Event> {
    db.read(
        LogId::Observed,
        &Cut {
            recorded_at: Time::LATEST,
        },
    )
    .unwrap()
    .rows
    .into_iter()
    .filter_map(|r| match r {
        Row::Event(e) => Some(e),
        _ => None,
    })
    .collect()
}

pub fn watermarks(db: &Db, now: Time) -> BTreeMap<SourceId, Time> {
    db.read(LogId::Observed, &Cut { recorded_at: now })
        .unwrap()
        .watermarks
}

/// The latest cursor of a source, as stored.
pub fn stored_cursor(db: &Db, source: &str) -> Option<(String, Time)> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT position, watermark FROM watermarks WHERE source = ?1",
            [source],
            |r| Ok((r.get::<_, String>(0)?, Time(r.get::<_, i64>(1)?))),
        )
        .optional()
    })
    .unwrap()
}

pub fn text<'e>(e: &'e Event, field: &str) -> &'e str {
    e.fields
        .get(field)
        .and_then(Value::as_text)
        .unwrap_or_default()
}

/// The observed rows whose body is `body`.
pub fn with_body(db: &Db, body: &str) -> Vec<Event> {
    observed(db)
        .into_iter()
        .filter(|e| text(e, "body_text") == body)
        .collect()
}

/// The files in `blobs/`, by name.
pub fn blobs(db: &Db) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(db.root().join(store::folder::BLOBS))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Every byte under the data folder, as one lossy string: to look for text that must
/// not be there.
pub fn everything(db: &Db) -> String {
    fn walk(dir: &Path, out: &mut Vec<u8>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.extend(fs::read(&path).unwrap_or_default());
            }
        }
    }
    let mut out = Vec::new();
    walk(db.root(), &mut out);
    String::from_utf8_lossy(&out).into_owned()
}

pub fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    envelope::hex(&Sha256::digest(bytes))
}
