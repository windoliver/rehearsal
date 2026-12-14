//! #136: the exceptions to a repeating event are kept. A sitting cancelled at its source
//! before it was ever held is stored as a delete that names its series and its start, and
//! nothing else; a series that is not held stores nothing for one. Every id and title is
//! invented; no source is live.

mod support;

use std::cell::RefCell;

use ingest::{NoHooks, sync};
use kernel::api::Source;
use kernel::nouns::{Event, SourceId};
use serde_json::{Value as Json, json};
use sources::live::{Config, Kind, Reader, Request, Response, Transport};
use store::Db;
use support::*;

/// One stored page of a calendar service.
struct Page(RefCell<Option<Json>>);

impl Transport for Page {
    fn send(&self, _: Request) -> Result<Response, String> {
        let page = self.0.borrow_mut().take().expect("one request");
        Ok(Response {
            status: 200,
            bytes: page.to_string().into_bytes(),
            ..Default::default()
        })
    }
}

/// Sync the invented Google calendar once, with `items` in its reply.
fn synced(db: &Db, items: Json, now: &str) {
    let id = SourceId::new("google");
    let page = Page(RefCell::new(Some(
        json!({"items": items, "nextSyncToken": now}),
    )));
    let config = Config {
        kind: Kind::Calendar,
        account: ME.into(),
        container: "box".into(),
        ..Default::default()
    };
    let reader: Box<dyn Source> = Box::new(Reader::new(config, &page, t(now)));
    sync(db, vec![(id, reader)], &NoHooks, t(now)).unwrap();
}

fn weekly(updated: &str) -> Json {
    json!({"id": "weekly", "summary": "Weekly planning", "organizer": {"email": MAYA},
           "start": {"dateTime": "2026-12-07T15:00:00Z", "timeZone": "Europe/London"},
           "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=MO"], "updated": updated})
}

fn cancelled(day: &str) -> Json {
    json!({"id": format!("weekly_{day}"), "status": "cancelled", "recurringEventId": "weekly",
           "originalStartTime": {"dateTime": format!("{day}T15:00:00Z")}})
}

/// The stored records no other version replaces.
fn current(db: &Db) -> Vec<Event> {
    let all = observed(db);
    all.iter()
        .filter(|e| !all.iter().any(|n| n.supersedes.as_ref() == Some(&e.id)))
        .cloned()
        .collect()
}

#[test]
fn a_cancelled_sitting_never_held_is_kept_once_with_no_content() {
    let db = folder("sitting-cancelled");
    open_source(&db, "google");
    synced(
        &db,
        json!([weekly("2026-12-01T09:00:00Z"), cancelled("2026-12-14")]),
        "2026-12-10T12:00:00Z",
    );
    let rows = observed(&db);
    assert_eq!(rows.len(), 2, "{rows:#?}");
    let kept = rows.iter().find(|e| e.deleted).expect("it is kept");
    assert_eq!(kept.kind.as_str(), "event");
    assert_eq!(text(kept, "series_id"), "weekly");
    assert_eq!(text(kept, "original_start"), "2026-12-14T15:00:00Z");
    assert_eq!(kept.supersedes, None);
    let names: Vec<&str> = kept.fields.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "fetched_at",
            "method",
            "original_start",
            "seen_via",
            "series_id",
            "untrusted_content",
            "version"
        ],
        "a delete carries no content"
    );

    // Read again, as after a lost sync token, nothing more is stored.
    synced(
        &db,
        json!([weekly("2026-12-01T09:00:00Z"), cancelled("2026-12-14")]),
        "2026-12-11T12:00:00Z",
    );
    assert_eq!(observed(&db).len(), 2);

    // Cancelled later, in a sync that does not send the series again.
    synced(
        &db,
        json!([cancelled("2026-12-21")]),
        "2026-12-12T12:00:00Z",
    );
    let starts: Vec<String> = observed(&db)
        .iter()
        .filter(|e| e.deleted)
        .map(|e| text(e, "original_start").to_owned())
        .collect();
    assert_eq!(starts, ["2026-12-14T15:00:00Z", "2026-12-21T15:00:00Z"]);
}

#[test]
fn a_cancelled_sitting_of_a_series_that_is_not_held_stores_nothing() {
    let db = folder("sitting-not-held");
    open_source(&db, "google");
    synced(
        &db,
        json!([
            cancelled("2026-12-14"),
            {"id": "single", "status": "cancelled"},
        ]),
        "2026-12-10T12:00:00Z",
    );
    assert!(observed(&db).is_empty(), "{:#?}", observed(&db));
}

/// An id that reads like a credential is masked in text. In `series_id` it is left as it
/// is: masked, it would name no series.
#[test]
fn a_series_id_that_reads_like_a_credential_still_names_its_series() {
    let db = folder("sitting-credential-id");
    open_source(&db, "google");
    let rename = |mut item: Json| {
        for field in ["id", "recurringEventId"] {
            if let Some(id) = item[field].as_str() {
                item[field] = json!(format!("token:{id}"));
            }
        }
        item
    };
    synced(
        &db,
        json!([
            rename(weekly("2026-12-01T09:00:00Z")),
            rename(cancelled("2026-12-14"))
        ]),
        "2026-12-10T12:00:00Z",
    );
    let rows = observed(&db);
    let gone = rows.iter().find(|e| e.deleted).expect("it is kept");
    assert_eq!(text(gone, "series_id"), "token:weekly");
}

/// A moved sitting that is then cancelled: its record is deleted, and the delete still
/// says which sitting it was.
#[test]
fn a_moved_sitting_then_cancelled_still_names_its_series_and_start() {
    let db = folder("sitting-moved-cancelled");
    open_source(&db, "google");
    let moved = json!({"id": "weekly_2026-12-14", "summary": "Weekly planning",
        "organizer": {"email": MAYA}, "recurringEventId": "weekly",
        "originalStartTime": {"dateTime": "2026-12-14T15:00:00Z"},
        "start": {"dateTime": "2026-12-15T11:00:00Z"}, "updated": "2026-12-09T09:00:00Z"});
    synced(
        &db,
        json!([weekly("2026-12-01T09:00:00Z"), moved]),
        "2026-12-10T12:00:00Z",
    );
    synced(
        &db,
        json!([cancelled("2026-12-14")]),
        "2026-12-11T12:00:00Z",
    );
    let now = current(&db);
    assert_eq!(now.len(), 2, "{now:#?}");
    let gone = now.iter().find(|e| e.deleted).unwrap();
    assert!(gone.supersedes.is_some(), "a version of the moved sitting");
    assert_eq!(text(gone, "series_id"), "weekly");
    assert_eq!(text(gone, "original_start"), "2026-12-14T15:00:00Z");
}

/// The first sitting, changed in place, has its series' organiser, start and title, so a
/// later sync takes the two for one record. Moving or cancelling that sitting then must
/// not move or delete the series.
#[test]
fn what_happens_to_a_first_sitting_changed_in_place_does_not_happen_to_its_series() {
    let first = |start: &str, updated: &str| {
        json!({"id": "weekly_2026-12-07", "summary": "Weekly planning",
            "organizer": {"email": MAYA}, "recurringEventId": "weekly",
            "originalStartTime": {"dateTime": "2026-12-07T15:00:00Z"},
            "start": {"dateTime": start}, "location": "Room 4", "updated": updated})
    };
    for (name, then) in [
        (
            "moved",
            first("2026-12-08T11:00:00Z", "2026-12-04T09:00:00Z"),
        ),
        ("cancelled", cancelled("2026-12-07")),
    ] {
        let db = folder(&format!("sitting-first-{name}"));
        open_source(&db, "google");
        synced(
            &db,
            json!([weekly("2026-12-01T09:00:00Z")]),
            "2026-12-02T12:00:00Z",
        );
        synced(
            &db,
            json!([first("2026-12-07T15:00:00Z", "2026-12-03T09:00:00Z")]),
            "2026-12-03T12:00:00Z",
        );
        synced(&db, json!([then]), "2026-12-04T12:00:00Z");
        let now = current(&db);
        let series: Vec<&Event> = now
            .iter()
            .filter(|e| e.fields.contains_key("recurrence"))
            .collect();
        assert_eq!(series.len(), 1, "{name}: the series stands: {now:#?}");
        let sitting: Vec<&Event> = now
            .iter()
            .filter(|e| e.fields.contains_key("original_start"))
            .collect();
        assert_eq!(sitting.len(), 1, "{name}: {now:#?}");
        assert_eq!(sitting[0].deleted, name == "cancelled");
    }
}
