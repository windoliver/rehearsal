//! Builds 2: ledger tables keyed by set-up key. Builds 3: tables for cursors and
//! watermarks, jobs with per-seed state and tries, and the schedule. Builds 8: kinds are
//! stored as typed tables, not as generic attribute-and-value rows.

mod support;

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Time, Value};
use store::Db;
use store::rusqlite::StatementStatus;
use support::*;

fn columns(db: &Db, table: &str) -> Vec<(String, String)> {
    db.read_sql(|c| {
        let mut q = c.prepare(&format!(
            "SELECT name, type FROM pragma_table_info('{table}')"
        ))?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })
    .unwrap()
}

fn strict(db: &Db, table: &str) -> bool {
    db.read_sql(|c| {
        c.query_row(
            "SELECT strict FROM pragma_table_list WHERE name = ?1",
            [table],
            |r| r.get::<_, i64>(0),
        )
    })
    .unwrap()
        == 1
}

#[test]
fn each_kind_is_a_typed_table() {
    let db = fresh("kinds");
    let at = t("2026-03-01T08:00:00Z");
    for kind in toy_kinds() {
        db.put_kind(&kind, at).unwrap();
    }
    db.put_kind(&person_kind(), at).unwrap();

    let tank = columns(&db, "kind:_toy/tank");
    for want in [
        ("entity", "TEXT"),
        ("key:tag", "TEXT"),
        ("level", "REAL"),
        ("capacity", "REAL"),
    ] {
        assert!(
            tank.contains(&(want.0.into(), want.1.into())),
            "{want:?} in {tank:?}"
        );
    }
    let person = columns(&db, "kind:test/person");
    for want in [
        ("key:handle", "TEXT"),
        ("notes", "REAL"),
        ("last_note", "TEXT"),
        ("team", "TEXT"),
        ("remote", "INTEGER"),
        ("started", "TEXT"),
    ] {
        assert!(
            person.contains(&(want.0.into(), want.1.into())),
            "{want:?} in {person:?}"
        );
    }
    assert!(strict(&db, "kind:_toy/tank") && strict(&db, "kind:test/person"));

    // The database holds the types: a word is not a number, and an enum keeps its values.
    for (sql, why) in [
        (
            "INSERT INTO \"kind:_toy/tank\" (seq, entity, level) VALUES (90, 'x', 'full')",
            "a number",
        ),
        (
            "INSERT INTO \"kind:test/person\" (seq, entity, team) VALUES (91, 'y', 'sales')",
            "an enum value",
        ),
        (
            "INSERT INTO \"kind:test/person\" (seq, entity, remote) VALUES (92, 'z', 2)",
            "a bool",
        ),
    ] {
        assert!(
            db.write_sql(|tx| tx.execute(sql, [])).is_err(),
            "{why}: {sql}"
        );
    }

    // No table holds attributes as rows of (entity, attribute, value).
    let tables: Vec<String> = db
        .read_sql(|c| {
            let mut q = c.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect()
        })
        .unwrap();
    for table in tables {
        let names: Vec<String> = columns(&db, &table).into_iter().map(|c| c.0).collect();
        assert!(
            !(names.iter().any(|n| n == "attribute") && names.iter().any(|n| n == "value")),
            "{table} is an attribute-and-value table: {names:?}"
        );
    }
}

#[test]
fn entity_state_is_read_from_the_records_into_its_kind_table() {
    let db = fresh("kind-state");
    let at = t("2026-03-01T08:00:00Z");
    for kind in toy_kinds() {
        db.put_kind(&kind, at).unwrap();
    }
    let mut tank = kernel::nouns::Entity {
        id: kernel::nouns::EntityId::new("tank-a"),
        kind: kernel::nouns::KindId::new("_toy/tank"),
        keys: [("tag".to_owned(), "A".to_owned())].into(),
        stated: [("capacity".to_owned(), Value::Number(100.0))].into(),
    };
    db.put_entity(&tank, at).unwrap();
    let reading = |id: &str, m: i64, litres: f64| {
        event(
            id,
            "_toy/level",
            at.plus(kernel::nouns::Span(m * 60)),
            &["tank-a"],
            &[("litres", Value::Number(litres))],
        )
    };
    append_event(&db, LogId::Observed, &reading("r-1", 1, 30.0));
    append_event(&db, LogId::Observed, &reading("r-2", 2, 66.0));
    let row = |db: &Db| -> (Option<f64>, Option<f64>, Option<String>) {
        db.read_sql(|c| {
            c.query_row(
                "SELECT level, capacity, \"key:tag\" FROM \"kind:_toy/tank\" WHERE entity = 'tank-a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
        })
        .unwrap()
    };
    assert_eq!(row(&db), (Some(66.0), Some(100.0), Some("A".into())));

    // A stated value changes with the entity; an attribute nobody knows stays unknown.
    tank.stated.clear();
    db.put_entity(&tank, at.plus(kernel::nouns::Span(600)))
        .unwrap();
    assert_eq!(row(&db), (Some(66.0), None, Some("A".into())));
}

#[test]
fn ledger_rows_are_keyed_by_their_set_up_key() {
    let db = fresh("ledger");
    let at = t("2026-03-02T08:00:00Z");
    let (f, _, _) = scored(&db, "people/ines-okafor", at);
    let key = f.frame.setup.digest();
    for table in ["forecasts", "resolutions", "corrections", "scores"] {
        let indexed: i64 = db
            .read_sql(|c| {
                c.query_row(
                    "SELECT count(*) FROM pragma_index_list(?1) l
                     JOIN pragma_index_info(l.name) i WHERE i.name = 'setup'",
                    [table],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(indexed, 1, "{table} has an index on its set-up key");
    }
    let filed: Vec<i64> = ["forecasts", "resolutions", "scores"]
        .iter()
        .map(|table| {
            db.read_sql(|c| {
                c.query_row(
                    &format!("SELECT count(*) FROM {table} WHERE setup = ?1"),
                    [&key],
                    |r| r.get(0),
                )
            })
            .unwrap()
        })
        .collect();
    assert_eq!(filed, vec![1, 1, 1]);

    // A resolution for a forecast the ledger does not hold is refused.
    let stray = forecast("people/tomas-adeyemi", at);
    let r = resolution(&stray, "yes", at);
    assert!(
        db.append(LogId::Ledger, at, &[Row::Resolution(r)], None)
            .is_err()
    );
}

#[test]
fn jobs_keep_a_state_and_tries_per_seed_and_the_schedule_its_times() {
    let db = fresh("jobs");
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO jobs (id, kind, state, created_at, budget_reserved)
             VALUES ('job-1', 'run_set', 'running', 100, 2.5)",
            [],
        )?;
        tx.execute(
            "INSERT INTO job_seeds (job, seed, state, tries) VALUES
             ('job-1', 1, 'done', 1), ('job-1', 2, 'queued', 1), ('job-1', 3, 'failed', 2)",
            [],
        )?;
        tx.execute(
            "INSERT INTO schedule (name, every, next_due, state) VALUES ('settle', 86400, 200, 'waiting')",
            [],
        )
    })
    .unwrap();

    for (sql, why) in [
        (
            "INSERT INTO jobs (id, kind, state, created_at) VALUES ('job-2', 'run_set', 'lost', 0)",
            "a job state outside the lifecycle",
        ),
        (
            "INSERT INTO job_seeds (job, seed, state) VALUES ('job-1', 4, 'lost')",
            "a seed state outside its lifecycle",
        ),
        (
            "INSERT INTO job_seeds (job, seed, state) VALUES ('job-1', 1, 'queued')",
            "one row per seed",
        ),
        (
            "INSERT INTO job_seeds (job, seed, state) VALUES ('job-9', 1, 'queued')",
            "a seed of no job",
        ),
        (
            "INSERT INTO job_seeds (job, seed, state, tries) VALUES ('job-1', 4, 'queued', -1)",
            "negative tries",
        ),
        (
            "INSERT INTO schedule (name, every, next_due, state) VALUES ('sync', 0, 0, 'waiting')",
            "a schedule with no period",
        ),
    ] {
        assert!(
            db.write_sql(|tx| tx.execute(sql, [])).is_err(),
            "{why}: {sql}"
        );
    }

    // The job table survives a restart.
    let root = db.root().to_path_buf();
    drop(db);
    let db = Db::open(&root).unwrap();
    let seeds: Vec<(i64, String, i64)> = db
        .read_sql(|c| {
            let mut q = c.prepare(
                "SELECT seed, state, tries FROM job_seeds WHERE job = 'job-1' ORDER BY seed",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        })
        .unwrap();
    assert_eq!(
        seeds,
        vec![
            (1, "done".into(), 1),
            (2, "queued".into(), 1),
            (3, "failed".into(), 2)
        ]
    );
}

#[test]
fn cursors_keep_their_history_and_the_latest_watermark_per_source() {
    let db = fresh("cursors");
    let t1 = t("2026-03-02T08:00:00Z");
    let t2 = t("2026-03-03T08:00:00Z");
    db.append(LogId::Observed, t1, &[], Some(&cursor("mail", "a", t1)))
        .unwrap();
    db.append(LogId::Observed, t2, &[], Some(&cursor("mail", "b", t2)))
        .unwrap();
    db.append(LogId::Observed, t2, &[], Some(&cursor("chat", "c", t1)))
        .unwrap();
    let latest: Vec<(String, String, i64)> = db
        .read_sql(|c| {
            let mut q =
                c.prepare("SELECT source, position, watermark FROM watermarks ORDER BY source")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        })
        .unwrap();
    assert_eq!(
        latest,
        vec![
            ("chat".into(), "c".into(), t1.0),
            ("mail".into(), "b".into(), t2.0)
        ]
    );
}

/// An import keeps one cursor per message, so a mailbox leaves thousands of them.
#[test]
fn the_latest_watermarks_of_a_long_import_are_read_in_one_pass_over_its_cursors() {
    let db = fresh("many-cursors");
    let cursors = 200;
    db.write_sql(|tx| {
        let mut q = tx.prepare(
            "INSERT INTO cursors (source, position, watermark, recorded_at)
             VALUES (?1, ?2, ?3, ?2)",
        )?;
        q.execute(("chat", 1, 50))?;
        // The latest cursor is the last one stored, not the one read furthest.
        q.execute(("chat", 2, 40))?;
        for n in 3..=cursors {
            q.execute(("mail", n, n))?;
        }
        Ok(())
    })
    .unwrap();

    let read = |wanted: &str| -> (Vec<(String, String, Time)>, i32) {
        db.read_sql(|c| {
            let mut q = c.prepare(&format!(
                "SELECT source, position, watermark FROM watermarks {wanted}"
            ))?;
            let rows = q
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, Time(r.get(2)?))))?
                .collect::<Result<_, _>>()?;
            Ok((rows, q.get_status(StatementStatus::VmStep)))
        })
        .unwrap()
    };
    let chat = ("chat".into(), "2".into(), Time(40));
    let mail = ("mail".into(), "200".into(), Time(200));

    let (rows, steps) = read("ORDER BY source");
    assert_eq!(rows, [chat.clone(), mail]);
    assert!(steps < 50 * cursors, "{steps} steps for {cursors} cursors");
    // One source is read without walking the cursors of the others.
    let (rows, steps) = read("WHERE source = 'chat'");
    assert_eq!(rows, [chat]);
    assert!(steps < cursors, "{steps} steps for a source of 2 cursors");
}
