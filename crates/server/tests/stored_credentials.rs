//! #147: a server started on a data folder stored before ingest masked credentials (#129)
//! masks its records once, before it serves, with the copies of their text memory and
//! promises keep: Sources counts them, memory and the items hold them masked, and outside
//! the raw items in `blobs/` no file of the folder keeps the credential.
//!
//! The credential and every name here are invented.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use commitments::records::Record as Read;
use commitments::{Commitments, NoPeople};
use ingest::{Ingest, NoHooks};
use kernel::api::{Cursor, Page, Source, SourceError};
use kernel::nouns::{Entity, EntityId, Event, EventId, KindId, SourceId};
use memory::Memory;
use privacy::{Book, Marks, On, Rule};
use serde_json::Value;
use server::{remember, wire};
use sources::files::envelope::{self, Body, Message, Origin, Recipients, Record, id_of};
use store::Db;
use support::{folder, get, start_with, t};

const SECRET: &str = "spool-of-string-fake";
/// Its words, as the key a promise is matched by keeps them.
const WORDS: &str = "spool of string fake";

/// One page of fixed events.
struct Fixed(SourceId, Vec<Event>);

impl Source for Fixed {
    fn read(&self, cursor: &Cursor) -> Result<Page, SourceError> {
        let events = if cursor.position.is_empty() {
            self.1.clone()
        } else {
            Vec::new()
        };
        Ok(Page {
            events,
            next: Cursor {
                source: self.0.clone(),
                position: "1".into(),
                watermark: t("2026-11-28T09:00:00Z"),
            },
        })
    }
}

/// Maya's chat line with the credential, as the reader hands it over.
fn line() -> Event {
    let record = Record {
        source_ts: t("2026-11-28T09:00:00Z"),
        account_id: "me@example.com".into(),
        native_id: "line 4".into(),
        edited_at: None,
        body: Body::Message(Message {
            thread_id: "kites".into(),
            sender_id: "maya@example.org".into(),
            sender_name: None,
            recipients: Recipients {
                to: vec!["me@example.com".into()],
                cc: vec![],
            },
            subject: None,
            body_text: format!("Kite login password: {SECRET} (change it after Saturday)"),
            is_from_self: false,
            channel_id: None,
            automated: None,
        }),
    };
    let mut e = envelope::envelope(
        record,
        0,
        &Origin {
            source: "chat".into(),
            fetched_at: t("2026-11-29T12:00:00Z"),
            raw_ref: String::new(),
        },
    );
    e.fields.remove("raw_ref");
    e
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

/// A data folder as a build before #129 left it: the chat line stored with its text and
/// content key as they came, handed to memory as an episode about Maya, kept as an ask
/// Maya made of you, and copied in a snapshot.
fn old_folder() -> PathBuf {
    let root = folder("stored-credentials");
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/packs/fx");
    copy_dir(&pack, &root.join("packs/fx"));
    let db = Db::open(&root).unwrap();
    let chat = SourceId::new("chat");
    let at = t("2026-11-20T09:00:00Z");
    for kind in wire::packs(&root).unwrap()[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    db.put_entity(
        &Entity {
            id: EntityId::new("maya"),
            kind: KindId::new("fx/person"),
            keys: BTreeMap::from([("email".to_owned(), "maya@example.org".into())]),
            stated: BTreeMap::new(),
        },
        at,
    )
    .unwrap();
    let book = Book::open(&db).unwrap();
    book.add(&chat, Marks::default(), at).unwrap();
    book.allow(&chat, &Rule::new(On::All, "")).unwrap();
    let ingest = Ingest::open(&db).unwrap();
    let item = line();
    let mut part = ingest
        .read(&chat, &Fixed(chat.clone(), vec![item.clone()]), at)
        .unwrap();
    let mut old = item;
    old.id = EventId::new(id_of(old.content_key.as_deref().unwrap()));
    part.staged[0].record = old.clone();
    let batch = ingest.batch(vec![part]).unwrap();
    ingest
        .commit(&batch, &NoHooks, t("2026-11-29T12:00:00Z"))
        .unwrap();
    let done = remember::remember(&db, None, t("2026-11-29T13:00:00Z")).unwrap();
    assert_eq!((done.stored, done.waiting), (1, 1), "{done:?}");
    let said = old.fields["body_text"].as_text().unwrap().to_owned();
    Commitments::open(&db)
        .unwrap()
        .asked(
            &Read::of(1, old),
            &said,
            &said,
            None,
            0.9,
            "asked you",
            &NoPeople,
            t("2026-11-29T13:00:00Z"),
        )
        .unwrap();
    db.snapshot(t("2026-11-29T14:00:00Z")).unwrap();
    root
}

/// The lines memory holds, as an extraction prompt, a persona or a card reads them.
fn remembered(root: &Path) -> Vec<String> {
    let db = Db::open(root).unwrap();
    let ids: Vec<String> = db
        .read_sql(|c| {
            let mut q = c.prepare("SELECT id FROM memory_episodes ORDER BY id")?;
            q.query_map([], |r| r.get(0))?.collect()
        })
        .unwrap();
    let memory = Memory::open(&db).unwrap();
    ids.iter()
        .flat_map(|id| memory.episode(id).unwrap().unwrap().0.lines)
        .map(|l| l.text)
        .collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// What the items list shows of each promise: what it is, and the sentence it came from.
fn promised(root: &Path) -> Vec<(String, String)> {
    let db = Db::open(root).unwrap();
    let items = Commitments::open(&db).unwrap().all().unwrap();
    items.into_iter().map(|i| (i.what, i.sentence)).collect()
}

#[test]
fn a_server_started_on_an_old_folder_masks_its_records_before_it_serves() {
    let root = old_folder();
    let db_file = root.join(store::folder::DB_FILE);
    assert!(contains(&fs::read(&db_file).unwrap(), SECRET.as_bytes()));
    assert_eq!(
        remembered(&root),
        vec![format!(
            "Kite login password: {SECRET} (change it after Saturday)"
        )]
    );

    let running = start_with(
        &root,
        vec![server::screens::routes::<ingest::Unwired>()],
        vec![],
    );
    let file = running.info().clone();
    let (code, sources) = get(&file, "/view/sources");
    assert_eq!(code, 200, "{sources}");
    let view: Value = serde_json::from_str(&sources).unwrap();
    let row = view["panels"]["sources"]["data"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "chat")
        .unwrap_or_else(|| panic!("no chat row: {view}"))
        .clone();
    assert_eq!(row["records"], "1", "{row}");
    assert_eq!(row["recordsNote"], "1 with a credential masked", "{row}");
    running.stop();

    let masked = "Kite login password: [masked credential] (change it after Saturday)";
    assert_eq!(remembered(&root), vec![masked]);
    assert_eq!(promised(&root), vec![(masked.into(), masked.into())]);
    let mut files = Vec::new();
    walk(&root, &mut files);
    for path in files {
        let bytes = fs::read(&path).unwrap();
        for needle in [SECRET, WORDS] {
            assert!(
                !contains(&bytes, needle.as_bytes()),
                "{} keeps the credential",
                path.display()
            );
        }
    }
}

#[test]
fn a_snapshot_that_cannot_be_masked_does_not_stop_the_server_or_the_rest_of_the_pass() {
    let root = old_folder();
    let snapshots = root.join(store::folder::SNAPSHOTS);
    let sound = fs::read_dir(&snapshots).unwrap().next().unwrap().unwrap();
    let sound = sound.path();
    let copy = fs::read(&sound).unwrap();
    // One that is no database, one a crash left half written, one with a damaged page, and
    // one that may not be written; each is older than the sound one, so it is reached
    // first.
    let junk = snapshots.join("2026-11-26T14-00-00Z.db");
    fs::write(&junk, b"in the way").unwrap();
    let half = snapshots.join("2026-11-27T14-00-00Z.db");
    fs::write(&half, &copy[..copy.len() / 2]).unwrap();
    let torn = snapshots.join("2026-11-25T14-00-00Z.db");
    let mut damaged = copy.clone();
    let at = (0..copy.len())
        .find(|&i| copy[i..].starts_with(SECRET.as_bytes()))
        .unwrap();
    let page = at / 4096 * 4096;
    damaged[page..page + 4096].fill(0x5a);
    fs::write(&torn, &damaged).unwrap();
    let locked = snapshots.join("2026-11-28T14-00-00Z.db");
    fs::write(&locked, &copy).unwrap();
    let mut mode = fs::metadata(&locked).unwrap().permissions();
    mode.set_readonly(true);
    fs::set_permissions(&locked, mode).unwrap();
    let bad = [&junk, &half, &torn, &locked].map(|p| (p.clone(), fs::read(p).unwrap()));

    let running = start_with(&root, vec![], vec![]);
    running.stop();

    let masked = "Kite login password: [masked credential] (change it after Saturday)";
    assert_eq!(remembered(&root), vec![masked]);
    assert_eq!(promised(&root), vec![(masked.into(), masked.into())]);
    for path in [root.join(store::folder::DB_FILE), sound] {
        let bytes = fs::read(&path).unwrap();
        for needle in [SECRET, WORDS] {
            assert!(
                !contains(&bytes, needle.as_bytes()),
                "{} keeps the credential",
                path.display()
            );
        }
    }
    for (path, before) in bad {
        assert!(fs::read(&path).unwrap() == before, "{}", path.display());
    }
}
