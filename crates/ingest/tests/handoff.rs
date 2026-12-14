//! Hand-off (sentences 9, 11 and 12; done when 5): pages an agent read through its own
//! connectors come in and the ids stored go back; attachments are read by type (PDF,
//! calendar, CSV and OFX on; images off); a work source stores nothing until enabled; a
//! sensitive source is never read by hand-off.

mod support;

use base64::Engine;
use ingest::{NoHooks, Outcome, hand_in, sync};
use kernel::api::Source;
use kernel::nouns::SourceId;
use privacy::{Book, Marks};
use support::*;

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn page(source: &str, records: serde_json::Value) -> ingest::handoff::Page {
    serde_json::from_value(serde_json::json!({
        "source": source, "account_id": ME, "records": records,
    }))
    .unwrap()
}

fn m(native: &str, at: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "message", "native_id": native, "source_ts": at, "thread_id": "t",
        "sender_id": MAYA, "recipients": {"to": [ME], "cc": []}, "body_text": body,
    })
}

#[test]
fn a_page_returns_the_ids_it_stored_and_sending_it_again_stores_nothing_new() {
    let db = folder("handoff-ids");
    open_source(&db, "chat");
    let p = page(
        "chat",
        serde_json::json!([
            m("1", "2026-12-08T09:00:00Z", "First."),
            m("2", "2026-12-08T09:01:00Z", "Second."),
        ]),
    );
    let first = hand_in(&db, &p, &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    let ids: Vec<_> = first.stored.iter().map(|s| s.id.clone().unwrap()).collect();
    assert_eq!(first.stored[0].native_id, "1");
    let rows = observed(&db);
    assert_eq!(rows.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), ids);
    assert_eq!(text(&rows[0], "method"), "agent");

    let again = hand_in(&db, &p, &NoHooks, t("2026-12-10T13:00:00Z")).unwrap();
    let same: Vec<_> = again.stored.iter().map(|s| s.id.clone().unwrap()).collect();
    assert_eq!(same, ids, "the same ids, so the agent resends nothing");
    assert!(again.stored.iter().all(|s| s.outcome == Outcome::Unchanged));
    assert_eq!(observed(&db).len(), 2);
}

#[test]
fn a_malformed_page_is_refused_whole_and_stores_nothing() {
    let db = folder("handoff-bad");
    open_source(&db, "chat");
    let bad = page(
        "chat",
        serde_json::json!([
            m("1", "2026-12-08T09:00:00Z", "Fine."),
            m("2", "8 Dec 2026", "Not a time."),
        ]),
    );
    let refused = hand_in(&db, &bad, &NoHooks, t("2026-12-10T12:00:00Z"));
    let why = refused.unwrap_err().to_string();
    assert!(why.contains("record 2"), "{why}");
    assert!(observed(&db).is_empty());
}

#[test]
fn attachments_are_read_by_type_and_images_are_neither_read_nor_kept() {
    let db = folder("handoff-attachments");
    open_source(&db, "mail");
    let pdf = std::fs::read(importer_fixture("docs/note.pdf")).unwrap();
    let ics = std::fs::read(importer_fixture("calendar/calendar.ics")).unwrap();
    let ofx = std::fs::read(importer_fixture("money/statement.ofx")).unwrap();
    let csv = b"week,status\n50,on track\n".to_vec();
    let png = b"\x89PNG\r\n\x1a\nan invented picture".to_vec();
    let mut record = m("m-1", "2026-12-08T09:00:00Z", "Five files attached.");
    record["attachments"] = serde_json::json!([
        {"name": "note.pdf", "media_type": "application/pdf", "data": b64(&pdf)},
        {"name": "invite.ics", "media_type": "text/calendar", "data": b64(&ics)},
        {"name": "statement.ofx", "media_type": "application/x-ofx", "data": b64(&ofx)},
        {"name": "status.csv", "media_type": "text/csv", "data": b64(&csv)},
        {"name": "photo.png", "media_type": "image/png", "data": b64(&png)},
    ]);
    hand_in(
        &db,
        &page("mail", serde_json::json!([record])),
        &NoHooks,
        t("2026-12-10T12:00:00Z"),
    )
    .unwrap();

    let rows = observed(&db);
    let parent = rows
        .iter()
        .find(|e| text(e, "body_text") == "Five files attached.")
        .unwrap();
    let listed: Vec<serde_json::Value> = serde_json::from_str(text(parent, "attachments")).unwrap();
    let read: Vec<(&str, bool)> = listed
        .iter()
        .map(|a| (a["name"].as_str().unwrap(), a["read"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        read,
        [
            ("note.pdf", true),
            ("invite.ics", true),
            ("statement.ofx", true),
            ("status.csv", true),
            ("photo.png", false)
        ]
    );
    assert!(listed[4]["why"].as_str().unwrap().contains("image"));

    let kinds = |kind: &str| rows.iter().filter(|e| e.kind.as_str() == kind).count();
    assert_eq!(kinds("document"), 2, "the PDF and the CSV");
    assert!(kinds("event") >= 1, "the calendar's events");
    assert!(kinds("transaction") >= 1, "the statement's transactions");
    assert!(
        rows.iter()
            .any(|e| text(e, "body_text").contains("50,on track"))
    );
    // Each file read is kept by its hash; the picture is not.
    for bytes in [&pdf, &ics, &ofx, &csv] {
        assert!(db.blob(&sha256(bytes)).unwrap().is_some());
    }
    assert!(db.blob(&sha256(&png)).unwrap().is_none());
    assert!(!everything(&db).contains("an invented picture"));
}

#[test]
fn a_work_source_stores_nothing_until_enabled_and_a_sensitive_one_never_by_hand_off() {
    let db = folder("handoff-marks");
    let book = Book::open(&db).unwrap();
    let work = SourceId::new("work-chat");
    book.add(
        &work,
        Marks {
            work: true,
            sensitive: false,
        },
        t("2026-12-01T00:00:00Z"),
    )
    .unwrap();
    book.allow(&work, &privacy::Rule::new(privacy::On::All, ""))
        .unwrap();
    let p = page(
        "work-chat",
        serde_json::json!([m("1", "2026-12-08T09:00:00Z", "Standup notes.")]),
    );
    let off = hand_in(&db, &p, &NoHooks, t("2026-12-10T12:00:00Z"));
    assert!(off.unwrap_err().to_string().contains("enable"));
    // Read by the app itself: nothing either.
    let events = vec![message(
        "work-chat",
        "9",
        t("2026-12-08T09:00:00Z"),
        MAYA,
        &[ME],
        "t",
        "Standup notes.",
    )];
    let readers: Vec<(SourceId, Box<dyn Source>)> =
        vec![(work.clone(), Box::new(Stub::new(&work, events, 10)))];
    let report = sync(&db, readers, &NoHooks, t("2026-12-10T12:30:00Z")).unwrap();
    assert_eq!(report.off, vec![work.clone()], "{report:?}");
    assert!(observed(&db).is_empty());
    assert!(!everything(&db).contains("Standup notes"));

    book.enable(&work, true).unwrap();
    let on = hand_in(&db, &p, &NoHooks, t("2026-12-10T13:00:00Z")).unwrap();
    assert_eq!(on.stored[0].outcome, Outcome::Added);

    let health = SourceId::new("health");
    book.add(
        &health,
        Marks {
            work: false,
            sensitive: true,
        },
        t("2026-12-01T00:00:00Z"),
    )
    .unwrap();
    book.allow(&health, &privacy::Rule::new(privacy::On::All, ""))
        .unwrap();
    let p = page(
        "health",
        serde_json::json!([m("1", "2026-12-08T09:00:00Z", "Lab results.")]),
    );
    let refused = hand_in(&db, &p, &NoHooks, t("2026-12-10T14:00:00Z"));
    assert!(refused.unwrap_err().to_string().contains("sensitive"));
    assert!(!everything(&db).contains("Lab results"));
}

/// Issue #128, sentence 1: the hand-off accepts the agent's mark, and the server marks a
/// no-reply sender whatever the agent says. A person's message is not marked.
#[test]
fn a_message_is_marked_automated_by_the_agent_or_by_its_sender_address() {
    let db = folder("handoff-automated");
    open_source(&db, "mail");
    let mut notice = m("1", "2026-12-08T09:00:00Z", "Pipeline 41 passed.");
    notice["sender_id"] = "builds@code.test".into();
    notice["automated"] = true.into();
    let mut no_reply = m("2", "2026-12-08T09:01:00Z", "Your password expires soon.");
    no_reply["sender_id"] = "noreply@it.example.org".into();
    no_reply["automated"] = false.into();
    let person = m("3", "2026-12-08T09:02:00Z", "Lunch on Friday?");
    hand_in(
        &db,
        &page("mail", serde_json::json!([notice, no_reply, person])),
        &NoHooks,
        t("2026-12-10T12:00:00Z"),
    )
    .unwrap();
    let marks: Vec<(String, Option<kernel::nouns::Value>, String)> = observed(&db)
        .iter()
        .map(|e| {
            (
                text(e, "body_text").to_owned(),
                e.fields.get("automated").cloned(),
                text(e, "automated_by").to_owned(),
            )
        })
        .collect();
    let yes = Some(kernel::nouns::Value::Bool(true));
    assert_eq!(
        marks,
        [
            (
                "Pipeline 41 passed.".to_owned(),
                yes.clone(),
                "marked by the agent".to_owned()
            ),
            (
                "Your password expires soon.".to_owned(),
                yes,
                "no-reply address".to_owned()
            ),
            ("Lunch on Friday?".to_owned(), None, String::new()),
        ]
    );

    let mut bad = m("4", "2026-12-08T09:03:00Z", "Unclear.");
    bad["automated"] = "yes".into();
    let why = hand_in(
        &db,
        &page("mail", serde_json::json!([bad])),
        &NoHooks,
        t("2026-12-10T12:00:00Z"),
    )
    .unwrap_err()
    .to_string();
    assert!(why.contains("`automated` is not true or false"), "{why}");
}
