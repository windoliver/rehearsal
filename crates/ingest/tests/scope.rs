//! Scope at ingest (sentence 7, done when 3): block rules first, then the allow-list. A
//! record outside scope is never stored: no row, no line, no blob, no text anywhere in
//! the data folder. In a mixed thread only allowed authors are read and the gap is
//! marked.

mod support;

use base64::Engine;
use ingest::{Episodes, NoHooks, Outcome, hand_in, sync};
use kernel::api::Source;
use kernel::nouns::{Event, SourceId, Time};
use kernel::schema::load_pack;
use privacy::{Book, Effect, On, Rule};
use sources::files::envelope::Mapped;
use sources::files::{Notices, pack_mappings};
use support::*;

fn page(records: serde_json::Value) -> ingest::handoff::Page {
    serde_json::from_value(serde_json::json!({
        "source": "team", "account_id": ME, "records": records,
    }))
    .unwrap()
}

fn m(native: &str, at: &str, from: &str, to: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "message", "native_id": native, "source_ts": at, "thread_id": "launch",
        "sender_id": from, "recipients": {"to": [to], "cc": []}, "body_text": body,
        "is_from_self": from == ME,
    })
}

#[test]
fn in_a_mixed_thread_only_allowed_authors_are_stored_and_the_gap_is_marked() {
    let db = folder("scope-mixed");
    let team = SourceId::new("team");
    let book = Book::open(&db).unwrap();
    book.add(&team, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    book.allow(&team, &Rule::new(On::Person, MAYA)).unwrap();

    let mut bobs = m(
        "3",
        "2026-12-08T09:20:00Z",
        BOB,
        ME,
        "Quietly: the launch slips.",
    );
    bobs["attachments"] = serde_json::json!([{
        "name": "slip.csv", "media_type": "text/csv",
        "data": base64::engine::general_purpose::STANDARD.encode("week,status\n50,slipped\n"),
    }]);
    let blobs_before = blobs(&db);
    let done = hand_in(
        &db,
        &page(serde_json::json!([
            m("1", "2026-12-08T09:00:00Z", MAYA, ME, "Launch is Thursday."),
            m("2", "2026-12-08T09:10:00Z", ME, MAYA, "Thursday works."),
            bobs,
        ])),
        &NoHooks,
        t("2026-12-10T12:00:00Z"),
    )
    .unwrap();
    let outcomes: Vec<Outcome> = done.stored.iter().map(|s| s.outcome).collect();
    assert_eq!(
        outcomes,
        [Outcome::Added, Outcome::Added, Outcome::OutOfScope]
    );
    assert_eq!(done.stored[2].id, None, "no id: nothing was stored");

    let rows = observed(&db);
    assert_eq!(rows.len(), 2);
    let all = everything(&db);
    assert!(!all.contains("launch slips"), "Bob's text is nowhere");
    assert!(!all.contains("50,slipped"), "nor his attachment");
    // The two stored records keep their raw item; Bob's is not kept.
    assert_eq!(blobs(&db).len(), blobs_before.len() + 2);

    let episodes = Episodes::open(&db).unwrap();
    let episode = episodes.of(&rows[0].id).unwrap().unwrap();
    let gaps = episodes.gaps(&episode).unwrap();
    assert_eq!(gaps.len(), 1, "the gap is marked");
    assert_eq!(gaps[0].at, t("2026-12-08T09:20:00Z"));
}

#[test]
fn a_block_rule_wins_over_the_allow_list_and_a_source_with_no_allow_list_stores_nothing() {
    let db = folder("scope-block");
    let mail = SourceId::new("mail");
    let book = Book::open(&db).unwrap();
    book.add(&mail, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    let events = vec![
        message(
            "mail",
            "1",
            t("2026-12-08T09:00:00Z"),
            MAYA,
            &[ME],
            "a",
            "Hello from Maya.",
        ),
        message(
            "mail",
            "2",
            t("2026-12-08T10:00:00Z"),
            BOB,
            &[ME],
            "b",
            "Hello from Bob.",
        ),
    ];
    let reader = || -> Vec<(SourceId, Box<dyn Source>)> {
        vec![(mail.clone(), Box::new(Stub::new(&mail, events.clone(), 10)))]
    };

    // Added but with no allow-list: nothing is read, and the cursor still moves.
    sync(&db, reader(), &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    assert!(observed(&db).is_empty());
    assert!(!everything(&db).contains("Hello from"));
    assert_eq!(stored_cursor(&db, "mail").unwrap().0, "2");

    // Allow everyone, block Bob: Bob's is never stored, even read again from the start.
    let db = folder("scope-block-2");
    let book = Book::open(&db).unwrap();
    book.add(&mail, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    book.allow(&mail, &Rule::new(On::All, "")).unwrap();
    book.block(&mail, &Rule::new(On::Person, BOB)).unwrap();
    let report = sync(&db, reader(), &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    let rows = observed(&db);
    assert_eq!(rows.len(), 1);
    assert_eq!(text(&rows[0], "sender_id"), MAYA);
    assert!(!everything(&db).contains("Hello from Bob"));
    assert_eq!(report.sources[0].counts.blocked, 1, "{report:?}");
}

// Sentences 7, 9, 10. Whole-file retention would also keep the refused
// messages. Test both sides of an allow-list, and an explicit block.
#[test]
fn restricted_file_imports_keep_only_the_permitted_records() {
    use ingest::{AddFile, add_file};
    use sources::files::{Format, Options};

    let path = importer_fixture("mail/plain.mbox");
    let archive_hash = sha256(&std::fs::read(&path).unwrap());
    for allow_all in [true, false] {
        let db = folder("mixed-file");
        let mail = SourceId::new("mail");
        let book = Book::open(&db).unwrap();
        let now = t("2026-12-10T12:00:00Z");
        book.add(&mail, Default::default(), now).unwrap();
        if allow_all {
            book.allow(&mail, &Rule::new(On::All, "")).unwrap();
            book.block(&mail, &Rule::new(On::Person, "ben@example.net"))
                .unwrap();
        } else {
            book.allow(&mail, &Rule::new(On::Person, "ada@example.org"))
                .unwrap();
        }
        let add = AddFile {
            path: path.clone(),
            format: Format::Mbox,
            options: Options {
                me: vec!["sam@example.com".into()],
                ..Default::default()
            },
            source: mail,
        };
        let counts = add_file(&db, &add, &NoHooks, now).unwrap().counts;
        assert!(counts.added > 0);
        assert!(counts.out_of_scope + counts.blocked > 0);
        assert!(!everything(&db).contains("Invoice for the shed roof"));
        assert!(db.blob(&archive_hash).unwrap().is_none());
        for event in observed(&db) {
            let hash = text(&event, "raw_ref").strip_prefix("blob://").unwrap();
            let bytes = db
                .blob(hash)
                .unwrap()
                .expect("a permitted record has evidence");
            assert_eq!(sha256(&bytes), hash);
            let kept: kernel::nouns::Event = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(kept.id, event.id);
            assert_eq!(text(&kept, "body_text"), text(&event, "body_text"));
        }
        let before = blobs(&db);
        assert_eq!(add_file(&db, &add, &NoHooks, now).unwrap().counts.added, 0);
        assert_eq!(blobs(&db), before);
    }
}

/// Reads each message through the work pack's mail layouts, as the app's wiring does.
struct Layouts(Notices);

impl ingest::Hooks for Layouts {
    fn open(&self, _: &store::Db, _: &Event, _: Time) -> Result<(), String> {
        Ok(())
    }

    fn settle(&self, _: &store::Db, _: Time) -> Result<(), String> {
        Ok(())
    }

    fn derive(&self, record: &Event) -> Vec<(String, Mapped)> {
        self.0.read(record)
    }
}

fn layouts() -> Layouts {
    let packs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let people = load_pack(&packs.join("people"), &[]).unwrap();
    let work = load_pack(&packs.join("work"), &[&people]).unwrap();
    Layouts(Notices::of(&pack_mappings(&work).unwrap()).unwrap())
}

const HOST: &str = "notices@code.example.invalid";

/// An invented mailbox: a code host's notice, and Ben's invoice.
fn notice_and_invoice() -> (std::path::PathBuf, String) {
    let letter = |id: &str, from: &str, body: &str| {
        format!(
            "From {from} Wed Mar 25 09:00:00 2026\nMessage-ID: <{id}@example.invalid>\n\
             Date: Wed, 25 Mar 2026 09:00:00 +0000\nFrom: {from}\nTo: {ME}\n\
             Subject: {id}\nContent-Type: text/plain; charset=utf-8\n\n{body}\n\n"
        )
    };
    let mbox = letter(
        "notice",
        HOST,
        "You asked tomas to review storage/atlas!42.",
    ) + &letter("roof", "ben@example.net", "Invoice for the shed roof");
    let path = scratch("notice-and-invoice").with_extension("mbox");
    std::fs::write(&path, &mbox).unwrap();
    (path, mbox)
}

// #131. An event read out of a message of a restricted file has its own evidence, as the
// message has: neither names the whole file, which also holds the refused messages, and
// the retention review finds nothing to clean. Where the file is kept, both name it.
#[test]
fn an_event_read_from_a_restricted_file_never_points_at_the_whole_file() {
    use ingest::retention::Inventory;
    use ingest::{AddFile, add_file};
    use sources::files::{Format, Options};

    let (path, mbox) = notice_and_invoice();
    let archive = sha256(mbox.as_bytes());

    for restricted in [true, false] {
        let db = folder("restricted-notices");
        let mail = SourceId::new("mail");
        let now = t("2026-12-10T12:00:00Z");
        let book = Book::open(&db).unwrap();
        book.add(&mail, Default::default(), now).unwrap();
        let rule = match restricted {
            true => Rule::new(On::Person, HOST),
            false => Rule::new(On::All, ""),
        };
        book.allow(&mail, &rule).unwrap();
        let add = AddFile {
            path: path.clone(),
            format: Format::Mbox,
            options: Options::default(),
            source: mail,
        };
        add_file(&db, &add, &layouts(), now).unwrap();

        let events = observed(&db);
        let review = events
            .iter()
            .find(|e| e.kind.as_str() == "work/review_waiting")
            .expect("the notice is read into its event");
        assert_eq!(events.len(), if restricted { 2 } else { 3 });
        if !restricted {
            assert_eq!(text(review, "raw_ref"), format!("blob://{archive}"));
            assert_eq!(blobs(&db), [archive.clone()], "the file is kept once");
            continue;
        }
        for event in &events {
            let hash = text(event, "raw_ref").strip_prefix("blob://").unwrap();
            assert_ne!(hash, archive, "{} names the whole file", event.kind);
            let bytes = db.blob(hash).unwrap().expect("its evidence is kept");
            let kept: Event = serde_json::from_slice(&bytes).unwrap();
            assert_eq!((&kept.id, &kept.entities), (&event.id, &event.entities));
        }
        assert!(!everything(&db).contains("Invoice for the shed roof"));
        let plan = Inventory::inspect(db.root(), |_| false).unwrap();
        assert!(plan.is_empty(), "nothing to clean:\n{}", plan.report());

        let before = blobs(&db);
        add_file(&db, &add, &layouts(), now).unwrap();
        assert_eq!(observed(&db).len(), 2, "read again, it is the same");
        assert_eq!(blobs(&db), before);
    }
}

// #131. A source's rules are narrowed after its file was read. The cleanup gives an event
// read out of a message the message's own outcome: it names no sender to be judged by.
#[test]
fn a_cleanup_after_the_rules_are_narrowed_keeps_or_erases_an_event_with_its_message() {
    use ingest::retention::Inventory;
    use ingest::{AddFile, add_file};
    use sources::files::{Format, Options};

    let (path, mbox) = notice_and_invoice();
    let archive = sha256(mbox.as_bytes());
    for (block, left) in [
        (HOST, vec!["message"]),
        ("ben@example.net", vec!["message", "work/review_waiting"]),
    ] {
        // The same people, refused by a block rule and by an allow-list without them.
        for by_list in [false, true] {
            let db = folder("narrowed-notices");
            let mail = open_source(&db, "mail");
            let now = t("2026-12-10T12:00:00Z");
            let add = AddFile {
                path: path.clone(),
                format: Format::Mbox,
                options: Options::default(),
                source: mail.clone(),
            };
            add_file(&db, &add, &layouts(), now).unwrap();
            assert_eq!(observed(&db).len(), 3);

            let book = Book::open(&db).unwrap();
            if by_list {
                let other = [HOST, "ben@example.net"].into_iter().find(|p| *p != block);
                book.remove(&mail, Effect::Allow, &Rule::new(On::All, ""))
                    .unwrap();
                book.allow(&mail, &Rule::new(On::Person, other.unwrap()))
                    .unwrap();
            } else {
                book.block(&mail, &Rule::new(On::Person, block)).unwrap();
            }
            let inspect = || Inventory::inspect(db.root(), |_| false).unwrap();
            inspect().apply(db.root(), |_| false).unwrap();

            let events: Vec<Event> = observed(&db).into_iter().filter(|e| !e.erased).collect();
            let mut kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
            kinds.sort();
            assert_eq!(kinds, left, "without {block}, by an allow-list: {by_list}");
            for event in &events {
                let hash = text(event, "raw_ref").strip_prefix("blob://").unwrap();
                let bytes = db.blob(hash).unwrap().expect("its evidence is kept");
                let kept: Event = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(kept.id, event.id);
            }
            assert!(db.blob(&archive).unwrap().is_none());
            assert!(inspect().is_empty(), "nothing is left to clean");
        }
    }
}

// #64. The old importer committed one allowed record and attached the
// entire archive before reaching the final cursor. No blocked row exists.
#[test]
fn legacy_shared_original_without_a_final_cursor_is_reviewed_before_removal() {
    use ingest::retention::Inventory;
    use kernel::api::{LogId, Row, Store};
    use sources::files::{FileSource, Format};
    use std::fs;

    let db = folder("legacy-archive");
    let mail = open_source(&db, "mail");
    Book::open(&db)
        .unwrap()
        .block(&mail, &Rule::new(On::Person, "dan@example.org"))
        .unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../server/tests/fixtures/mail/first.mbox");
    let original = fs::read(&path).unwrap();
    let inbox = db.root().join("inbox/first.mbox");
    fs::write(&inbox, &original).unwrap();
    let now = t("2026-12-10T12:00:00Z");
    let mut event = FileSource::new(mail, &path, Format::Mbox, now)
        .import()
        .unwrap()
        .events
        .remove(0);
    event.recorded_at = now;
    db.append(LogId::Observed, now, &[Row::Event(event.clone())], None)
        .unwrap();
    let hash = db.attach(&event.id, &original).unwrap();
    let snapshot = db.snapshot(now).unwrap();
    // A pre-repair copy must be inspectable without upgrading it.
    let old = store::rusqlite::Connection::open(&snapshot).unwrap();
    old.execute_batch("DROP TABLE IF EXISTS record_evidence; PRAGMA user_version=1;")
        .unwrap();
    drop(old);
    let saved = fs::read(&snapshot).unwrap();

    let eligible = |name: &str| name.ends_with(".mbox");
    let inspect = || Inventory::inspect(db.root(), eligible).unwrap();
    let plan = inspect();
    assert!(plan.report().contains(&hash));
    assert!(plan.report().contains(event.id.as_str()));
    assert_eq!(fs::read(&snapshot).unwrap(), saved);
    fs::write(&inbox, b"replacement").unwrap();
    assert!(plan.apply(db.root(), eligible).is_err());
    assert_eq!(fs::read(&inbox).unwrap(), b"replacement");
    assert_eq!(db.blob(&hash).unwrap().unwrap(), original);

    fs::write(&inbox, &original).unwrap();
    inspect().apply(db.root(), eligible).unwrap();
    assert!(!everything(&db).contains("Could you both"));
    assert_eq!(fs::read(path).unwrap(), original);
    assert!(inspect().is_empty());
    let kept = observed(&db).remove(0);
    assert_eq!(kept.id, event.id);
    let new_hash = text(&kept, "raw_ref").strip_prefix("blob://").unwrap();
    let evidence = db.blob(new_hash).unwrap().unwrap();
    assert_eq!(sha256(&evidence), new_hash);
    assert!(
        String::from_utf8(evidence.clone())
            .unwrap()
            .contains("shared folder")
    );
    let restored = store::Db::for_retention(db.root(), &snapshot, true).unwrap();
    assert_eq!(restored.schema_version().unwrap(), store::SCHEMA_VERSION);
    assert_eq!(observed(&restored), vec![kept.clone()]);
    // Recreate the state between the final database commit and unlinking
    // the files. The repair must still find the archive without a cursor.
    fs::write(&inbox, &original).unwrap();
    let retry = inspect();
    assert!(retry.report().contains(&hash), "lost archive after commit");
    retry.apply(db.root(), eligible).unwrap();
    assert!(!inbox.exists());
    assert_eq!(db.blob(new_hash).unwrap().unwrap(), evidence);
}

#[test]
#[cfg(unix)]
fn preserving_evidence_does_not_follow_a_link_to_an_external_file() {
    use kernel::api::{LogId, Row, Store};
    use std::fs;

    let db = folder("evidence-destination");
    let outside = scratch("outside");
    fs::write(&outside, "external original").unwrap();
    let now = t("2026-12-10T12:00:00Z");
    let mut event = message("mail", "m", now, MAYA, &[ME], "t", "allowed");
    event.recorded_at = now;
    db.append(LogId::Observed, now, &[Row::Event(event.clone())], None)
        .unwrap();
    let bytes = b"one record";
    let partial = db
        .root()
        .join("blobs")
        .join(format!(".{}.partial", sha256(bytes)));
    std::os::unix::fs::symlink(&outside, &partial).unwrap();
    assert!(db.attach(&event.id, bytes).is_err());
    assert_eq!(fs::read(&outside).unwrap(), b"external original");
    assert!(partial.is_symlink());
    fs::remove_file(outside).unwrap();
}

/// What you call a meeting with someone is as much yours as what you write to them. One that
/// others call is theirs, whoever else is in it.
#[test]
fn a_meeting_is_read_when_someone_allowed_calls_it_or_you_call_it_with_them() {
    let db = folder("scope-meetings");
    let team = SourceId::new("team");
    let book = Book::open(&db).unwrap();
    book.add(&team, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    book.allow(&team, &Rule::new(On::Person, MAYA)).unwrap();
    let meeting = |id: &str, organiser: &str, with: &[&str]| {
        serde_json::json!({
            "type": "event", "native_id": id, "source_ts": "2026-12-08T09:00:00Z",
            "organiser": organiser, "attendees": with, "title": id,
            "start": "2026-12-11T10:00:00Z",
        })
    };
    let records = serde_json::json!([
        meeting("hers", MAYA, &[]),
        meeting("yours", ME, &[MAYA, BOB]),
        meeting("yours with another", ME, &[BOB]),
        meeting("another's", BOB, &[ME, MAYA]),
    ]);
    let done = hand_in(&db, &page(records), &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    let outcomes: Vec<Outcome> = done.stored.iter().map(|s| s.outcome).collect();
    assert_eq!(
        outcomes,
        [
            Outcome::Added,
            Outcome::Added,
            Outcome::OutOfScope,
            Outcome::OutOfScope
        ]
    );
}
