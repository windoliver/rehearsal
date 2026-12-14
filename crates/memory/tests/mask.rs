//! Masking a credential in stored episodes (#147): records stored before ingest masked
//! credentials (#129) reached memory with them, and an episode keeps its own copy of each
//! record's text. Afterwards no copy memory makes of that text holds the credential, and
//! the episode is the one its masked records make.
//!
//! The credential and every text here are invented.

mod support;

use memory::{Episode, Memory, mask_lines};
use store::Db;
use store::rusqlite::OptionalExtension;
use support::*;

const SECRET: &str = "marmalade-glockenspiel-fake";
const MARKER: &str = "[masked credential]";

fn masker(text: &str) -> String {
    text.replace(SECRET, MARKER)
}

/// An episode of two records, the first holding `credential`.
fn kite(credential: &str) -> Episode {
    let at = t("2026-11-03T09:00:00Z");
    episode(
        "ep-1",
        "t1",
        &[MAYA],
        vec![
            line(
                "w1",
                at,
                MAYA,
                &format!("Kite login password: {credential}"),
            ),
            line(
                "w2",
                at.plus(hours(1)),
                "me",
                "Thanks, see you at the field",
            ),
        ],
        0.5,
    )
}

/// An episode with nothing to mask.
fn harbour() -> Episode {
    let at = t("2026-11-04T09:00:00Z");
    note("ep-2", "t2", ODILE, at, "The harbour office opens at nine")
}

/// What search reads of each item: its text and its vector.
fn searched(db: &Db) -> Vec<(String, String, Vec<u8>)> {
    db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT s.item, s.text, v.embedding FROM memory_search s
             JOIN memory_vectors v ON v.item = s.item ORDER BY s.item",
        )?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    })
    .unwrap()
}

/// The item a word of the index finds, in a database file of the folder.
fn found(db: &Db, file: &std::path::Path, word: &str) -> Option<String> {
    db.open_copy(file)
        .unwrap()
        .query_row(
            "SELECT item FROM memory_search WHERE memory_search MATCH ?1",
            [word],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
}

#[test]
fn masking_an_episode_rewrites_its_lines_index_vector_and_every_snapshot() {
    let db = folder("mask");
    let memory = Memory::open(&db).unwrap();
    let now = t("2026-11-05T09:00:00Z");
    memory.store_episode(&kite(SECRET), now).unwrap();
    memory.store_episode(&harbour(), now).unwrap();
    db.snapshot(now).unwrap();
    assert_eq!(bytes_on_disk(&db).len(), 2, "the database and a snapshot");
    for (path, bytes) in bytes_on_disk(&db) {
        assert!(contains(&bytes, SECRET.as_bytes()));
        assert_eq!(
            found(&db, &path, "glockenspiel").as_deref(),
            Some("episode/ep-1")
        );
    }

    assert_eq!(
        mask_lines(&db, &db.snapshots().unwrap(), masker).unwrap(),
        1,
        "one episode held it"
    );

    for (path, bytes) in bytes_on_disk(&db) {
        let at = path.display();
        assert!(!contains(&bytes, SECRET.as_bytes()), "left in {at}");
        assert_eq!(found(&db, &path, "glockenspiel"), None, "found in {at}");
        assert_eq!(
            found(&db, &path, "masked").as_deref(),
            Some("episode/ep-1"),
            "{at}"
        );
    }
    let held = |id: &str| memory.episode(id).unwrap().unwrap().0;
    assert_eq!(held("ep-1"), kite(MARKER));
    assert_eq!(held("ep-2"), harbour());

    // It is searched as the same episode stored masked is, in a folder of today.
    let today = folder("mask-today");
    let fresh = Memory::open(&today).unwrap();
    fresh.store_episode(&kite(MARKER), now).unwrap();
    fresh.store_episode(&harbour(), now).unwrap();
    assert_eq!(searched(&db), searched(&today));

    // Built again from its records, masked by now, it is the episode held: not refused.
    assert_eq!(memory.store_episode(&kite(MARKER), now), Ok(false));

    // Masking again changes nothing.
    let once = bytes_on_disk(&db);
    assert_eq!(
        mask_lines(&db, &db.snapshots().unwrap(), masker).unwrap(),
        0
    );
    assert!(bytes_on_disk(&db) == once, "every file is as it was");
}

#[test]
fn a_folder_without_memory_is_left_without_it() {
    let db = folder("mask-none");
    assert_eq!(
        mask_lines(&db, &db.snapshots().unwrap(), masker).unwrap(),
        0
    );
    let tables: i64 = db
        .read_sql(|c| {
            c.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name LIKE 'memory_%'",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(tables, 0);
}
