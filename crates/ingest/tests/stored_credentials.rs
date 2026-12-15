//! #147: records stored before ingest masked credentials (#129) are masked once, in place,
//! by [`credentials::mask_stored`]. Each keeps its id, so whatever cites it still finds it,
//! and takes the text and content key ingest gives the same item today, so adding the
//! item again adds nothing. The raw item in `blobs/` keeps the original.
//!
//! The credential and every name here are invented.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ingest::credentials::{self, FIELD, Pass, mask_record};
use ingest::{Ingest, NoHooks, Outcome, Raw};
use kernel::nouns::{Event, EventId, SourceId, Time, Value};
use sha2::{Digest, Sha256};
use sources::files::envelope::{self, Body, CalendarEvent, Origin, Record, hex, id_of};
use store::{Db, Masked};
use support::*;

const SECRET: &str = "kite-string-fake";

/// Two items that carry the credential: a line of a chat export, a place in a file, so
/// another text there is another record; and a message with the service's own id, so
/// another text under it is its next version.
fn items() -> Vec<Event> {
    vec![
        message(
            "chat",
            "line 3",
            t("2026-12-08T09:00:00Z"),
            MAYA,
            &[ME],
            "t-kite",
            &format!("Wifi password: {SECRET} (ask Dan for the guest one)"),
        ),
        message(
            "chat",
            "msg-7",
            t("2026-12-08T09:05:00Z"),
            MAYA,
            &[ME],
            "t-kite",
            &format!("export DB_PASSWORD={SECRET} && make run"),
        ),
    ]
}

/// A meeting with the credential in its description. Its content key is only its organiser,
/// start and title; whether it changed is told by its other fields.
fn meeting() -> Event {
    let record = Record {
        source_ts: t("2026-12-08T09:00:00Z"),
        account_id: "acct".into(),
        native_id: "evt-1".into(),
        edited_at: None,
        body: Body::Event(CalendarEvent {
            organiser: MAYA.into(),
            start: t("2026-12-14T10:00:00Z"),
            end: None,
            all_day: false,
            title: "Kite review".into(),
            description: Some(format!("Room wifi password: {SECRET}")),
            location: None,
            attendees: vec![ME.into()],
            responses: BTreeMap::new(),
            recurrence: None,
            exdates: None,
            time_zone: None,
            sitting: None,
            status: None,
        }),
    };
    let mut e = envelope::envelope(
        record,
        0,
        &Origin {
            source: "chat".into(),
            fetched_at: t("2026-12-10T12:00:00Z"),
            raw_ref: String::new(),
        },
    );
    e.fields.remove("raw_ref");
    e
}

/// Store `items` as ingest did before #129, through the commit of today: each staged
/// with no masking, so its text and content key hold the credential and its id is the
/// hash of that key; its raw item kept in `blobs/`.
fn store_unmasked(db: &Db, source: &SourceId, items: Vec<Event>, now: Time) -> Vec<EventId> {
    let ingest = Ingest::open(db).unwrap();
    let reader = Stub::new(source, items.clone(), 10);
    let mut part = ingest.read(source, &reader, now).unwrap();
    for (staged, item) in part.staged.iter_mut().zip(items) {
        let raw = serde_json::to_vec(&item).unwrap();
        let mut old = item;
        old.fields
            .entry("fetched_at".into())
            .or_insert_with(|| staged.record.fields["fetched_at"].clone());
        old.fields.insert(
            "raw_ref".into(),
            Value::Text(format!("blob://{}", hex(&Sha256::digest(&raw)))),
        );
        old.id = EventId::new(id_of(old.content_key.as_deref().unwrap()));
        staged.record = old;
        staged.raw = Raw::Bytes(raw);
    }
    let batch = ingest.batch(vec![part]).unwrap();
    let done = ingest.commit(&batch, &NoHooks, now).unwrap();
    done.done.into_iter().map(|d| d.id.unwrap()).collect()
}

/// The same items read again from the start, as a file added again is: by a build that
/// masks at ingest.
fn add_again(db: &Db, source: &SourceId, items: Vec<Event>, now: Time) -> Vec<Outcome> {
    let ingest = Ingest::open(db).unwrap();
    let reader = Stub::new(source, items, 10);
    let part = ingest
        .read_page(source, &reader, &sources::files::start(source), now)
        .unwrap();
    let batch = ingest.batch(vec![part]).unwrap();
    let done = ingest.commit(&batch, &NoHooks, now).unwrap();
    done.done.into_iter().map(|d| d.outcome).collect()
}

fn holds_secret(e: &Event) -> bool {
    serde_json::to_string(&e.fields).unwrap().contains(SECRET)
        || e.content_key
            .as_deref()
            .unwrap_or_default()
            .contains(SECRET)
}

/// Every byte of the data folder outside `blobs/`, where restricted originals live.
fn outside_blobs(db: &Db) -> String {
    fn walk(dir: &Path, blobs: &Path, out: &mut Vec<u8>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path == blobs {
                continue;
            }
            if path.is_dir() {
                walk(&path, blobs, out);
            } else {
                out.extend(std::fs::read(&path).unwrap_or_default());
            }
        }
    }
    let mut out = Vec::new();
    walk(db.root(), &db.root().join(store::folder::BLOBS), &mut out);
    String::from_utf8_lossy(&out).into_owned()
}

#[test]
fn an_old_folder_is_masked_in_place_and_adding_its_items_again_adds_nothing() {
    let db = folder("stored-masked");
    let chat = open_source(&db, "chat");
    let ids = store_unmasked(&db, &chat, items(), t("2026-12-10T12:00:00Z"));
    let before = observed(&db);
    assert_eq!(before.len(), 2);
    assert!(before.iter().all(holds_secret), "stored as before #129");
    let kept: Vec<Vec<u8>> = blobs(&db)
        .iter()
        .map(|h| db.blob(h).unwrap().unwrap())
        .collect();
    assert_eq!(kept.len(), 2);

    let done = credentials::mask_stored(&db, &db.snapshots().unwrap()).unwrap();
    assert_eq!(done.records, 2);

    let after = observed(&db);
    assert_eq!(after.len(), 2, "masked in place, nothing added");
    for (old, now) in before.iter().zip(&after) {
        assert_eq!(now.id, old.id, "the id stays, so citations still find it");
        assert!(!holds_secret(now), "{now:?}");
        assert_eq!(now.fields.get(FIELD), Some(&Value::Number(1.0)));
        // What ingest stores for the same item today.
        let mut today = old.clone();
        assert_eq!(mask_record(&mut today), 1);
        assert_eq!(now.content_key, today.content_key);
        assert_eq!(now.fields, today.fields);
    }
    assert_eq!(after.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), ids);
    assert_eq!(db.search(SECRET).unwrap(), vec![], "the index lost it too");
    assert!(!outside_blobs(&db).contains(SECRET));

    // The raw items stay as they were: the restricted originals.
    let still: Vec<Vec<u8>> = blobs(&db)
        .iter()
        .map(|h| db.blob(h).unwrap().unwrap())
        .collect();
    assert_eq!(still, kept);
    assert!(
        still
            .iter()
            .all(|raw| String::from_utf8_lossy(raw).contains(SECRET))
    );

    // Added again, the items are the records already held.
    let outcomes = add_again(&db, &chat, items(), t("2026-12-11T12:00:00Z"));
    assert_eq!(outcomes, vec![Outcome::Unchanged, Outcome::Unchanged]);
    assert_eq!(observed(&db), after);
}

#[test]
fn masking_an_old_folder_twice_changes_nothing() {
    let db = folder("stored-twice");
    let chat = open_source(&db, "chat");
    store_unmasked(&db, &chat, items(), t("2026-12-10T12:00:00Z"));
    assert_eq!(
        credentials::mask_stored(&db, &db.snapshots().unwrap())
            .unwrap()
            .records,
        2
    );
    let file = db.root().join(store::folder::DB_FILE);
    let once = std::fs::read(&file).unwrap();

    assert_eq!(
        credentials::mask_stored(&db, &db.snapshots().unwrap()).unwrap(),
        Masked::default()
    );
    assert!(
        std::fs::read(&file).unwrap() == once,
        "the database is as it was"
    );

    // The server runs the pass once per folder, and never again.
    let now = t("2026-12-11T12:00:00Z");
    // One whose copies could not be masked has not run.
    let failed = credentials::mask_stored_once(&db, now, |_, _| Err("no room".into()));
    assert!(failed.is_err(), "{failed:?}");
    let mut copies = Vec::new();
    let mut once = || {
        credentials::mask_stored_once(&db, now, |_, mask| {
            copies.push(mask(&format!("password: {SECRET}")));
            Ok(())
        })
        .unwrap()
    };
    assert_eq!(once(), Some(Pass::default()));
    assert_eq!(once(), None);
    assert_eq!(copies, [format!("password: {}", credentials::MARKER)]);
}

#[test]
fn an_item_added_again_before_the_pass_keeps_one_identity_after_it() {
    // A build that masks, run on an old folder before the pass: the item no longer
    // matches its old key, so the chat line is stored again beside the old record and the
    // message becomes its own next version.
    let db = folder("stored-twin");
    let chat = open_source(&db, "chat");
    store_unmasked(&db, &chat, items(), t("2026-12-10T12:00:00Z"));
    let early = add_again(&db, &chat, items(), t("2026-12-11T12:00:00Z"));
    assert_eq!(early, vec![Outcome::Added, Outcome::Version]);
    let stored = observed(&db).len();
    assert_eq!(stored, 4);

    // The old records are masked; the masked key stays with the record that holds it.
    let done = credentials::mask_stored(&db, &db.snapshots().unwrap()).unwrap();
    assert_eq!((done.records, done.keys_dropped), (2, 2));
    assert!(observed(&db).iter().all(|e| !holds_secret(e)));
    assert!(!outside_blobs(&db).contains(SECRET));

    let later = add_again(&db, &chat, items(), t("2026-12-12T12:00:00Z"));
    assert_eq!(later, vec![Outcome::Unchanged, Outcome::Unchanged]);
    assert_eq!(observed(&db).len(), stored);
}

#[test]
fn a_masked_meeting_added_again_is_the_meeting_held() {
    let now = t("2026-12-10T12:00:00Z");
    let db = folder("stored-meeting");
    let chat = open_source(&db, "chat");
    store_unmasked(&db, &chat, vec![meeting()], now);
    assert_eq!(
        credentials::mask_stored(&db, &db.snapshots().unwrap())
            .unwrap()
            .records,
        1
    );
    let masked = observed(&db);
    let again = add_again(&db, &chat, vec![meeting()], t("2026-12-11T12:00:00Z"));
    assert_eq!(again, vec![Outcome::Unchanged]);
    assert_eq!(observed(&db), masked);

    // Added again before the pass, it is a version that says the same once masked.
    let db = folder("stored-meeting-twin");
    let chat = open_source(&db, "chat");
    store_unmasked(&db, &chat, vec![meeting()], now);
    let early = add_again(&db, &chat, vec![meeting()], t("2026-12-11T12:00:00Z"));
    assert_eq!(early, vec![Outcome::Version]);
    assert_eq!(
        credentials::mask_stored(&db, &db.snapshots().unwrap())
            .unwrap()
            .records,
        1
    );
    assert!(observed(&db).iter().all(|e| !holds_secret(e)));
    let later = add_again(&db, &chat, vec![meeting()], t("2026-12-12T12:00:00Z"));
    assert_eq!(later, vec![Outcome::Unchanged]);
    assert_eq!(observed(&db).len(), 2);
}

#[test]
fn a_record_whose_evidence_was_redirected_keeps_its_own_provenance() {
    let db = folder("stored-evidence");
    let chat = open_source(&db, "chat");
    let ids = store_unmasked(&db, &chat, items()[..1].to_vec(), t("2026-12-10T12:00:00Z"));
    let id = ids[0].as_str();
    let stored_ref = || -> String {
        db.read_sql(|c| {
            c.query_row(
                "SELECT json_extract(fields, '$.raw_ref') FROM observed WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
        })
        .unwrap()
    };
    let own = stored_ref();
    // Retention gave the record evidence of its own (#64): a read shows that blob, and
    // the row keeps the one it was stored with.
    let evidence = db
        .attach(&ids[0], b"the record's own evidence, invented")
        .unwrap();
    db.retire_archives(
        &BTreeSet::new(),
        &BTreeMap::from([(id.to_owned(), evidence.clone())]),
        &BTreeSet::new(),
        |_, _, _| Ok(()),
    )
    .unwrap();
    let shown = format!("blob://{evidence}");
    assert_eq!(text(&observed(&db)[0], "raw_ref"), shown);

    credentials::mask_stored(&db, &db.snapshots().unwrap()).unwrap();
    assert!(!holds_secret(&observed(&db)[0]));
    assert_eq!(stored_ref(), own, "the row keeps its own provenance");
    assert_eq!(text(&observed(&db)[0], "raw_ref"), shown);
    let live = db.projections().unwrap();
    db.rebuild_projections().unwrap();
    assert_eq!(
        db.projections().unwrap(),
        live,
        "the index is as a rebuild makes it"
    );
}
