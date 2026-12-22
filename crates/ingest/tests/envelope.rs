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

// ---------------------------------------------------------------------------
// A calendar event changed at its source (#136, sentence 3). Its content key is only its
// organiser, start and title, so a meeting cancelled, or its attendees changed, keeps the
// key it had. Every meeting and address here is invented.

/// The importers' invented calendar, with `edits` made to its text: another export of it.
fn export(name: &str, edits: &[(&str, &str)]) -> std::path::PathBuf {
    let mut ics = std::fs::read_to_string(importer_fixture("calendar/calendar.ics")).unwrap();
    for (from, to) in edits {
        assert!(ics.contains(from), "{from:?} is in the calendar");
        ics = ics.replace(from, to);
    }
    let dir = scratch("exports");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, ics).unwrap();
    path
}

fn add_export(db: &store::Db, path: &std::path::Path, now: Time) -> ingest::Counts {
    add_file(
        db,
        &AddFile {
            path: path.to_owned(),
            format: Format::Calendar,
            options: sam(),
            source: SourceId::new("calendar"),
        },
        &NoHooks,
        now,
    )
    .unwrap()
    .counts
}

/// The rows that hold the event a source names `native`, oldest first.
fn versions(db: &store::Db, native: &str) -> Vec<kernel::nouns::Event> {
    observed(db)
        .into_iter()
        .filter(|e| text(e, "seen_via").contains(native))
        .collect()
}

const PUMP: &str = "pump-check-1@example.org";

#[test]
fn a_meeting_cancelled_in_a_later_export_is_the_next_version_of_its_record() {
    let db = folder("calendar-cancelled");
    let before = export("before.ics", &[]);
    let cancelled = export(
        "cancelled.ics",
        &[
            ("SUMMARY:Pump check", "SUMMARY:Pump check\nSTATUS:CANCELLED"),
            ("20261130T150000Z", "20261209T080000Z"),
        ],
    );
    let first = add_export(&db, &before, t("2026-12-02T09:00:00Z"));
    assert_eq!(first.added, 3, "{first:?}");

    let now = t("2026-12-09T09:00:00Z");
    let second = add_export(&db, &cancelled, now);
    assert_eq!(
        (second.versions, second.unchanged, second.added),
        (1, 2, 0),
        "{second:?}"
    );
    let rows = versions(&db, PUMP);
    let [v1, v2] = rows.as_slice() else {
        panic!("the record, then its next version: {rows:#?}");
    };
    assert_eq!(v1.supersedes, None);
    assert!(
        !v1.fields.contains_key("status"),
        "the first version stays as it was"
    );
    assert_eq!(v2.supersedes, Some(v1.id.clone()));
    assert_eq!(v2.fields.get("version"), Some(&Value::Number(2.0)));
    assert_eq!(text(v2, "status"), "cancelled");
    assert_eq!(text(v2, "title"), "Pump check");
    assert_eq!(v2.at, t("2026-12-09T08:00:00Z"));
    assert!(!v2.deleted);
    let key = v2.content_key.as_deref().expect("a content key");
    assert_eq!(
        v2.id.as_str(),
        sha256(key.as_bytes()),
        "its id is the hash of its key"
    );
    let ingest = Ingest::open(&db).unwrap();
    assert_eq!(ingest.seen_via(&v2.id).unwrap()[0].native_id, PUMP);
    let kept = sha256(&std::fs::read(&cancelled).unwrap());
    assert_eq!(text(v2, "raw_ref"), format!("blob://{kept}"));
    assert!(db.blob(&kept).unwrap().is_some(), "its file is kept");

    // A reader of the log sees the meeting once, cancelled.
    let seen: Vec<String> = engine::history(&observed(&db), Time::LATEST, Time::LATEST)
        .iter()
        .filter(|e| text(e, "title") == "Pump check")
        .map(|e| text(e, "status").to_owned())
        .collect();
    assert_eq!(seen, ["cancelled"]);

    // Either export again stores nothing: the older one is not a change back. Nor is one
    // made between the two and added late.
    let between = export(
        "between.ics",
        &[
            ("LOCATION:Shed", "LOCATION:Barn"),
            ("20261130T150000Z", "20261205T150000Z"),
        ],
    );
    for path in [&cancelled, &before, &between, &cancelled] {
        let again = add_export(&db, path, now.plus(hours(1)));
        assert_eq!(again.unchanged, 3, "{again:?}");
        assert_eq!(observed(&db).len(), 4);
    }

    // Put back on at the source, with the words it had first: the next version again.
    let back = export("back.ics", &[("20261130T150000Z", "20261209T120000Z")]);
    let third = add_export(&db, &back, t("2026-12-09T13:00:00Z"));
    assert_eq!(third.versions, 1, "{third:?}");
    let rows = versions(&db, PUMP);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].supersedes, Some(v2.id.clone()));
    assert_eq!(rows[2].fields.get("version"), Some(&Value::Number(3.0)));
    assert!(!rows[2].fields.contains_key("status"));
}

/// An event handed in by an agent, with `change` laid over it.
fn review(change: serde_json::Value) -> serde_json::Value {
    let mut record = serde_json::json!({
        "type": "event", "native_id": "review-1", "source_ts": "2026-12-08T10:00:00Z",
        "organiser": MAYA, "start": "2026-12-11T10:00:00Z", "end": "2026-12-11T11:00:00Z",
        "title": "Budget review", "attendees": [ME, BOB],
    });
    for (name, value) in change.as_object().unwrap() {
        record[name] = value.clone();
    }
    record
}

#[test]
fn an_event_handed_in_again_with_other_details_is_its_next_version() {
    let db = folder("handoff-event-changed");
    open_source(&db, "agenda");
    let mut now = t("2026-12-10T12:00:00Z");
    let mut send = |record: serde_json::Value| {
        now = now.plus(hours(1));
        let done = hand_in(&db, &one("agenda", record), &NoHooks, now).unwrap();
        (
            done.stored[0].outcome,
            done.stored[0].id.clone().expect("it is held"),
        )
    };
    let (outcome, v1) = send(review(serde_json::json!({})));
    assert_eq!(outcome, Outcome::Added);
    // The attendees change, then the meeting is cancelled. The agent sends the source
    // time it sent before.
    let fewer = review(serde_json::json!({"attendees": [ME]}));
    let (outcome, v2) = send(fewer.clone());
    assert_eq!(outcome, Outcome::Version);
    let off = review(serde_json::json!({"attendees": [ME], "status": "cancelled"}));
    let (outcome, v3) = send(off.clone());
    assert_eq!(outcome, Outcome::Version);

    let rows = observed(&db);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter()
            .map(|e| e.supersedes.clone())
            .collect::<Vec<_>>(),
        [None, Some(v1.clone()), Some(v2.clone())]
    );
    assert_eq!(text(&rows[0], "attendees"), format!(r#"["{ME}","{BOB}"]"#));
    assert_eq!(text(&rows[1], "attendees"), format!(r#"["{ME}"]"#));
    assert!(!rows[1].fields.contains_key("status"));
    assert_eq!(text(&rows[2], "status"), "cancelled");

    // Every page sent again, as an agent does after a crash: the same ids, nothing new.
    for (record, id) in [
        (review(serde_json::json!({})), &v1),
        (fewer, &v2),
        (off, &v3),
    ] {
        assert_eq!(send(record), (Outcome::Unchanged, id.clone()));
    }
    assert_eq!(observed(&db).len(), 3);
}

/// One page can carry an event as it was and as it is, beside versions already stored.
#[test]
fn an_event_changed_twice_keeps_one_line_of_versions_whatever_one_page_carries() {
    let db = folder("calendar-one-line");
    open_source(&db, "agenda");
    let at = |ts: &str, location: &str| {
        review(serde_json::json!({"source_ts": ts, "location": location}))
    };
    let shed = at("2026-12-08T10:00:00Z", "Shed");
    let barn = at("2026-12-08T11:00:00Z", "Barn");
    let yard = at("2026-12-08T12:00:00Z", "Yard");
    for (n, records) in [
        serde_json::json!([shed]),
        serde_json::json!([barn]),
        serde_json::json!([shed, yard]),
    ]
    .into_iter()
    .enumerate()
    {
        let p = page(serde_json::json!({
            "source": "agenda", "account_id": "me@example.com", "records": records,
        }));
        hand_in(
            &db,
            &p,
            &NoHooks,
            t("2026-12-10T12:00:00Z").plus(hours(n as i64)),
        )
        .unwrap();
    }
    let rows = observed(&db);
    let places: Vec<&str> = rows.iter().map(|e| text(e, "location")).collect();
    assert_eq!(places, ["Shed", "Barn", "Yard"]);
    assert_eq!(rows[1].supersedes, Some(rows[0].id.clone()));
    assert_eq!(rows[2].supersedes, Some(rows[1].id.clone()));
    assert_eq!(
        engine::history(&rows, Time::LATEST, Time::LATEST).len(),
        1,
        "one latest version"
    );
}

/// Two sources word one meeting differently. That is no edit, however much later the one
/// was changed; a cancellation by either is.
#[test]
fn another_source_of_a_meeting_can_cancel_it_but_not_reword_it() {
    let db = folder("calendar-routes");
    for source in ["agenda", "phone", "desk"] {
        open_source(&db, source);
    }
    let mut now = t("2026-12-10T12:00:00Z");
    let mut send = |source: &str, change: serde_json::Value| {
        now = now.plus(hours(1));
        hand_in(&db, &one(source, review(change)), &NoHooks, now)
            .unwrap()
            .stored[0]
            .outcome
    };
    let words = serde_json::json!({
        "native_id": "ph-77", "description": "From the phone.",
        "source_ts": "2026-12-09T07:00:00Z",
    });
    let off = serde_json::json!({
        "native_id": "ph-77", "description": "From the phone.",
        "source_ts": "2026-12-09T08:00:00Z", "status": "cancelled",
    });
    assert_eq!(send("agenda", serde_json::json!({})), Outcome::Added);
    assert_eq!(send("phone", words.clone()), Outcome::Linked);
    assert_eq!(send("phone", words), Outcome::Unchanged);
    assert_eq!(observed(&db).len(), 1, "one meeting, one record");

    assert_eq!(send("phone", off.clone()), Outcome::Version);
    assert_eq!(send("phone", off), Outcome::Unchanged);
    // The other sources still say what they said before it was cancelled, or say it later
    // in words of their own.
    assert_eq!(send("agenda", serde_json::json!({})), Outcome::Unchanged);
    let desk = serde_json::json!({
        "native_id": "dk-5", "status": "Cancelled", "source_ts": "2026-12-09T09:00:00Z",
    });
    assert_eq!(send("desk", desk.clone()), Outcome::Linked);
    assert_eq!(send("desk", desk), Outcome::Unchanged);
    let rows = observed(&db);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].supersedes, Some(rows[0].id.clone()));
    assert_eq!(text(&rows[1], "status"), "cancelled");
}

/// One sync reads two calendars that both hold the meeting, cancelled in each.
#[test]
fn a_meeting_cancelled_in_two_calendars_of_one_sync_is_cancelled_once() {
    let db = folder("calendar-one-sync");
    let ingest = Ingest::open(&db).unwrap();
    for (n, source) in ["agenda", "phone"].into_iter().enumerate() {
        open_source(&db, source);
        let now = t("2026-12-10T12:00:00Z").plus(hours(n as i64));
        hand_in(
            &db,
            &one(source, review(serde_json::json!({}))),
            &NoHooks,
            now,
        )
        .unwrap();
    }
    let now = t("2026-12-10T15:00:00Z");
    let off = |source: &str, description: &str| {
        let record = review(serde_json::json!({
            "source_ts": "2026-12-09T08:00:00Z", "status": "cancelled", "description": description,
        }));
        ingest::handoff::stage(&ingest, &one(source, record), now).unwrap()
    };
    let batch = ingest
        .batch(vec![
            off("agenda", "Off."),
            off("phone", "It will not be held."),
        ])
        .unwrap();
    ingest.commit(&batch, &NoHooks, now).unwrap();
    let latest = engine::history(&observed(&db), Time::LATEST, Time::LATEST);
    assert_eq!(latest.len(), 1, "one latest version: {latest:#?}");
    assert_eq!(text(&latest[0], "status"), "cancelled");
}

/// Two meetings of one calendar can share an organiser, a start and a title: a repeating
/// meeting and its one changed sitting do. Cancelling the one must not cancel the other.
#[test]
fn a_change_to_one_meeting_leaves_another_with_the_same_key_as_it_was() {
    let db = folder("calendar-same-key");
    open_source(&db, "agenda");
    open_source(&db, "phone");
    let mut now = t("2026-12-10T12:00:00Z");
    let mut send = |source: &str, change: serde_json::Value| {
        now = now.plus(hours(1));
        hand_in(&db, &one(source, review(change)), &NoHooks, now).unwrap()
    };
    let sitting = "review-1 20261211T100000Z";
    let off = serde_json::json!({
        "native_id": sitting, "source_ts": "2026-12-09T08:00:00Z", "status": "cancelled",
    });
    for source in ["agenda", "phone"] {
        send(source, serde_json::json!({}));
        send(source, serde_json::json!({"native_id": sitting}));
        send(source, off.clone());
    }
    let live: Vec<_> = engine::history(&observed(&db), Time::LATEST, Time::LATEST)
        .into_iter()
        .filter(|e| text(e, "status") != "cancelled")
        .collect();
    assert_eq!(
        live.len(),
        1,
        "the repeating meeting is still on: {live:#?}"
    );
}

/// What you had erased does not come back because the source still has it, changed or not.
#[test]
fn an_erased_meeting_stays_erased_when_its_calendar_is_added_again() {
    let db = folder("calendar-erased");
    let before = export("before.ics", &[]);
    add_export(&db, &before, t("2026-12-02T09:00:00Z"));
    let pump = versions(&db, PUMP)[0].id.clone();
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE observed SET entities = '[]', fields = '{}', content_key = NULL, erased = 1
             WHERE id = ?1",
            [pump.as_str()],
        )
    })
    .unwrap();
    let cancelled = export(
        "cancelled.ics",
        &[
            ("SUMMARY:Pump check", "SUMMARY:Pump check\nSTATUS:CANCELLED"),
            ("20261130T150000Z", "20261209T080000Z"),
        ],
    );
    for path in [&before, &cancelled] {
        let again = add_export(&db, path, t("2026-12-09T09:00:00Z"));
        assert_eq!(again.unchanged, 3, "{again:?}");
        assert!(versions(&db, PUMP).is_empty());
    }
}

/// The same mail with other words, as when its HTML is read as plain text (#330), is an
/// edit of a mail you hold. It does not bring back one you had erased.
#[test]
fn an_erased_message_stays_erased_when_its_source_gives_it_in_other_words() {
    let db = folder("message-erased");
    open_source(&db, "mail");
    let read = |id: &str, body: &str, now: &str| {
        let record = serde_json::json!({
            "type": "message", "native_id": id, "source_ts": "2026-12-08T10:00:00Z",
            "thread_id": id, "sender_id": MAYA, "recipients": {"to": [ME], "cc": []},
            "body_text": body,
        });
        let done = hand_in(&db, &one("mail", record), &NoHooks, t(now)).unwrap();
        (done.stored[0].id.clone(), done.stored[0].outcome)
    };
    let (erased, _) = read("m-1", "<p>The keys?</p>", "2026-12-10T12:00:00Z");
    read("m-2", "<p>The gate?</p>", "2026-12-10T12:00:00Z");
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE observed SET entities = '[]', fields = '{}', content_key = NULL, erased = 1
             WHERE id = ?1",
            [erased.as_ref().unwrap().as_str()],
        )
    })
    .unwrap();

    let (id, outcome) = read("m-1", "The keys?", "2026-12-10T13:00:00Z");
    assert_eq!((id, outcome), (erased, Outcome::Unchanged));
    assert_eq!(
        read("m-2", "The gate?", "2026-12-10T13:00:00Z").1,
        Outcome::Version
    );
    let words: Vec<String> = observed(&db)
        .iter()
        .map(|e| text(e, "body_text").to_owned())
        .collect();
    assert!(!words.iter().any(|w| w.contains("keys")), "{words:?}");
}
