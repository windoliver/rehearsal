//! The envelope of section 10 (sentences 1, 2 and 10; done when 2): what a stored record
//! carries, one record however many routes it came by, an edit as the next version, a
//! delete as a tombstone, and the raw file kept in `blobs/` under its hash.

mod support;

use ingest::handoff::Page;
use ingest::{AddFile, Ingest, Line, NoHooks, Outcome, add_file, hand_in};
use kernel::engine;
use kernel::nouns::{SourceId, Time, Value};
use sources::files::{Format, Options};
use support::*;

fn sam() -> Options {
    Options {
        me: vec!["sam@example.com".into(), "Sam Ferro".into()],
        zone: Some("Europe/Berlin".into()),
        account: None,
        day_first: None,
    }
}

fn add(db: &store::Db, file: &str, format: Format, source: &str, now: Time) -> ingest::Added {
    add_file(
        db,
        &AddFile {
            path: importer_fixture(file),
            format,
            options: sam(),
            source: SourceId::new(source),
        },
        &NoHooks,
        now,
    )
    .unwrap()
}

const ADA: &str = "<m1.ada@example.org>";

#[test]
fn a_record_from_a_file_carries_the_whole_envelope_and_points_at_the_file_kept_by_its_hash() {
    let db = folder("envelope");
    let now = t("2026-12-10T12:00:00Z");
    let added = add(&db, "mail/plain.mbox", Format::Mbox, "mbox", now);
    assert!(added.counts.added >= 3, "{:?}", added.counts);

    let ingest = Ingest::open(&db).unwrap();
    let rows = observed(&db);
    let ada = rows
        .iter()
        .find(|e| text(e, "seen_via").contains(ADA))
        .expect("Ada's message is stored");

    // `id` is the hash of the content key.
    let key = ada.content_key.as_deref().expect("a content key");
    assert_eq!(ada.id.as_str(), sha256(key.as_bytes()));
    // `version`, `supersedes`, source time, fetched time and recorded time.
    assert_eq!(ada.fields.get("version"), Some(&Value::Number(1.0)));
    assert_eq!(ada.supersedes, None);
    assert_eq!(ada.at, t("2026-12-08T10:43:12Z"));
    assert_eq!(text(ada, "fetched_at"), now.to_string());
    assert_eq!(ada.recorded_at, now);
    assert_eq!(
        ada.fields.get("untrusted_content"),
        Some(&Value::Bool(true))
    );
    // `seen_via`: one line, this route.
    assert_eq!(
        ingest.seen_via(&ada.id).unwrap(),
        vec![Line {
            source: "mbox".into(),
            account_id: String::new(),
            native_id: ADA.into(),
        }]
    );

    // `raw_ref`: the file, kept in blobs/ under its hash.
    let bytes = std::fs::read(importer_fixture("mail/plain.mbox")).unwrap();
    let hash = sha256(&bytes);
    assert_eq!(text(ada, "raw_ref"), format!("blob://{hash}"));
    assert_eq!(db.blob(&hash).unwrap().as_deref(), Some(bytes.as_slice()));
    assert_eq!(blobs(&db), vec![hash]);
}

#[test]
fn the_same_message_by_two_routes_is_one_record_with_two_seen_via_lines() {
    let db = folder("two-routes");
    add(
        &db,
        "mail/plain.mbox",
        Format::Mbox,
        "mbox",
        t("2026-12-10T12:00:00Z"),
    );
    let second = add(
        &db,
        "mail/takeout.mbox",
        Format::Takeout,
        "takeout",
        t("2026-12-10T13:00:00Z"),
    );
    assert!(second.counts.linked >= 1, "{:?}", second.counts);

    let ingest = Ingest::open(&db).unwrap();
    let rows = observed(&db);
    let ada: Vec<_> = rows
        .iter()
        .filter(|e| text(e, "seen_via").contains(ADA))
        .collect();
    assert_eq!(ada.len(), 1, "one record, not one per route");
    let lines = ingest.seen_via(&ada[0].id).unwrap();
    let routes: Vec<&str> = lines.iter().map(|l| l.source.as_str()).collect();
    assert_eq!(routes, ["mbox", "takeout"], "{lines:?}");

    // The same file again by the same route adds nothing: no record, no line.
    let again = add(
        &db,
        "mail/plain.mbox",
        Format::Mbox,
        "mbox",
        t("2026-12-10T14:00:00Z"),
    );
    assert_eq!(
        again.counts.added + again.counts.linked,
        0,
        "{:?}",
        again.counts
    );
    assert_eq!(observed(&db).len(), rows.len());
    assert_eq!(ingest.seen_via(&ada[0].id).unwrap(), lines);
}

fn page(json: serde_json::Value) -> Page {
    serde_json::from_value(json).expect("a hand-off page")
}

fn one(source: &str, record: serde_json::Value) -> Page {
    page(serde_json::json!({
        "source": source,
        "account_id": "me@example.com",
        "records": [record],
    }))
}

#[test]
fn an_edit_at_the_source_is_the_next_version_and_a_delete_is_a_tombstone_version() {
    let db = folder("versions");
    open_source(&db, "chat");
    let first = hand_in(
        &db,
        &one(
            "chat",
            serde_json::json!({
                "type": "message", "native_id": "msg-1", "source_ts": "2026-12-08T10:00:00Z",
                "thread_id": "t-1", "sender_id": MAYA,
                "recipients": {"to": [ME], "cc": []},
                "body_text": "Draft numbers are in the sheet.",
            }),
        ),
        &NoHooks,
        t("2026-12-10T12:00:00Z"),
    )
    .unwrap();
    let v1 = first.stored[0].id.clone().unwrap();
    assert_eq!(first.stored[0].outcome, Outcome::Added);

    let edited = hand_in(
        &db,
        &one(
            "chat",
            serde_json::json!({
                "type": "message", "native_id": "msg-1", "source_ts": "2026-12-08T10:00:00Z",
                "edited_at": "2026-12-08T10:05:00Z",
                "thread_id": "t-1", "sender_id": MAYA,
                "recipients": {"to": [ME], "cc": []},
                "body_text": "Final numbers are in the sheet.",
            }),
        ),
        &NoHooks,
        t("2026-12-10T13:00:00Z"),
    )
    .unwrap();
    assert_eq!(edited.stored[0].outcome, Outcome::Version);
    let v2 = edited.stored[0].id.clone().unwrap();
    assert_ne!(v1, v2);

    let deleted = hand_in(
        &db,
        &one(
            "chat",
            serde_json::json!({
                "type": "message", "native_id": "msg-1", "source_ts": "2026-12-08T11:00:00Z",
                "deleted": true,
            }),
        ),
        &NoHooks,
        t("2026-12-10T14:00:00Z"),
    )
    .unwrap();
    assert_eq!(deleted.stored[0].outcome, Outcome::Tombstone);
    let v3 = deleted.stored[0].id.clone().unwrap();

    let rows = observed(&db);
    assert_eq!(
        rows.len(),
        3,
        "each version is its own row; none is changed"
    );
    let get = |id: &kernel::nouns::EventId| rows.iter().find(|e| e.id == *id).unwrap();
    assert_eq!(get(&v1).supersedes, None);
    assert_eq!(get(&v2).supersedes, Some(v1.clone()));
    assert_eq!(get(&v2).fields.get("version"), Some(&Value::Number(2.0)));
    assert_eq!(text(get(&v2), "edited_at"), "2026-12-08T10:05:00Z");
    assert_eq!(
        text(get(&v1), "body_text"),
        "Draft numbers are in the sheet."
    );
    let tomb = get(&v3);
    assert!(tomb.deleted);
    assert_eq!(tomb.supersedes, Some(v2.clone()));
    assert_eq!(tomb.fields.get("version"), Some(&Value::Number(3.0)));
    assert!(
        !tomb.fields.contains_key("body_text"),
        "a tombstone carries no content"
    );

    // Read as of each time: the draft, then the final text, then nothing.
    let seen = |as_of: &str| -> Vec<String> {
        engine::history(&rows, t(as_of), Time::LATEST)
            .iter()
            .map(|e| text(e, "body_text").to_owned())
            .collect()
    };
    assert_eq!(
        seen("2026-12-08T10:30:00Z"),
        ["Final numbers are in the sheet."]
    );
    assert!(seen("2026-12-08T12:00:00Z").is_empty());

    // Every version has its line from the route.
    let ingest = Ingest::open(&db).unwrap();
    for id in [&v1, &v2, &v3] {
        assert_eq!(ingest.seen_via(id).unwrap()[0].native_id, "msg-1");
    }

    // A delete of something never stored stores nothing.
    let nothing = hand_in(
        &db,
        &one(
            "chat",
            serde_json::json!({
                "type": "message", "native_id": "msg-9", "source_ts": "2026-12-08T11:00:00Z",
                "deleted": true,
            }),
        ),
        &NoHooks,
        t("2026-12-10T15:00:00Z"),
    )
    .unwrap();
    assert_eq!(nothing.stored[0].outcome, Outcome::Dropped);
    assert_eq!(observed(&db).len(), 3);
}

#[test]
fn a_place_in_a_file_is_not_an_identity_so_two_texts_at_one_line_are_two_records() {
    let db = folder("places");
    open_source(&db, "chat");
    for (n, body) in ["Pump is on.", "Pump is off."].iter().enumerate() {
        let done = hand_in(
            &db,
            &one(
                "chat",
                serde_json::json!({
                    "type": "message", "native_id": "line 4",
                    "source_ts": format!("2026-12-08T1{n}:00:00Z"),
                    "thread_id": "family", "sender_id": MAYA,
                    "recipients": {"to": [ME], "cc": []},
                    "body_text": body,
                }),
            ),
            &NoHooks,
            t("2026-12-10T12:00:00Z").plus(hours(n as i64)),
        )
        .unwrap();
        assert_eq!(done.stored[0].outcome, Outcome::Added);
    }
    let rows = observed(&db);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|e| e.supersedes.is_none()));
}

/// #122. Adding the same file again read its records and accounted for none of them.
#[test]
fn a_file_added_twice_counts_its_records_as_unchanged() {
    let db = folder("added-twice");
    let now = t("2026-12-10T12:00:00Z");
    let first = add(&db, "mail/plain.mbox", Format::Mbox, "mbox", now);
    assert!(first.counts.added >= 3, "{:?}", first.counts);
    let rows = observed(&db).len();
    let again = add(&db, "mail/plain.mbox", Format::Mbox, "mbox", now);
    assert_eq!(again.counts.added, 0, "{:?}", again.counts);
    assert_eq!(
        again.counts.unchanged, first.counts.added,
        "{:?}",
        again.counts
    );
    assert_eq!(observed(&db).len(), rows, "nothing stored twice");
}
