//! Done when 4: opening a data folder written by a newer version refuses with a clear
//! message and changes nothing. Done when 5: a database that fails the integrity check is
//! reported at open, and nothing is written to it. Builds 5, 7 and 9: migrations, the
//! integrity check at open, and the data folder of section 04.

mod support;

use std::fs;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::Time;
use store::rusqlite::Connection;
use store::{Db, OpenError, SCHEMA_VERSION};
use support::*;

/// A closed data folder with a few records in it.
fn folder_with_records(name: &str) -> std::path::PathBuf {
    let db = fresh(name);
    let at = t("2026-03-02T08:00:00Z");
    let rows: Vec<Row> = (0..200)
        .map(|i| {
            Row::Event(note(
                &format!("e-{i}"),
                at,
                &["people/ines-okafor"],
                &format!("record number {i} about the garden shed and the long fence"),
            ))
        })
        .collect();
    db.append(LogId::Observed, at, &rows, Some(&cursor("mail", "1", at)))
        .unwrap();
    let root = db.root().to_path_buf();
    drop(db);
    root
}

#[test]
fn a_new_data_folder_has_the_layout_of_section_04() {
    let db = fresh("layout");
    let root = db.root().to_path_buf();
    assert!(root.join("rehearsal.db").is_file());
    for folder in ["blobs", "snapshots", "inbox", "kinds", "packs"] {
        assert!(root.join(folder).is_dir(), "{folder}/");
    }
    assert_eq!(db.db_path(), root.join("rehearsal.db"));
    // The full-text index is compiled in.
    let fts5: i64 = db
        .read_sql(|c| {
            c.query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5')", [], |r| {
                r.get(0)
            })
        })
        .unwrap();
    assert_eq!(fts5, 1);
    drop(db);
    assert!(
        matches!(Db::create(&root), Err(OpenError::Exists(_))),
        "create does not reuse a folder"
    );
    assert!(matches!(
        Db::open(&scratch("nothing-here")),
        Err(OpenError::Missing(_))
    ));
}

#[test]
fn a_reopened_folder_keeps_its_rows_and_runs_no_migration_twice() {
    let root = folder_with_records("reopen");
    let db = Db::open(&root).unwrap();
    assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    let rows = db
        .read(
            LogId::Observed,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap();
    assert_eq!(rows.rows.len(), 200);
}

#[test]
fn an_older_folder_is_migrated_up_at_open() {
    // Version 0 is a folder from before the first migration: an empty database.
    let root = scratch("older");
    fs::create_dir_all(&root).unwrap();
    Connection::open(root.join("rehearsal.db")).unwrap();
    let db = Db::open(&root).unwrap();
    assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    for folder in ["blobs", "snapshots", "inbox", "kinds", "packs"] {
        assert!(root.join(folder).is_dir(), "{folder}/");
    }
}

#[test]
fn a_folder_written_by_a_newer_version_is_refused_and_left_as_it_was() {
    let root = folder_with_records("newer");
    {
        let conn = Connection::open(root.join("rehearsal.db")).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
    }
    let before = files(&root);

    let refused = Db::open(&root).err().expect("a newer folder is refused");
    assert_eq!(
        refused,
        OpenError::Newer {
            found: SCHEMA_VERSION + 1,
            supported: SCHEMA_VERSION
        }
    );
    let message = refused.to_string();
    assert!(message.contains("newer version"), "{message}");
    assert!(message.contains("nothing was changed"), "{message}");

    assert_eq!(files(&root), before, "not a byte or a file changes");
}

#[test]
fn a_database_that_fails_the_integrity_check_is_reported_and_not_written() {
    let root = folder_with_records("corrupt");
    let path = root.join("rehearsal.db");
    // Spoil the page headers of the last pages, where the records are, and leave the
    // first page, with the version, alone.
    let mut bytes = fs::read(&path).unwrap();
    let page = 4096;
    let pages = bytes.len() / page;
    assert!(pages > 12, "the records span several pages");
    for p in pages - 6..pages {
        for b in &mut bytes[p * page..p * page + 64] {
            *b = 0x5a;
        }
    }
    fs::write(&path, &bytes).unwrap();
    let before = files(&root);

    let refused = Db::open(&root)
        .err()
        .expect("a damaged database is reported");
    let OpenError::Corrupt(found) = &refused else {
        panic!("expected an integrity report, got {refused}");
    };
    assert!(!found.is_empty());
    assert!(refused.to_string().contains("integrity check"), "{refused}");

    assert_eq!(files(&root), before, "nothing is written to it");
}

/// Builds 1, "encryption available": with the `encryption` feature the compiled-in
/// SQLite is SQLCipher, still with FTS5, and a keyed file cannot be read without its key.
/// Keys and their storage are package 6.3's.
#[cfg(feature = "encryption")]
#[test]
fn the_encryption_build_keeps_a_keyed_file_unreadable_without_its_key() {
    let path = scratch("encrypted").with_extension("db");
    let keyed = Connection::open(&path).unwrap();
    keyed
        .pragma_update(None, "key", "an invented test key")
        .unwrap();
    let cipher: String = keyed
        .query_row("PRAGMA cipher_version", [], |r| r.get(0))
        .unwrap();
    assert!(!cipher.is_empty());
    keyed
        .execute_batch("CREATE VIRTUAL TABLE t USING fts5(text); INSERT INTO t VALUES ('quince');")
        .unwrap();
    drop(keyed);
    assert!(!contains(&fs::read(&path).unwrap(), b"quince"));
    let unkeyed = Connection::open(&path).unwrap();
    assert!(
        unkeyed
            .query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
            .is_err()
    );
}

#[test]
fn earlier_scores_keep_their_numbers_and_append_only_guard() {
    for version in [1, 2] {
        let root = scratch("decimal-upgrade");
        fs::create_dir_all(&root).unwrap();
        let conn = Connection::open(root.join("rehearsal.db")).unwrap();
        conn.execute_batch(include_str!("../src/sql/0001.sql"))
            .unwrap();
        if version == 2 {
            conn.execute_batch(include_str!("../src/sql/0002.sql"))
                .unwrap();
        }
        conn.pragma_update(None, "user_version", version).unwrap();
        conn.execute_batch(
            "INSERT INTO forecasts VALUES (1,'f','s','t','e','shadow',0,'{}','{}','{}',0);
            INSERT INTO scores VALUES (2,'old','f','r','brier',0.125,'{}','s',0,0);",
        )
        .unwrap();
        drop(conn);
        let db = Db::open(&root).unwrap();
        db.read_sql(|c| {
            assert!(c.table_exists(None, "record_evidence")?);
            let stored: (String, f64) = c.query_row(
                "SELECT typeof(value), value FROM scores WHERE id='old'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(stored, ("real".into(), 0.125));
            assert!(
                c.execute("UPDATE scores SET value=1 WHERE id='old'", [])
                    .is_err()
            );
            c.execute(
                "INSERT INTO scores VALUES (3,'exact','f','r2','pinball',?1,'{}','s',0,0)",
                [r#"{"unit":"USD","amount":"0.0001"}"#],
            )?;
            assert!(
                c.execute("DELETE FROM scores WHERE id='exact'", [])
                    .is_err()
            );
            Ok(())
        })
        .unwrap();
    }
}

/// A folder as a release with the first five migrations left it, with one forecast in it.
fn folder_at_schema_five(name: &str) -> std::path::PathBuf {
    let root = scratch(name);
    fs::create_dir_all(&root).unwrap();
    let conn = Connection::open(root.join("rehearsal.db")).unwrap();
    for sql in [
        include_str!("../src/sql/0001.sql"),
        include_str!("../src/sql/0002.sql"),
        include_str!("../src/sql/0003.sql"),
        include_str!("../src/sql/0004.sql"),
        include_str!("../src/sql/0005.sql"),
    ] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 5).unwrap();
    conn.execute(
        "INSERT INTO forecasts VALUES (1,'kept','s','t','e','shadow',0,'{}','{}','{}',0)",
        [],
    )
    .unwrap();
    root
}

fn schema_of(path: &std::path::Path) -> u32 {
    Connection::open(path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// An older version cannot open a folder a newer one has changed, so the database is
/// copied to `snapshots/` as it was, before the first change.
#[test]
fn an_upgrade_keeps_a_copy_the_older_version_can_open() {
    let root = folder_at_schema_five("upgrade-copy");
    let db = Db::open(&root).unwrap();
    assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    let kept = db.snapshots().unwrap();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(schema_of(&kept[0]), 5, "the copy is from before the change");
    let forecast: String = Connection::open(&kept[0])
        .unwrap()
        .query_row("SELECT id FROM forecasts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(forecast, "kept");

    // With nothing to change, opening it again copies nothing.
    drop(db);
    let db = Db::open(&root).unwrap();
    assert_eq!(db.snapshots().unwrap(), kept);
    // A new folder has nothing to keep.
    assert!(fresh("upgrade-new").snapshots().unwrap().is_empty());
}

#[test]
fn an_upgrade_that_cannot_keep_a_copy_changes_nothing() {
    let root = folder_at_schema_five("upgrade-no-copy");
    fs::write(root.join("snapshots"), "not a folder").unwrap();
    let before = fs::read(root.join("rehearsal.db")).unwrap();
    let Err(refused) = Db::open(&root) else {
        panic!("it was upgraded with no copy kept");
    };
    assert!(
        refused.to_string().contains("nothing was changed"),
        "{refused}"
    );
    assert_eq!(fs::read(root.join("rehearsal.db")).unwrap(), before);
}
