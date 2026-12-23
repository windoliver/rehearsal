//! Done when 1: an update or delete on an observed, forecast or score row fails in the
//! database itself. Builds 4: one call writes a record and its cursor in the same
//! transaction. With them, the promises of the kernel's `Store` trait, on SQLite.
//!
//! The append-only checks open the database file with plain SQLite, not through the
//! store, so what refuses the change is the database and not the store's own code.

mod support;

use kernel::api::{Appended, Cut, LogId, Row, Rows, Store};
use kernel::nouns::{Time, Value};
use store::rusqlite::Connection;
use support::*;

/// A data folder holding one row of every append-only type.
fn every_kind_of_row() -> store::Db {
    let db = fresh("append-only");
    let at = t("2026-03-02T08:00:00Z");
    let e = note(
        "e-1",
        at,
        &["people/ines-okafor"],
        "the boiler quote came in",
    );
    db.append(
        LogId::Observed,
        at,
        &[Row::Event(e.clone())],
        Some(&cursor("mail", "page-1", at)),
    )
    .unwrap();
    append_event(
        &db,
        LogId::Proposed,
        &note("p-1", at, &["people/ines-okafor"], "a draft"),
    );
    append_event(
        &db,
        LogId::Simulated,
        &note("s-1", at, &["people/ines-okafor"], "a run"),
    );
    let (f, r, _) = scored(&db, "people/ines-okafor", at);
    let later = t("2026-03-03T08:00:00Z");
    db.append(
        LogId::Ledger,
        later,
        &[Row::Correction(correction(&f, &r.id, "no", later))],
        None,
    )
    .unwrap();
    db.append(
        LogId::Beliefs,
        later,
        &[Row::Belief(belief(
            "b-1",
            "people/ines-okafor",
            Value::Number(3.0),
            later,
        ))],
        None,
    )
    .unwrap();
    db.record_run(
        &frame(later),
        &choice("people/ines-okafor", "ask about the quote"),
        0,
        later,
    )
    .unwrap();
    db
}

/// Plain SQLite on the store's file: no store code runs.
fn raw(db: &store::Db) -> Connection {
    Connection::open(db.db_path()).unwrap()
}

#[test]
fn an_update_on_an_observed_forecast_or_score_row_fails_in_the_database() {
    let db = every_kind_of_row();
    let conn = raw(&db);
    for (table, change) in [
        ("observed", "fields = '{\"text\":\"rewritten\"}'"),
        ("observed", "at = at + 60"),
        ("observed", "erased = 1"),
        ("forecasts", "distribution = '{\"outcomes\":{\"yes\":1.0}}'"),
        ("forecasts", "committed_at = committed_at + 60"),
        ("scores", "value = 0.0"),
        ("scores", "baselines = '{}'"),
        ("proposed", "fields = '{}'"),
        ("simulated", "type = 'test/other'"),
        ("resolutions", "found = '{\"value\":\"no\"}'"),
        ("corrections", "as_of = 0"),
        ("beliefs", "confidence = 1.0"),
        ("cursors", "watermark = watermark + 60"),
        ("runs", "run = 8"),
    ] {
        let sql = format!("UPDATE {table} SET {change}");
        let refused = conn.execute(&sql, []);
        assert!(refused.is_err(), "`{sql}` must fail in the database");
        let why = refused.unwrap_err().to_string();
        assert!(why.contains("append-only"), "`{sql}`: {why}");
    }
}

#[test]
fn a_delete_on_an_observed_forecast_or_score_row_fails_in_the_database() {
    let db = every_kind_of_row();
    let conn = raw(&db);
    for table in [
        "observed",
        "forecasts",
        "scores",
        "proposed",
        "simulated",
        "resolutions",
        "corrections",
        "beliefs",
        "cursors",
        "runs",
    ] {
        let before: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert!(before > 0, "{table} holds a row");
        let refused = conn.execute(&format!("DELETE FROM {table}"), []);
        assert!(refused.is_err(), "a delete on {table} must fail");
        let why = refused.unwrap_err().to_string();
        assert!(why.contains("never deleted"), "{table}: {why}");
        let after: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(before, after, "{table}");
    }
}

#[test]
fn rows_read_back_as_they_were_written() {
    let db = fresh("round-trip");
    let at = t("2026-03-02T08:00:00Z");
    let mut e = note(
        "e-1",
        at,
        &["people/ines-okafor", "people/tomas-adeyemi"],
        "hello",
    );
    e.fields.insert("size".into(), Value::Number(2.5));
    e.fields.insert("urgent".into(), Value::Bool(true));
    let mut edit = note("e-2", at, &["people/ines-okafor"], "hello, edited");
    edit.supersedes = Some(e.id.clone());
    let mut gone = note("e-3", at, &["people/ines-okafor"], "");
    gone.supersedes = Some(edit.id.clone());
    gone.deleted = true;
    let events = vec![Row::Event(e), Row::Event(edit), Row::Event(gone)];
    db.append(LogId::Observed, at, &events, Some(&cursor("mail", "p", at)))
        .unwrap();
    let f = forecast("people/ines-okafor", at);
    let r = resolution(&f, "yes", at);
    let c = correction(&f, &r.id, "no", at);
    let s = score(&f, &c.id, 0.32, at);
    let ledger = vec![
        Row::Forecast(f),
        Row::Resolution(r),
        Row::Correction(c),
        Row::Score(s),
    ];
    db.append(LogId::Ledger, at, &ledger, None).unwrap();
    let b = vec![Row::Belief(belief(
        "b-1",
        "people/ines-okafor",
        Value::Number(4.0),
        at,
    ))];
    db.append(LogId::Beliefs, at, &b, None).unwrap();

    let cut = Cut { recorded_at: at };
    assert_eq!(db.read(LogId::Observed, &cut).unwrap().rows, events);
    assert_eq!(db.read(LogId::Ledger, &cut).unwrap().rows, ledger);
    assert_eq!(db.read(LogId::Beliefs, &cut).unwrap().rows, b);
}

#[test]
fn a_record_and_its_cursor_commit_together() {
    let db = fresh("cursor");
    let at = t("2026-03-02T08:00:00Z");
    let good = note("e-1", at, &["people/ines-okafor"], "first");

    // A row the database refuses: nothing of the call is kept, not even the cursor.
    let bad = note("", at, &["people/ines-okafor"], "no id");
    let refused = db.append(
        LogId::Observed,
        at,
        &[Row::Event(good.clone()), Row::Event(bad)],
        Some(&cursor("mail", "page-2", at)),
    );
    assert!(refused.is_err());
    let all = db
        .read(
            LogId::Observed,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap();
    assert_eq!(
        all,
        Rows::default(),
        "neither the first row nor the cursor stays"
    );

    // A cursor the database refuses: the rows before it go too.
    let refused = db.append(
        LogId::Observed,
        at,
        &[Row::Event(good.clone())],
        Some(&cursor("", "page-2", at)),
    );
    assert!(refused.is_err());
    let all = db
        .read(
            LogId::Observed,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap();
    assert_eq!(
        all,
        Rows::default(),
        "the row does not stay without its cursor"
    );

    // Both together.
    let done = db
        .append(
            LogId::Observed,
            at,
            &[Row::Event(good.clone())],
            Some(&cursor("mail", "page-2", t("2026-03-02T07:59:00Z"))),
        )
        .unwrap();
    assert_eq!(
        done,
        Appended {
            added: 1,
            linked: 0
        }
    );
    let all = db.read(LogId::Observed, &Cut { recorded_at: at }).unwrap();
    assert_eq!(all.rows, vec![Row::Event(good)]);
    assert_eq!(
        all.watermarks.get(&kernel::nouns::SourceId::new("mail")),
        Some(&t("2026-03-02T07:59:00Z"))
    );
}

#[test]
fn the_store_keeps_the_trait_promises() {
    let db = fresh("promises");
    let t1 = t("2026-03-02T08:00:00Z");
    let t2 = t("2026-03-02T09:00:00Z");
    let a = note("e-1", t1, &["people/ines-okafor"], "first");
    db.append(
        LogId::Observed,
        t1,
        &[Row::Event(a.clone())],
        Some(&cursor("mail", "1", t1)),
    )
    .unwrap();

    // The same record by a second route is linked, not added: by its content key, or by
    // its id when the key is gone.
    let mut again = note("e-9", t2, &["people/ines-okafor"], "first");
    again.content_key = a.content_key.clone();
    let mut same_id = note("e-1", t2, &["people/ines-okafor"], "first");
    same_id.content_key = None;
    let b = note("e-2", t2, &["people/ines-okafor"], "second");
    let done = db
        .append(
            LogId::Observed,
            t2,
            &[
                Row::Event(again),
                Row::Event(same_id),
                Row::Event(b.clone()),
            ],
            Some(&cursor("chat", "7", t2)),
        )
        .unwrap();
    assert_eq!(
        done,
        Appended {
            added: 1,
            linked: 2
        }
    );

    // A cut reads what was stored by then, in append order, with the watermarks of then.
    let at_t1 = db.read(LogId::Observed, &Cut { recorded_at: t1 }).unwrap();
    assert_eq!(at_t1.rows, vec![Row::Event(a.clone())]);
    assert_eq!(at_t1.watermarks.len(), 1);
    let at_t2 = db.read(LogId::Observed, &Cut { recorded_at: t2 }).unwrap();
    assert_eq!(at_t2.rows, vec![Row::Event(a), Row::Event(b)]);
    assert_eq!(at_t2.watermarks.len(), 2);

    // Time never goes back within a log; every row is recorded at the append's time; a
    // row goes only to its own log; a cursor goes with the observed log only.
    let late = note("e-3", t1, &[], "late");
    assert!(
        db.append(LogId::Observed, t1, &[Row::Event(late)], None)
            .is_err()
    );
    let off = note("e-4", t1, &[], "off");
    assert!(
        db.append(LogId::Observed, t2, &[Row::Event(off)], None)
            .is_err()
    );
    let f = forecast("people/ines-okafor", t2);
    assert!(
        db.append(LogId::Observed, t2, &[Row::Forecast(f.clone())], None)
            .is_err()
    );
    assert!(
        db.append(
            LogId::Ledger,
            t2,
            &[Row::Forecast(f)],
            Some(&cursor("mail", "2", t2))
        )
        .is_err()
    );
    // Other logs keep their own time.
    append_event(&db, LogId::Simulated, &note("run0-0", t1, &[], "a run"));
}

#[test]
fn the_three_logs_are_kept_apart() {
    let db = fresh("apart");
    let at = t("2026-03-02T08:00:00Z");
    let o = note("e-1", at, &["people/ines-okafor"], "observed");
    let p = note("p-1", at, &["people/ines-okafor"], "proposed");
    let s = note("run0-0", at, &["people/ines-okafor"], "simulated");
    append_event(&db, LogId::Observed, &o);
    append_event(&db, LogId::Proposed, &p);
    append_event(&db, LogId::Simulated, &s);
    // Runs of different frames reuse ids such as `run0-0`; only the observed log keys
    // records by id.
    append_event(&db, LogId::Simulated, &s);
    let cut = Cut { recorded_at: at };
    assert_eq!(
        db.read(LogId::Observed, &cut).unwrap().rows,
        vec![Row::Event(o)]
    );
    assert_eq!(
        db.read(LogId::Proposed, &cut).unwrap().rows,
        vec![Row::Event(p)]
    );
    assert_eq!(
        db.read(LogId::Simulated, &cut).unwrap().rows,
        vec![Row::Event(s.clone()), Row::Event(s)]
    );
}

#[test]
fn the_kernel_verbs_run_on_the_store() {
    use kernel::api::{commit, predicate_observers, settle};
    let db = fresh("verbs");
    let opened = t("2026-03-02T08:00:00Z");
    let f = forecast("people/ines-okafor", opened);
    commit(&db, &f, &*predicate_observers()).unwrap();

    let mut reply = event(
        "e-reply",
        "test/reply",
        t("2026-03-03T08:00:00Z"),
        &["people/ines-okafor"],
        &[],
    );
    reply.recorded_at = t("2026-03-03T09:00:00Z");
    db.append(
        LogId::Observed,
        reply.recorded_at,
        &[Row::Event(reply)],
        Some(&cursor("mail", "2", t("2026-03-05T00:00:00Z"))),
    )
    .unwrap();
    let done = settle(
        &db,
        t("2026-03-05T00:00:00Z"),
        &*predicate_observers(),
        &|_| Vec::new(),
    )
    .unwrap();
    assert_eq!((done.resolved, done.scored, done.open), (1, 1, 0));
    let ledger = db
        .read(
            LogId::Ledger,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap();
    assert_eq!(ledger.rows.len(), 3);
}

/// The proposed events of one type are read without the others, each with its place in the
/// log, and none that was recorded later.
#[test]
fn the_proposed_events_of_one_type_are_read_with_their_place_in_the_log() {
    let db = fresh("proposed-of");
    let (early, late) = (t("2026-03-02T08:00:00Z"), t("2026-03-04T08:00:00Z"));
    for (id, kind, at) in [
        ("p-1", "test/note", early),
        ("p-2", "test/draft", early),
        ("p-3", "test/note", early),
        ("p-4", "test/draft", late),
    ] {
        let e = event(id, kind, at, &[], &[("text", text(id))]);
        append_event(&db, LogId::Proposed, &e);
    }
    let of = |by| db.proposed_of("test/draft", by).unwrap();
    let ids = |by| -> Vec<(i64, String)> {
        let each = of(by).into_iter();
        each.map(|(seq, e)| (seq, e.id.to_string())).collect()
    };
    assert_eq!(ids(early), [(2, "p-2".to_owned())]);
    assert_eq!(ids(late), [(2, "p-2".to_owned()), (4, "p-4".to_owned())]);
    // Each is what a read of the whole log gives in that place.
    let all = db
        .read(LogId::Proposed, &Cut { recorded_at: late })
        .unwrap()
        .rows;
    for (seq, e) in of(late) {
        assert_eq!(all[seq as usize - 1], Row::Event(e));
    }
}
