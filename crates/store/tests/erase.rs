//! Done when 2: erasure leaves every row count unchanged and no text behind in any table,
//! full-text index, vector table or snapshot. Builds 9 and 10: erasure deletes a blob
//! with its record, keeps the row and a content-free marker, and marks the runs that
//! used the content as not replayable.
//!
//! Everything about the person forgotten here is invented, and each piece of it holds a
//! word that appears nowhere else, so a scan of the bytes on disk can look for it.

#[path = "support/overlap.rs"]
mod overlap;
mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::Resolved;
use kernel::nouns::{EntityId, EventId, Time, Value};
use store::{Db, Target};
use support::*;

const ODILE: &str = "people/odile-marchetti";
const BRAM: &str = "people/bram-ilsley";

/// Words that belong to Odile's content only.
const HERS: [&str; 7] = [
    "odile",
    "zanzibar",
    "quokka",
    "marchetti",
    "odile.m@example.invalid",
    "prefers early calls",
    "lighthouse",
];

/// Floats whose bytes appear nowhere else.
const HER_VECTOR: [f32; 4] = [0.123_456_79, -98_765.43, 3.141_59e-7, 271_828.2];
const HIS_VECTOR: [f32; 4] = [0.5, 0.25, 0.125, 0.0625];

fn bytes_of(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

struct World {
    db: Db,
    e1: EventId,
    e2: EventId,
    e3: EventId,
    e4: EventId,
    early_run: i64,
    later_run: i64,
    her_run: i64,
    her_score: kernel::ledger::Loss,
}

fn world() -> World {
    let db = fresh("erase");
    let t0 = t("2026-03-01T08:00:00Z");
    let t1 = t("2026-03-02T08:00:00Z");
    let t2 = t("2026-03-03T08:00:00Z");
    db.put_kind(&person_kind(), t0).unwrap();
    db.put_entity(&person(ODILE, "odile.m@example.invalid"), t0)
        .unwrap();
    db.put_entity(&person(BRAM, "bram@example.invalid"), t0)
        .unwrap();

    // A run about Bram before anything of Odile's was recorded.
    let early_run = db
        .record_run(
            &frame(t0),
            &choice(BRAM, "ask bram about the harbour"),
            0,
            t0,
        )
        .unwrap();

    let e1 = note("e-1", t1, &[ODILE], "odile asked for the zanzibar figures");
    let e2 = note(
        "e-2",
        t1,
        &[ODILE, BRAM],
        "bram and odile met about the quokka budget",
    );
    let e3 = note("e-3", t1, &[BRAM], "bram booked the harbour room");
    db.append(
        LogId::Observed,
        t1,
        &[
            Row::Event(e1.clone()),
            Row::Event(e2.clone()),
            Row::Event(e3.clone()),
        ],
        Some(&cursor("mail", "page-1", t1)),
    )
    .unwrap();
    append_event(
        &db,
        LogId::Proposed,
        &note("p-1", t1, &[ODILE], "merge odile with o. marchetti"),
    );
    append_event(
        &db,
        LogId::Simulated,
        &note("run0-0", t1, &[ODILE], "odile replies from the lighthouse"),
    );
    db.attach(&e1.id, b"odile's scanned zanzibar contract")
        .unwrap();
    db.attach(&e3.id, b"bram's harbour receipt").unwrap();
    db.put_vector(&e1.id, "test-embed", &HER_VECTOR).unwrap();
    db.put_vector(&e3.id, "test-embed", &HIS_VECTOR).unwrap();

    let (her_forecast, her_resolution, her_score) = scored(&db, ODILE, t1);
    scored(&db, BRAM, t1);
    db.append(
        LogId::Beliefs,
        t1,
        &[
            Row::Belief(belief("b-1", ODILE, text("prefers early calls"), t1)),
            Row::Belief(belief("b-2", BRAM, Value::Number(2.0), t1)),
        ],
        None,
    )
    .unwrap();
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO jobs (id, kind, state, subject, input, created_at)
             VALUES ('job-1', 'run_set', 'queued', ?1, '{\"wording\":\"odile, lighthouse?\"}', 0),
                    ('job-2', 'run_set', 'queued', ?2, '{\"wording\":\"harbour?\"}', 0)",
            [ODILE, BRAM],
        )
    })
    .unwrap();

    let mut e4 = note(
        "e-4",
        t2,
        &[ODILE],
        "odile asked for the zanzibar figures twice",
    );
    e4.supersedes = Some(e1.id.clone());
    db.append(
        LogId::Observed,
        t2,
        &[Row::Event(e4.clone())],
        Some(&cursor("mail", "page-2", t2)),
    )
    .unwrap();
    db.append(
        LogId::Ledger,
        t2,
        &[Row::Correction(correction(
            &her_forecast,
            &her_resolution.id,
            "no",
            t2,
        ))],
        None,
    )
    .unwrap();
    let later_run = db
        .record_run(&frame(t2), &choice(BRAM, "harbour again"), 0, t2)
        .unwrap();
    let her_run = db
        .record_run(
            &frame(t2),
            &choice(ODILE, "call odile at the lighthouse"),
            1,
            t2,
        )
        .unwrap();
    db.snapshot(t("2026-03-03T09:00:00Z")).unwrap();
    db.snapshot(t("2026-03-04T09:00:00Z")).unwrap();
    World {
        db,
        e1: e1.id,
        e2: e2.id,
        e3: e3.id,
        e4: e4.id,
        early_run,
        later_run,
        her_run,
        her_score: her_score.value,
    }
}

fn erase_odile(w: &World) {
    w.db.erase(&Target::Entity(EntityId::new(ODILE))).unwrap();
}

fn counts(db: &Db) -> BTreeMap<String, BTreeMap<String, i64>> {
    let mut all = BTreeMap::new();
    all.insert("rehearsal.db".to_owned(), row_counts(&db.db_path()));
    for snap in db.snapshots().unwrap() {
        all.insert(snap.display().to_string(), row_counts(&snap));
    }
    all
}

#[test]
fn the_world_holds_her_text_before_erasure() {
    // The scan below finds what it looks for: every word is on disk before erasure.
    let w = world();
    let on_disk: Vec<u8> = files(w.db.root()).into_values().flatten().collect();
    for word in HERS {
        assert!(
            contains(&on_disk, word.as_bytes()),
            "{word} is on disk before erasure"
        );
    }
    assert!(contains(&on_disk, &bytes_of(&HER_VECTOR)));
    for snap in w.db.snapshots().unwrap() {
        let cells: String = every_cell(&snap).into_iter().map(|(_, c)| c).collect();
        assert!(cells.contains("zanzibar"), "{}", snap.display());
    }
}

#[test]
fn erasure_leaves_every_row_count_unchanged() {
    let w = world();
    let before = counts(&w.db);
    assert_eq!(before.len(), 3, "the database and two snapshots");
    erase_odile(&w);
    assert_eq!(counts(&w.db), before);
}

#[test]
fn erasure_leaves_no_text_behind_in_any_table_index_vector_or_snapshot() {
    let w = world();
    erase_odile(&w);

    // Every cell of every table, the full-text index's own tables included.
    for path in std::iter::once(w.db.db_path()).chain(w.db.snapshots().unwrap()) {
        for (table, cell) in every_cell(&path) {
            for word in HERS {
                assert!(
                    !cell.to_lowercase().contains(word),
                    "{word} is left in {table} of {}: {cell}",
                    path.display()
                );
            }
            assert!(
                !contains(cell.as_bytes(), &bytes_of(&HER_VECTOR)),
                "her vector is left in {table}"
            );
        }
    }
    // Every byte of every file in the data folder: free pages, journals, blobs.
    for (path, bytes) in files(w.db.root()) {
        for word in HERS {
            assert!(
                !contains(&bytes.to_ascii_lowercase(), word.as_bytes()),
                "{word} is left in the bytes of {}",
                path.display()
            );
        }
        assert!(
            !contains(&bytes, &bytes_of(&HER_VECTOR)),
            "her vector is left in the bytes of {}",
            path.display()
        );
    }
    // The full-text index no longer finds her, and still finds him.
    assert!(w.db.search("zanzibar").unwrap().is_empty());
    assert_eq!(w.db.search("harbour").unwrap(), vec![w.e3.clone()]);
}

#[test]
fn a_snapshot_asked_for_during_an_erasure_holds_none_of_it() {
    let db = Arc::new(world().db);
    let (erased, taken) = overlap::asking_for_snapshots(&db, t("2026-03-05T09:00:00Z"), || {
        db.erase(&Target::Entity(EntityId::new(ODILE)))
    });
    erased.unwrap();
    for path in taken {
        let cells = every_cell(&path);
        for word in HERS {
            let left: Vec<_> = cells
                .iter()
                .filter(|(_, cell)| cell.to_lowercase().contains(word))
                .collect();
            assert!(
                left.is_empty(),
                "{word} is left in {}: {left:?}",
                path.display()
            );
        }
        assert!(
            cells.iter().any(|(_, cell)| cell.contains("harbour room")),
            "it is a snapshot of the rest"
        );
    }
}

#[test]
fn erasure_keeps_each_row_with_a_content_free_marker() {
    let w = world();
    erase_odile(&w);
    let all = Cut {
        recorded_at: Time::LATEST,
    };
    let observed = w.db.read(LogId::Observed, &all).unwrap();
    let by_id: BTreeMap<EventId, kernel::nouns::Event> = observed
        .rows
        .into_iter()
        .map(|r| match r {
            Row::Event(e) => (e.id.clone(), e),
            _ => unreachable!(),
        })
        .collect();
    for id in [&w.e1, &w.e2, &w.e4] {
        let e = &by_id[id];
        assert!(e.erased, "{id} is marked erased");
        assert!(
            e.entities.is_empty() && e.fields.is_empty() && e.content_key.is_none(),
            "{e:?}"
        );
    }
    assert_eq!(
        by_id[&w.e4].supersedes.as_ref(),
        Some(&w.e1),
        "versions stay linked"
    );
    assert!(!by_id[&w.e3].erased, "his own record stays");
    assert_eq!(
        by_id[&w.e3].fields["text"],
        text("bram booked the harbour room")
    );

    // The ledger adds up: ids and scores stay, her text goes.
    let ledger = w.db.read(LogId::Ledger, &all).unwrap().rows;
    let mut scores = Vec::new();
    for row in &ledger {
        match row {
            Row::Forecast(f) => assert!(
                f.question.subject == EntityId::new(BRAM) || f.question.subject.as_str().is_empty()
            ),
            Row::Score(s) => scores.push(s.value.clone()),
            Row::Correction(c) => assert_eq!(c.found, Resolved::Value(text(""))),
            _ => {}
        }
    }
    assert!(scores.contains(&w.her_score), "her score keeps its number");
    assert_eq!(scores.len(), 2);

    let beliefs = w.db.read(LogId::Beliefs, &all).unwrap().rows;
    assert_eq!(beliefs.len(), 2);
}

#[test]
fn erasure_deletes_her_blobs_and_keeps_his() {
    let w = world();
    let blobs = w.db.root().join("blobs");
    assert_eq!(std::fs::read_dir(&blobs).unwrap().count(), 2);
    erase_odile(&w);
    let left: Vec<Vec<u8>> = std::fs::read_dir(&blobs)
        .unwrap()
        .map(|f| std::fs::read(f.unwrap().path()).unwrap())
        .collect();
    assert_eq!(left, vec![b"bram's harbour receipt".to_vec()]);
}

#[test]
fn runs_that_used_her_content_are_marked_not_replayable() {
    let w = world();
    erase_odile(&w);
    let runs: BTreeMap<i64, store::RunRecord> =
        w.db.runs()
            .unwrap()
            .into_iter()
            .map(|r| (r.seq, r))
            .collect();
    assert!(
        runs[&w.early_run].replayable,
        "a run from before her content stays replayable"
    );
    assert!(
        !runs[&w.later_run].replayable,
        "a run whose history held her records"
    );
    assert!(!runs[&w.her_run].replayable, "a run about her");
    assert_eq!(runs[&w.her_run].subject, None);
    assert_eq!(runs[&w.later_run].subject, Some(EntityId::new(BRAM)));
}

#[test]
fn erasure_keeps_the_projections_equal_to_a_rebuild() {
    let w = world();
    erase_odile(&w);
    let live = w.db.projections().unwrap();
    w.db.rebuild_projections().unwrap();
    assert_eq!(w.db.projections().unwrap(), live);
    // His count no longer includes the record they shared.
    let notes: f64 =
        w.db.read_sql(|c| {
            c.query_row(
                "SELECT notes FROM \"kind:test/person\" WHERE entity = ?1",
                [BRAM],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(notes, 1.0);
}

#[test]
fn a_data_folder_opens_cleanly_after_erasure() {
    let w = world();
    erase_odile(&w);
    let root = w.db.root().to_path_buf();
    drop(w);
    Db::open(&root).expect("the integrity check passes after erasure");
}
