//! Package 6.3, builds 2, 3, 10 and 11; done when 1. After "forget", a search of the
//! data folder for the person's text finds nothing: the database, the full-text and
//! vector indexes, blobs, snapshots, the cache, the logs and the entity file. Cards that
//! used the content are rebuilt; exports the app made are listed as yours to delete.
//! "Purge this source" erases the records only that source brought in.
//!
//! The search here is the test's own: each database and snapshot is decrypted into a
//! plain copy whose bytes are searched, each full-text index is queried, each blob is
//! unsealed, and every other file is read as it is.
//!
//! Every name and text is invented. Keys are files: cargo sets `$REHEARSAL_KEYCHAIN`.

#[path = "../../store/tests/support/overlap.rs"]
mod overlap;
#[path = "../../store/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{EntityId, EventId, SourceId, Time};
use memory::{Claim, Episode, Line, Memory};
use privacy::erase::{self, Subject};
use privacy::{exports, keys};
use store::Db;
use support::*;

const ODALYS: &str = "people/odalys-fenwick";
const TEODOR: &str = "people/teodor-brask";

/// Words only Odalys's content holds.
const HERS: [&str; 8] = [
    "lantern",
    "tamarind",
    "marigold",
    "o.fenwick@example.net",
    "annex",
    "odalys.fenwick@example.org",
    "forty-two crowns",
    "quillwort",
];
/// Words only Teodor's content holds: they stay.
const HIS: [&str; 1] = ["harbour crane"];

fn now() -> Time {
    t("2026-12-10T12:00:00Z")
}

/// A data folder with its key, as `rehearsal up` leaves it.
fn keyed(name: &str) -> Db {
    let root = scratch(name);
    keys::prepare(&root, false).expect("a key is made");
    Db::create(&root).expect("a new folder, made with its key")
}

fn append(db: &Db, e: kernel::nouns::Event) {
    db.append(LogId::Observed, e.recorded_at, &[Row::Event(e)], None)
        .unwrap();
}

/// Odalys's records, a version of one, an attachment, her memory, Teodor's card built on
/// her record, a cached model reply, another package's copy, her entity file, a snapshot
/// and an export. Teodor's own record stays throughout.
fn seed(db: &Db) -> PathBuf {
    let at = t("2026-11-02T09:00:00Z");
    let mut first = note(
        "e-odalys-1",
        at,
        &[ODALYS],
        "The quarterly lantern audit moves to the ninth floor annex. Bring the quillwort samples",
    );
    first
        .fields
        .insert("sender".into(), text("odalys.fenwick@example.org"));
    append(db, first);
    let mut edited = note(
        "e-odalys-2",
        t("2026-11-02T09:05:00Z"),
        &[ODALYS],
        "The quarterly lantern audit moves to the ninth floor annex on Thursday",
    );
    edited.supersedes = Some(EventId::new("e-odalys-1"));
    append(db, edited);
    append(
        db,
        note(
            "e-teodor-1",
            t("2026-11-03T10:00:00Z"),
            &[TEODOR],
            "The harbour crane schedule slips by a week, nothing else changes",
        ),
    );
    // A message names its people by handle, not in its entity list. This one reaches her
    // through the identity link ingest keeps; the next, through her entity's own email.
    let mut by_handle = note(
        "e-odalys-3",
        t("2026-11-03T11:00:00Z"),
        &[],
        "The tamarind ledger closes at noon on the second Friday",
    );
    by_handle
        .fields
        .insert("sender_id".into(), text("O.Fenwick@example.net"));
    append(db, by_handle);
    let mut to_her = note(
        "e-odalys-4",
        t("2026-11-03T12:00:00Z"),
        &[],
        "Bring the marigold depot permits before the inspection",
    );
    to_her.fields.insert(
        "recipients".into(),
        text(r#"{"to":["odalys.fenwick@example.org"],"cc":[]}"#),
    );
    append(db, to_her);
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE ingest_identity (handle TEXT NOT NULL, version INTEGER NOT NULL,
               entity TEXT, signals TEXT NOT NULL, merge TEXT, recorded_at INTEGER NOT NULL);",
        )?;
        tx.execute(
            "INSERT INTO ingest_identity VALUES ('o.fenwick@example.net', 1, ?1, '[]', NULL, 0)",
            [ODALYS],
        )
    })
    .unwrap();
    db.attach(
        &EventId::new("e-odalys-1"),
        b"Attached minutes: the audit budget is forty-two crowns, approved",
    )
    .unwrap();
    // She is an entity, and her email is one of its keys.
    db.put_kind(&person_kind(), t("2026-11-01T08:00:00Z"))
        .unwrap();
    db.put_entity(
        &person(ODALYS, "odalys.fenwick@example.org"),
        t("2026-11-01T08:00:00Z"),
    )
    .unwrap();

    let memory = Memory::open(db).unwrap();
    let line = |record: &str, from: &str, words: &str| Line {
        record: EventId::new(record),
        source: SourceId::new("mail"),
        at,
        from: from.into(),
        text: words.into(),
    };
    memory
        .store_episode(
            &Episode {
                id: "ep-audit".into(),
                thread: "t-audit".into(),
                about: vec![EntityId::new(ODALYS)],
                lines: vec![line(
                    "e-odalys-1",
                    ODALYS,
                    "The quarterly lantern audit moves to the ninth floor annex",
                )],
                importance: 0.6,
            },
            at,
        )
        .unwrap();
    memory
        .store_episode(
            &Episode {
                id: "ep-crane".into(),
                thread: "t-crane".into(),
                about: vec![EntityId::new(TEODOR)],
                lines: vec![
                    line(
                        "e-odalys-1",
                        ODALYS,
                        "The quarterly lantern audit moves to the ninth floor annex",
                    ),
                    line(
                        "e-teodor-1",
                        TEODOR,
                        "The harbour crane schedule slips by a week, nothing else changes",
                    ),
                ],
                importance: 0.4,
            },
            at,
        )
        .unwrap();
    memory
        .state(
            &Claim {
                about: EntityId::new(ODALYS),
                situation: "an audit date moves".into(),
                behaviour: "she names the lantern annex first".into(),
            },
            at,
        )
        .unwrap();
    memory
        .propose(
            &Claim {
                about: EntityId::new(TEODOR),
                situation: "a colleague moves a meeting".into(),
                behaviour: "he replies the same morning".into(),
            },
            &[EventId::new("e-odalys-1"), EventId::new("e-teodor-1")],
            at,
        )
        .unwrap();
    for who in [ODALYS, TEODOR] {
        let who = EntityId::new(who);
        let rows = memory.rows_of(&who, now()).unwrap();
        memory.write_card(&who, rows, "built", at).unwrap();
    }

    // A cached model reply, and another package's copy with a row hanging off it.
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE gateway_cache (key TEXT PRIMARY KEY, prompt TEXT NOT NULL,
               model TEXT NOT NULL, seed INTEGER NOT NULL, text TEXT NOT NULL,
               finish_reason TEXT NOT NULL, stored_at INTEGER NOT NULL);
             INSERT INTO gateway_cache VALUES ('k1',
               'Summarise: The quarterly lantern audit moves to the ninth floor annex',
               'local', 1, 'An audit moves.', 'stop', 0);
             CREATE TABLE elsewhere_items (id TEXT PRIMARY KEY, record TEXT NOT NULL,
               sentence TEXT NOT NULL);
             CREATE TABLE elsewhere_marks (item TEXT NOT NULL REFERENCES elsewhere_items (id),
               note TEXT NOT NULL);
             INSERT INTO elsewhere_items VALUES ('i-1', 'e-odalys-2', 'audit moves to Thursday');
             INSERT INTO elsewhere_marks VALUES ('i-1', 'bring the quillwort');
             INSERT INTO elsewhere_items VALUES ('i-2', 'e-teodor-1', 'the harbour crane slips');
             CREATE TABLE intake_versions (seq INTEGER PRIMARY KEY, object TEXT NOT NULL,
               file TEXT, body TEXT NOT NULL, recorded_at INTEGER NOT NULL);",
        )?;
        tx.execute(
            "INSERT INTO intake_versions (object, file, body, recorded_at)
             VALUES ('entity:' || ?1, 'odalys.yaml', ?2, 0)",
            [
                ODALYS,
                &format!(
                    r#"{{"name":"Odalys Fenwick","entity":{{"id":"{ODALYS}"}},"description":"keeps the lantern ledger"}}"#
                ),
            ],
        )
    })
    .unwrap();
    fs::write(
        db.root().join("kinds/odalys.yaml"),
        format!(
            "name: Odalys Fenwick\ndescription: keeps the lantern ledger\nentity:\n  id: {ODALYS}\n"
        ),
    )
    .unwrap();

    db.snapshot(t("2026-11-04T00:00:00Z")).unwrap();
    let to = db.root().with_extension("rhx");
    let _ = fs::remove_file(&to);
    exports::export(db, &to, t("2026-11-04T01:00:00Z")).unwrap();
    to
}

/// A plain copy of an encrypted database file, for searching its bytes.
fn decrypted(db: &Db, file: &Path) -> Vec<u8> {
    let dir = scratch("plain");
    fs::create_dir_all(&dir).unwrap();
    let plain = dir.join("copy.db");
    fs::write(&plain, b"").unwrap();
    let conn = db.open_copy(file).unwrap();
    conn.execute(
        "ATTACH DATABASE ?1 AS plain KEY ''",
        [plain.to_str().unwrap()],
    )
    .unwrap();
    conn.query_row("SELECT sqlcipher_export('plain')", [], |_| Ok(()))
        .unwrap();
    conn.execute("DETACH DATABASE plain", []).unwrap();
    let bytes = fs::read(&plain).unwrap();
    fs::remove_file(&plain).unwrap();
    bytes
}

/// What each full-text index finds for a word.
fn index_hits(db: &Db, file: &Path, word: &str) -> Vec<String> {
    let conn = db.open_copy(file).unwrap();
    let mut q = conn
        .prepare("SELECT name FROM sqlite_schema WHERE sql LIKE 'CREATE VIRTUAL TABLE%fts5%'")
        .unwrap();
    let names: Vec<String> = q
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    names
        .into_iter()
        .filter(|t| {
            let sql = format!("SELECT count(*) FROM \"{t}\" WHERE \"{t}\" MATCH ?1");
            conn.query_row(&sql, [format!("\"{word}\"")], |r| r.get::<_, i64>(0))
                .unwrap()
                > 0
        })
        .collect()
}

fn every_file(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            every_file(&path, into);
        } else {
            into.push(path);
        }
    }
}

/// Every place in the data folder that holds one of the words, decrypted.
fn search(db: &Db, words: &[&str]) -> Vec<String> {
    let root = db.root();
    let mut found = Vec::new();
    let mut files = Vec::new();
    every_file(root, &mut files);
    for file in files {
        let rel = file.strip_prefix(root).unwrap().display().to_string();
        let is_db = file.extension().is_some_and(|x| x == "db");
        let bytes = if is_db {
            for word in words.iter().filter(|w| !w.contains(['@', ' ', '-'])) {
                for index in index_hits(db, &file, word) {
                    found.push(format!("{rel} · index {index}: {word}"));
                }
            }
            decrypted(db, &file)
        } else if rel.starts_with("blobs/") {
            let name = file.file_name().unwrap().to_str().unwrap();
            store::read_blob(root, name).unwrap().unwrap()
        } else {
            fs::read(&file).unwrap()
        };
        for word in words {
            if contains(&bytes, word.as_bytes()) {
                found.push(format!("{rel}: {word}"));
            }
        }
    }
    found
}

#[test]
fn after_forget_a_search_of_the_folder_finds_nothing_of_theirs() {
    let db = keyed("forget-all");
    let export = seed(&db);
    let before = search(&db, &HERS);
    for place in [
        "rehearsal.db: lantern",
        "rehearsal.db · index search: lantern",
        "rehearsal.db · index memory_search: lantern",
        "rehearsal.db: odalys.fenwick@example.org",
        "kinds/odalys.yaml: lantern",
    ] {
        assert!(
            before.contains(&place.to_owned()),
            "seeded {place}: {before:#?}"
        );
    }
    assert!(
        before.iter().any(|p| p.starts_with("snapshots/")),
        "{before:#?}"
    );
    assert!(
        before.iter().any(|p| p.starts_with("blobs/")),
        "{before:#?}"
    );

    let who = Subject::Person(vec![EntityId::new(ODALYS)]);
    let plan = erase::plan(&db, &who).unwrap();
    assert_eq!(
        plan.records, 4,
        "her record, its version, and the two that name her by handle: {plan:?}"
    );
    assert_eq!(plan.files, vec!["kinds/odalys.yaml".to_owned()]);
    assert_eq!(plan.snapshots, 1);
    assert_eq!(plan.cached, 1);
    assert_eq!(plan.exports.len(), 1, "the export is listed as yours");
    let lines = plan.lines().join("\n");
    assert!(lines.contains("4 records"), "{lines}");
    assert!(lines.contains(&export.display().to_string()), "{lines}");

    let done = erase::erase(&db, &who, now()).unwrap();
    let left = search(&db, &HERS);
    assert!(left.is_empty(), "nothing of hers is left: {left:#?}");
    assert!(
        done.left.is_empty(),
        "the read-back agrees: {:?}",
        done.left
    );
    assert_eq!(done.files, vec!["kinds/odalys.yaml".to_owned()]);
    assert_eq!(
        done.rebuilt,
        vec![EntityId::new(TEODOR)],
        "Teodor's card was built on her record, and is rebuilt"
    );
    assert_eq!(done.exports.len(), 1);
    assert!(
        export.is_file(),
        "an export is yours: erasure does not touch it"
    );

    // His content stays, and every row keeps its marker.
    let his = search(&db, &HIS);
    assert!(
        his.contains(&"rehearsal.db: harbour crane".to_owned()),
        "{his:#?}"
    );
    let rows: i64 = db
        .read_sql(|c| c.query_row("SELECT count(*) FROM observed", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(rows, 5, "markers stay");
    let kept: Vec<String> = db
        .read_sql(|c| {
            let mut q = c.prepare("SELECT id FROM elsewhere_items ORDER BY id")?;
            q.query_map([], |r| r.get(0))?.collect()
        })
        .unwrap();
    assert_eq!(kept, vec!["i-2"], "only the copy of her record went");
    let versions: i64 = db
        .read_sql(|c| {
            c.query_row(
                "SELECT max(version) FROM memory_cards WHERE entity = ?1",
                [TEODOR],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(versions, 2, "a new version of his card");
}

/// What the app reads off a record names it by its id. The record's marker keeps that id, so
/// the read-back must not take it for her words.
#[test]
fn an_id_a_marker_keeps_is_not_reported_as_left() {
    let db = keyed("forget-markers");
    let id = "5d0440053e221863b8446405d106ff178b87a67bc490cc2272c32de980b69bba";
    let at = t("2026-11-02T09:00:00Z");
    append(&db, note(id, at, &[ODALYS], "The lantern audit moves"));
    let mut read = note("e-read", at, &[ODALYS], "");
    read.fields.insert("record".into(), text(id));
    append(&db, read);
    let who = Subject::Person(vec![EntityId::new(ODALYS)]);
    let done = erase::erase(&db, &who, now()).unwrap();
    assert_eq!(done.store.records, 2);
    assert!(done.left.is_empty(), "{:?}", done.left);
}

/// What was read out of her message goes with it. What anyone else sent, or may have sent,
/// stays: a reply named under her message, a document that also came as a file of its own,
/// and one attached to either of two mails that share a place in two files.
#[test]
fn only_what_was_read_out_of_her_messages_goes_with_them() {
    let db = keyed("forget-inside");
    let at = t("2026-11-02T09:00:00Z");
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE ingest_lines (record TEXT, source TEXT, account TEXT, native TEXT);",
        )
    })
    .unwrap();
    let place = "message 3 (line 40)";
    for (id, kind, about, lines) in [
        ("hers", "message", ODALYS, &["page 1"][..]),
        ("attached", "document", "", &["page 1#tally.csv#a"]),
        ("reply", "message", TEODOR, &["page 1#reply 1"]),
        ("both", "document", "", &["page 1#plan.csv#b", "plan.csv"]),
        ("placed", "message", ODALYS, &[place]),
        ("beside", "message", TEODOR, &[place]),
        (
            "either",
            "document",
            "",
            &["message 3 (line 40)#rota.csv#c"],
        ),
    ] {
        let about: Vec<&str> = Some(about).filter(|a| !a.is_empty()).into_iter().collect();
        append(&db, event(id, kind, at, &about, &[]));
        for line in lines {
            db.write_sql(|tx| {
                tx.execute(
                    "INSERT INTO ingest_lines VALUES (?1, 'mail', 'me', ?2)",
                    [id, line],
                )
            })
            .unwrap();
        }
    }
    let who = Subject::Person(vec![EntityId::new(ODALYS)]);
    erase::erase(&db, &who, now()).unwrap();
    let kept: String = db
        .read_sql(|c| {
            c.query_row(
                "SELECT group_concat(id, ' ' ORDER BY seq) FROM observed WHERE erased = 0",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(kept, "reply both beside either");
}

/// The review queue names someone by the address they were found at, and someone you typed
/// in by name alone. A namesake at another address keeps their place in it.
#[test]
fn a_namesake_keeps_their_place_in_the_review_queue() {
    let db = keyed("forget-namesake");
    let at = t("2026-11-01T08:00:00Z");
    db.put_kind(&person_kind(), at).unwrap();
    db.put_entity(&person(ODALYS, "odalys.fenwick@example.org"), at)
        .unwrap();
    db.write_sql(|tx| {
        tx.execute_batch("CREATE TABLE intake_versions (object TEXT, file TEXT, body TEXT);")?;
        tx.execute(
            "INSERT INTO intake_versions
             VALUES ('entity:' || ?1, 'odalys.yaml', '{\"name\":\"Odalys Fenwick\"}')",
            [ODALYS],
        )
    })
    .unwrap();
    for (id, from) in [
        ("found", "odalys.fenwick@example.org"),
        ("typed", ""),
        ("namesake", "odalys@example.com"),
    ] {
        let input = serde_json::json!({"name": "Odalys Fenwick", "from": from, "to": ""});
        let entry = serde_json::json!({"id": id, "draft": {"input": input}});
        let entry = [("entry", text(&entry.to_string()))];
        append_event(
            &db,
            LogId::Proposed,
            &event(id, "intake/draft", at, &[], &entry),
        );
    }
    let who = Subject::Person(vec![EntityId::new(ODALYS)]);
    erase::erase(&db, &who, now()).unwrap();
    let kept: String = db
        .read_sql(|c| {
            c.query_row(
                "SELECT json_group_array(json_extract(fields, '$.entry')) FROM proposed
                 WHERE erased = 0",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert!(
        kept.contains("odalys@example.com") && !kept.contains("found") && !kept.contains("typed"),
        "only the namesake's row stays: {kept}"
    );
}

/// Erase while another thread asks for a snapshot, as the daily job or `rehearsal
/// snapshot` may. What the erasure says is left is what a search finds: nothing.
fn erased_beside_a_snapshot(db: &Arc<Db>, subject: &Subject) {
    let (done, taken) = overlap::asking_for_snapshots(db, t("2026-11-05T00:00:00Z"), || {
        erase::erase(db, subject, now())
    });
    let done = done.unwrap();
    assert!(done.left.is_empty(), "the read-back: {:?}", done.left);
    for path in taken {
        assert!(
            contains(&decrypted(db, &path), HIS[0].as_bytes()),
            "{} is a snapshot of the rest",
            path.display()
        );
    }
}

#[test]
fn a_snapshot_asked_for_during_forget_holds_nothing_of_theirs() {
    let db = Arc::new(keyed("forget-overlap"));
    seed(&db);
    erased_beside_a_snapshot(&db, &Subject::Person(vec![EntityId::new(ODALYS)]));
    let left = search(&db, &HERS);
    assert!(left.is_empty(), "nothing of hers is left: {left:#?}");
}

/// What `purge` and a source's retention period erase.
#[test]
fn a_snapshot_asked_for_while_records_are_erased_holds_none_of_them() {
    let db = Arc::new(keyed("records-overlap"));
    seed(&db);
    let record = EventId::new("e-odalys-3");
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO elsewhere_items VALUES ('i-3', ?1, 'a copied tamarind line')",
            [record.as_str()],
        )
    })
    .unwrap();
    fs::remove_file(&db.snapshots().unwrap()[0]).unwrap();
    db.snapshot(t("2026-11-04T02:00:00Z")).unwrap();
    erased_beside_a_snapshot(&db, &Subject::Records([record].into()));
    let left = search(&db, &["tamarind"]);
    assert!(left.is_empty(), "nothing of the record is left: {left:#?}");
}

#[test]
fn purge_erases_what_only_that_source_brought_in() {
    let db = keyed("purge");
    let at = t("2026-11-05T09:00:00Z");
    for (id, words) in [
        (
            "e-chat-1",
            "Only the chat source carried this quillwort remark today",
        ),
        (
            "e-both-1",
            "Both sources carried this harbour crane remark today",
        ),
        (
            "e-mail-1",
            "Only the mail source carried this other remark today",
        ),
    ] {
        append(&db, note(id, at, &[TEODOR], words));
    }
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE ingest_lines (seq INTEGER PRIMARY KEY, record TEXT NOT NULL,
               source TEXT NOT NULL, account TEXT NOT NULL, native TEXT NOT NULL);
             INSERT INTO ingest_lines (record, source, account, native) VALUES
               ('e-chat-1', 'chat', 'a', '1'), ('e-both-1', 'chat', 'a', '2'),
               ('e-both-1', 'mail', 'b', '3'), ('e-mail-1', 'mail', 'b', '4');",
        )
    })
    .unwrap();
    let records = erase::records_of_source(&db, "chat", None).unwrap();
    assert_eq!(
        records
            .into_iter()
            .map(|e| e.as_str().to_owned())
            .collect::<Vec<_>>(),
        vec!["e-chat-1"],
        "a record another source also brought in stays"
    );
    let older = erase::records_of_source(&db, "chat", Some(at)).unwrap();
    assert!(
        older.is_empty(),
        "retention takes only records older than its period"
    );

    let subject = Subject::Records(erase::records_of_source(&db, "chat", None).unwrap());
    let plan = erase::plan(&db, &subject).unwrap();
    assert_eq!(plan.records, 1);
    let done = erase::erase(&db, &subject, now()).unwrap();
    assert!(done.left.is_empty(), "{:?}", done.left);
    assert!(search(&db, &["quillwort"]).is_empty());
    assert_eq!(
        search(&db, &["harbour crane"]).len(),
        1,
        "the shared record stays"
    );
}

#[test]
fn an_export_opens_only_with_the_folders_key_and_holds_the_folder() {
    let db = keyed("export");
    append(
        &db,
        note(
            "e-1",
            t("2026-11-05T09:00:00Z"),
            &[TEODOR],
            "the harbour crane remark",
        ),
    );
    let to = db.root().with_extension("rhx");
    let _ = fs::remove_file(&to);
    let made = exports::export(&db, &to, now()).unwrap();
    assert_eq!(made.path, to.display().to_string());
    let bytes = fs::read(&to).unwrap();
    assert!(!contains(&bytes, b"harbour"), "the archive is encrypted");

    let k = store::key::find(db.root()).unwrap().unwrap();
    let entries = exports::open(&to, &k).unwrap();
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"rehearsal.db"), "{names:?}");
    assert!(names.contains(&"key.id"), "{names:?}");
    assert!(exports::open(&to, &store::key::Key::from_bytes([9; 32])).is_err());

    let mut cut = bytes.clone();
    cut.truncate(bytes.len() - 5);
    fs::write(&to, &cut).unwrap();
    assert!(
        exports::open(&to, &k).is_err(),
        "a cut-short export is refused"
    );

    assert!(
        exports::export(&db, &db.root().join("inside.rhx"), now()).is_err(),
        "an export inside the data folder is refused"
    );
    assert_eq!(exports::list(&db).unwrap().len(), 1);
}

/// What another computer has once it restores: its folder, file for file, and the key.
fn files_of(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    every_file(root, &mut files);
    let mut out: Vec<(String, Vec<u8>)> = files
        .into_iter()
        .map(|f| {
            let rel = f.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            let bytes = fs::read(&f).unwrap();
            (rel, bytes)
        })
        .collect();
    out.sort();
    out
}

#[test]
fn an_export_restores_into_an_empty_folder_with_the_phrase_alone() {
    let db = keyed("restore-from");
    append(
        &db,
        note(
            "r-1",
            t("2026-11-05T09:00:00Z"),
            &[TEODOR],
            "the harbour crane remark",
        ),
    );
    fs::create_dir_all(db.root().join("kinds")).unwrap();
    fs::write(db.root().join("kinds/crane.yaml"), "name: Harbour crane\n").unwrap();
    let to = db.root().with_extension("rhx");
    let _ = fs::remove_file(&to);
    exports::export(&db, &to, now()).unwrap();
    let k = store::key::find(db.root()).unwrap().unwrap();
    let phrase = keys::phrase(&k);
    let id = fs::read_to_string(db.root().join("key.id")).unwrap();
    let kept = store::key::keychain_folder()
        .unwrap()
        .join(format!("{}.key", id.trim()));
    // The old computer is gone, and its keychain with it.
    let old = db.root().to_owned();
    drop(db);
    keys::delete(&old).unwrap();
    fs::remove_dir_all(&old).unwrap();
    assert!(!kept.exists());

    let new = scratch("restore-to");
    let wrong = keys::phrase(&store::key::Key::from_bytes([7; 32]));
    let refused = exports::restore(&to, &new, &wrong).unwrap_err();
    assert!(refused.contains("does not open"), "{refused}");
    assert!(!new.exists(), "a wrong phrase leaves nothing behind");
    assert!(!kept.exists(), "and keeps no key");

    fs::create_dir_all(&new).unwrap();
    fs::write(new.join("notes.txt"), "mine").unwrap();
    let refused = exports::restore(&to, &new, &phrase).unwrap_err();
    assert!(refused.contains("not empty"), "{refused}");
    assert_eq!(files_of(&new), vec![("notes.txt".into(), b"mine".to_vec())]);
    fs::remove_dir_all(&new).unwrap();

    let done = exports::restore(&to, &new, &phrase).unwrap();
    assert_eq!(done.files, 3, "the database, key.id and the kind: {done:?}");
    assert_eq!(
        fs::read_to_string(new.join("key.id")).unwrap(),
        id,
        "the same folder"
    );
    assert_eq!(
        fs::read_to_string(new.join("kinds/crane.yaml")).unwrap(),
        "name: Harbour crane\n"
    );
    assert_eq!(
        store::key::find(&new).unwrap().unwrap().hex().as_str(),
        k.hex().as_str(),
        "the key is kept again"
    );
    let back = Db::open(&new).expect("the restored folder opens with its key");
    let found = search(&back, &["harbour crane"]);
    assert!(
        found.iter().any(|f| f == "rehearsal.db: harbour crane"),
        "with its records: {found:?}"
    );
    drop(back);

    let before = files_of(&new);
    let refused = exports::restore(&to, &new, &phrase).unwrap_err();
    assert!(refused.contains("not empty"), "{refused}");
    assert_eq!(
        files_of(&new),
        before,
        "a folder with data is never written over"
    );
}
