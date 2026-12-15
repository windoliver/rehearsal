//! Masking a credential in a stored observed record (#147): erasure of part of a
//! record. Ingest masks a record before it is stored; records stored before it did are
//! masked in place. It is the one change besides erasure the observed log allows: the
//! row and its id stay, and the credential goes from its text, its content key, the
//! full-text index, its embeddings and every snapshot.
//!
//! The credential and every name here are invented.

mod support;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::{Event, Time, Value};
use store::Masked;
use store::rusqlite::Connection;
use support::*;

const MARKER: &str = "[masked credential]";
const SECRET: &str = "kite-string-fake";

fn said(id: &str, at: Time) -> Event {
    note(
        id,
        at,
        &["people/ines-okafor"],
        &format!("Wifi password: {SECRET} (ask at the desk)"),
    )
}

/// `e` as masking leaves it: the credential replaced by the marker in its text and its
/// content key, and the count of credentials masked in it.
fn masked(e: &Event, key: &str) -> Event {
    let mut m = e.clone();
    m.fields.insert(
        "text".into(),
        text(&format!("Wifi password: {MARKER} (ask at the desk)")),
    );
    m.fields
        .insert("credentials_masked".into(), Value::Number(1.0));
    m.content_key = Some(key.to_owned());
    m
}

fn observed(db: &store::Db) -> Vec<Event> {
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

#[test]
fn masking_is_the_one_change_besides_erasure_an_observed_row_allows() {
    let db = fresh("mask-shape");
    let at = t("2026-03-02T08:00:00Z");
    let mut e = said("e-1", at);
    e.fields.insert("subject".into(), text("Wifi"));
    e.fields.insert("size".into(), Value::Number(2.5));
    let price = serde_json::json!({"unit": "EUR", "amount": "4.50"});
    e.fields
        .insert("price".into(), serde_json::from_value(price).unwrap());
    e.fields.insert("seen_via".into(), text("[]"));
    e.fields.insert("raw_ref".into(), text("blob://1"));
    append_event(&db, LogId::Observed, &e);
    // Plain SQLite on the store's file: the database itself decides.
    let conn = Connection::open(db.db_path()).unwrap();
    let text = format!("'$.text', 'Wifi password: {MARKER} (ask at the desk)'");
    // The masking update, with one more field set.
    let and = |field: &str, to: &str| {
        format!("fields = json_set(fields, {text}, '$.credentials_masked', 1, '$.{field}', {to})")
    };
    let marker = format!("'{MARKER}'");
    for change in [
        // The text rewritten with no credential counted.
        format!("fields = json_set(fields, {text})"),
        // A count with no marker in the text.
        "fields = json_set(fields, '$.text', 'rewritten', '$.credentials_masked', 1)".into(),
        // A count that is not a number.
        format!("fields = json_set(fields, {text}, '$.credentials_masked', 'many')"),
        // Masked, and something else changed too.
        format!("fields = json_set(fields, {text}, '$.credentials_masked', 1), entities = '[]'"),
        format!("fields = json_set(fields, {text}, '$.credentials_masked', 1), at = at + 60"),
        format!("fields = json_set(fields, {text}, '$.credentials_masked', 1), id = 'e-9'"),
        format!("fields = json_set(fields, {text}, '$.credentials_masked', 1), erased = 1"),
        // Another field rewritten, though the text holds the marker.
        and("subject", "'Another subject'"),
        and("size", "3.5"),
        and(
            "price",
            &format!("json_object('unit', {marker}, 'amount', '4.50')"),
        ),
        // A number made text, a field added, or one gone.
        and("size", &marker),
        and("more", &marker),
        format!(
            "fields = json_remove(json_set(fields, {text}, '$.credentials_masked', 1), '$.subject')"
        ),
        // Where it came from is not its text.
        and("seen_via", &marker),
        and("raw_ref", &marker),
        // A key that is neither the one it had nor a masked one.
        format!("fields = json_set(fields, {text}, '$.credentials_masked', 1), content_key = 'k'"),
    ] {
        let sql = format!("UPDATE observed SET {change}");
        let refused = conn.execute(&sql, []);
        assert!(refused.is_err(), "`{sql}` must fail in the database");
        let why = refused.unwrap_err().to_string();
        assert!(why.contains("append-only"), "`{sql}`: {why}");
    }

    let mask = format!(
        "UPDATE observed SET fields = json_set(fields, {text}, '$.credentials_masked', 1),
         content_key = 'key:e-1:{MARKER}'"
    );
    assert_eq!(conn.execute(&mask, []).unwrap(), 1, "masking is allowed");
    // Masked once, it is not rewritten again unless a further credential is counted.
    assert!(conn.execute(&mask, []).is_err());
    // Nor is the count raised alone.
    let count = "UPDATE observed SET fields = json_set(fields, '$.credentials_masked', 2)";
    assert!(conn.execute(count, []).is_err());
    let further = |n: u32, field: &str, key: &str| {
        format!(
            "UPDATE observed SET content_key = {key},
             fields = json_set(fields, '$.credentials_masked', {n}, '$.{field}', {marker})"
        )
    };
    // Nor is more text masked with no more counted.
    assert!(
        conn.execute(&further(1, "subject", "content_key"), [])
            .is_err()
    );
    // A further one is masked, and the key given up to the record that holds it. A record
    // with no key takes none.
    assert_eq!(conn.execute(&further(2, "subject", "NULL"), []), Ok(1));
    assert!(conn.execute(&further(3, "text", &marker), []).is_err());
    assert_eq!(conn.execute(&further(3, "text", "NULL"), []), Ok(1));
}

#[test]
fn masking_rewrites_a_record_in_place_with_its_index_its_embedding_and_every_snapshot() {
    let db = fresh("mask-copies");
    let at = t("2026-03-02T08:00:00Z");
    let e = said("e-1", at);
    let other = note(
        "e-2",
        at,
        &["people/ines-okafor"],
        "the guest network is down",
    );
    db.append(
        LogId::Observed,
        at,
        &[Row::Event(e.clone()), Row::Event(other.clone())],
        Some(&cursor("chat", "2", at)),
    )
    .unwrap();
    db.put_vector(&e.id, "test-embed", &[0.5, 0.25]).unwrap();
    db.snapshot(t("2026-03-03T03:00:00Z")).unwrap();
    assert_eq!(db.search(SECRET).unwrap(), vec![e.id.clone()]);

    let done = db
        .mask(
            &[masked(&e, "key:e-1:[masked credential]")],
            &db.snapshots().unwrap(),
        )
        .unwrap();
    assert_eq!(
        done,
        Masked {
            records: 1,
            keys_dropped: 0,
            snapshots: 1
        }
    );

    // The row stays, with its id: whatever cites it still finds it.
    let rows = observed(&db);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, e.id);
    assert_eq!(rows[0], masked(&e, "key:e-1:[masked credential]"));
    assert_eq!(rows[1], other);
    // The index holds the masked text; the embedding of the old text is gone.
    assert_eq!(db.search(SECRET).unwrap(), vec![]);
    assert_eq!(db.search("ask at the desk").unwrap(), vec![e.id.clone()]);
    assert_eq!(db.vectors("test-embed").unwrap(), vec![]);
    let live = db.projections().unwrap();
    db.rebuild_projections().unwrap();
    assert_eq!(db.projections().unwrap(), live);

    // Masked again, nothing changes.
    let again = db
        .mask(
            &[masked(&e, "key:e-1:[masked credential]")],
            &db.snapshots().unwrap(),
        )
        .unwrap();
    assert_eq!(again, Masked::default());

    // No file of the folder keeps the credential: not the database, its index or its
    // free pages, and not the snapshot.
    let root = db.root().to_path_buf();
    drop(db);
    for (path, bytes) in files(&root) {
        assert!(
            !contains(&bytes, SECRET.as_bytes()),
            "{} holds the credential",
            path.display()
        );
    }
}

#[test]
fn a_masked_key_another_record_holds_is_left_to_that_record() {
    // Masked, two records can come to the same key: the same message stored before
    // masking and again after it. The one that holds the key keeps it; the other keeps
    // its id and its masked text, with no key.
    let db = fresh("mask-key-held");
    let at = t("2026-03-02T08:00:00Z");
    let old = said("e-1", at);
    let twin = masked(
        &note("e-2", at, &["people/ines-okafor"], ""),
        "key:[masked credential]",
    );
    db.append(
        LogId::Observed,
        at,
        &[Row::Event(old.clone()), Row::Event(twin.clone())],
        None,
    )
    .unwrap();

    let done = db
        .mask(
            &[masked(&old, "key:[masked credential]")],
            &db.snapshots().unwrap(),
        )
        .unwrap();
    assert_eq!((done.records, done.keys_dropped), (1, 1));
    let rows = observed(&db);
    let mut expected = masked(&old, "key:[masked credential]");
    expected.content_key = None;
    assert_eq!(rows, vec![expected, twin]);
}

#[test]
fn a_run_whose_history_held_a_masked_record_is_not_replayable() {
    // Masking is erasure of part of a record: played again, the run would read another
    // text. One whose history ends before the record reads what it read.
    let db = fresh("mask-runs");
    let e = said("e-1", t("2026-03-02T08:00:00Z"));
    append_event(&db, LogId::Observed, &e);
    for at in [t("2026-03-03T08:00:00Z"), t("2026-03-01T08:00:00Z")] {
        db.record_run(&frame(at), &choice("people/ines-okafor", "ask"), 0, at)
            .unwrap();
    }
    db.mask(&[masked(&e, "key:e-1:[masked credential]")], &[])
        .unwrap();
    let replayable: Vec<bool> = db.runs().unwrap().iter().map(|r| r.replayable).collect();
    assert_eq!(replayable, [false, true]);
}
