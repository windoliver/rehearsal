//! Review requests and failed checks become work events (issue #131), end to end through
//! the app's own routes and model: a code host's notices are read from a mailbox and from
//! an agent's hand-off by the work pack's mail layouts; a change waiting on a reviewer
//! opens "is it reviewed within two days?" from that reviewer's own record; and the
//! forecast is scored when the review lands. The host, its notices, the people and the
//! changes are invented.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::{Forecast, Resolved};
use kernel::nouns::{Entity, EntityId, Event, KindId, Value};
use kernel::questions::Distribution;
use schedule::{Clock, ManualClock};
use scoring::ledger::Ledger;
use server::wire::{self, Scored};
use server::{Running, ServerFile};
use store::Db;
use support::*;

const HOST: &str = "notices@code.example.invalid";
const MAYA: &str = "maya@example.invalid";
const REVIEWED: &str = "work/reviewed_within-v1";

fn packs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

fn entity(id: &str, kind: &str, keys: &[(&str, &str)]) -> Entity {
    Entity {
        id: EntityId::new(id),
        kind: KindId::new(kind),
        keys: keys
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        stated: BTreeMap::new(),
    }
}

/// The changes of the story: three Dan reviewed within hours, three Tomas reviewed days
/// later, and the two now waiting.
const CHANGES: [(&str, &str); 8] = [
    ("kite-11", "storage/kite!11"),
    ("kite-12", "storage/kite!12"),
    ("kite-14", "storage/kite!14"),
    ("atlas-40", "storage/atlas!40"),
    ("atlas-41", "storage/atlas!41"),
    ("atlas-44", "storage/atlas!44"),
    ("kite-16", "storage/kite!16"),
    ("atlas-42", "storage/atlas!42"),
];

/// A data folder with the people and work packs, Maya, her two reviewers known by their
/// handles on the host, and the changes, each known by its id on the host.
fn review_folder(name: &str) -> PathBuf {
    let root = folder(name);
    for pack in ["people", "work"] {
        copy_dir(&packs().join(pack), &root.join("packs").join(pack));
    }
    let db = Db::open(&root).unwrap();
    let loaded = wire::packs(&root).expect("the people and work packs load");
    let at = t("2026-10-01T09:00:00Z");
    for pack in &loaded {
        for kind in pack.schema.kinds.values() {
            db.put_kind(kind, at).unwrap();
        }
    }
    let mut entities = vec![
        entity(
            "maya",
            "people/person",
            &[("email", MAYA), ("handle", "maya")],
        ),
        entity(
            "daniel",
            "people/person",
            &[("email", "daniel@example.invalid"), ("handle", "dan")],
        ),
        entity(
            "tomas",
            "people/person",
            &[("email", "tomas@example.invalid"), ("handle", "tomas")],
        ),
    ];
    for (id, change) in CHANGES {
        entities.push(entity(id, "work/change", &[("change_id", change)]));
    }
    for e in entities {
        db.put_entity(&e, at).unwrap();
    }
    root
}

fn review_server(root: &Path, clock: &Arc<ManualClock>) -> Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Scored>(),
    ]))
}

/// One notice from the host, as a mailbox holds it.
fn mbox_notice(date: &str, n: usize, body: &str) -> String {
    format!(
        "From {HOST} Mon Nov  2 09:00:00 2026\n\
         Message-ID: <n{n}@code.example.invalid>\n\
         Date: {date}\n\
         From: Code host <{HOST}>\n\
         To: {MAYA}\n\
         Auto-Submitted: auto-generated\n\
         Subject: [storage] notice {n}\n\
         Content-Type: text/plain; charset=utf-8\n\
         \n\
         {body}\n\
         \n"
    )
}

/// Maya's mailbox as it stands, its notices each `(Date header, body)`: one file that
/// grows, imported again as the same source.
fn mailbox(dir: &Path, notices: &[(&str, &str)]) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join("maya.mbox");
    let text: String = notices
        .iter()
        .enumerate()
        .map(|(n, (date, body))| mbox_notice(date, n, body))
        .collect();
    fs::write(&path, text).unwrap();
    path
}

fn add(file: &ServerFile, path: &Path, source: &str) -> serde_json::Value {
    let (code, body) = send_json(
        file,
        "POST",
        "/add",
        &serde_json::json!({"path": path, "format": "mbox", "source": source, "me": [MAYA]}),
    );
    assert_eq!(code, 200, "{body}");
    body
}

/// One notice from the host, as an agent hands it in, marked as a machine's.
fn handed(native: &str, at: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "message", "native_id": native, "source_ts": at,
        "thread_id": native, "sender_id": HOST, "subject": "[storage] notice",
        "recipients": {"to": [MAYA], "cc": []}, "body_text": body,
        "automated": true,
    })
}

fn hand_in(file: &ServerFile, records: Vec<serde_json::Value>) -> serde_json::Value {
    let page = serde_json::json!({"source": "agent", "account_id": MAYA, "records": records});
    let (code, body) = send_json(file, "POST", "/ingest", &page);
    assert_eq!(code, 200, "{body}");
    body
}

fn ledger(db: &Db) -> Ledger {
    Ledger::read(db, kernel::nouns::Time::LATEST).unwrap()
}

fn observed(db: &Db) -> Vec<Event> {
    db.read(
        LogId::Observed,
        &Cut {
            recorded_at: kernel::nouns::Time::LATEST,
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

fn reviews(l: &Ledger) -> Vec<&Forecast> {
    l.forecasts()
        .iter()
        .filter(|f| f.question.template.as_str() == REVIEWED)
        .collect()
}

fn about<'l>(l: &'l Ledger, subject: &str) -> &'l Forecast {
    let found: Vec<_> = reviews(l)
        .into_iter()
        .filter(|f| f.question.subject.as_str() == subject)
        .collect();
    assert_eq!(found.len(), 1, "{subject}: {found:#?}");
    found[0]
}

fn p_yes(f: &Forecast) -> f64 {
    match &f.distribution {
        Distribution::Outcomes(p) => p["yes"],
        other => panic!("not named outcomes: {other:?}"),
    }
}

/// Settled with `answer`, and scored.
fn scored(l: &Ledger, f: &Forecast, answer: &str) {
    let s = l.current(&f.id).expect("it settled");
    assert_eq!(s.found, Resolved::Value(Value::Text(answer.into())));
    assert!(
        l.score_of(&s.id).is_some(),
        "{} is not scored",
        f.question.subject
    );
}

/// Maya's mail holds a month of the host's notices: Dan reviewed each of three changes
/// within hours, Tomas each of three only days later. On Monday 30 November she asks Dan
/// to review Kite !16 and Tomas to review Atlas !42. Each request opens "is it reviewed
/// within two days?", and the forecast plays the reviewer's own record: Kite's chance is
/// well above Atlas's. An agent hands in the same notice of the request to Tomas again,
/// which is the same event, and Dan's review, which settles Kite's forecast "yes" and
/// scores it, and opens nothing itself. Tomas's review reaches the mailbox three days
/// on: once it is read past the window, Atlas's forecast settles "no" and is scored.
#[test]
fn a_review_request_in_the_mail_opens_a_forecast_from_the_reviewers_record_and_the_review_settles_it()
 {
    let root = review_folder("review-notices");
    let clock = clock();
    clock.set(t("2026-11-21T09:00:00Z"));
    let running = review_server(&root, &clock);
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();

    // A month of notices, read from the mailbox.
    let mail = scratch("review-mail");
    let mut notices = vec![
        (
            "Mon, 2 Nov 2026 10:00:00 +0000",
            "You asked dan to review storage/kite!11.",
        ),
        (
            "Mon, 2 Nov 2026 10:20:00 +0000",
            "Pipeline #801 failed on storage/kite!11.",
        ),
        (
            "Mon, 2 Nov 2026 11:40:00 +0000",
            "Pipeline #802 passed on storage/kite!11.",
        ),
        (
            "Mon, 2 Nov 2026 13:00:00 +0000",
            "dan approved storage/kite!11.",
        ),
        (
            "Tue, 3 Nov 2026 09:00:00 +0000",
            "You asked tomas to review storage/atlas!40.",
        ),
        (
            "Fri, 6 Nov 2026 15:00:00 +0000",
            "tomas approved storage/atlas!40.",
        ),
        (
            "Mon, 9 Nov 2026 09:00:00 +0000",
            "You asked dan to review storage/kite!12.",
        ),
        (
            "Mon, 9 Nov 2026 10:30:00 +0000",
            "dan requested changes on storage/kite!12.",
        ),
        (
            "Tue, 10 Nov 2026 09:00:00 +0000",
            "You asked tomas to review storage/atlas!41.",
        ),
        (
            "Fri, 13 Nov 2026 09:00:00 +0000",
            "tomas approved storage/atlas!41.",
        ),
        (
            "Mon, 16 Nov 2026 14:00:00 +0000",
            "You asked dan to review storage/kite!14.",
        ),
        (
            "Mon, 16 Nov 2026 20:00:00 +0000",
            "dan approved storage/kite!14.",
        ),
        (
            "Tue, 17 Nov 2026 09:00:00 +0000",
            "You asked tomas to review storage/atlas!44.",
        ),
        (
            "Fri, 20 Nov 2026 12:00:00 +0000",
            "tomas approved storage/atlas!44.",
        ),
    ];
    let month = add(&file, &mailbox(&mail, &notices), "mail");
    assert_eq!(month["counts"]["added"], 14, "{month}");
    let events = observed(&db);
    // A machine sent every notice, which opens nothing itself (#128). The event read out
    // of it is not the machine's message, and still opens its question below.
    let mut messages = events.iter().filter(|e| e.kind.as_str() == "message");
    assert!(messages.all(|e| e.fields.get("automated") == Some(&Value::Bool(true))));
    let work = |kind: &str| -> Vec<Vec<String>> {
        let mut found: Vec<Vec<String>> = events
            .iter()
            .filter(|e| e.kind.as_str() == kind)
            .map(|e| e.entities.iter().map(|id| id.to_string()).collect())
            .collect();
        found.sort();
        found
    };
    assert_eq!(
        work("work/review_waiting"),
        vec![
            vec!["atlas-40", "tomas"],
            vec!["atlas-41", "tomas"],
            vec!["atlas-44", "tomas"],
            vec!["kite-11", "daniel"],
            vec!["kite-12", "daniel"],
            vec!["kite-14", "daniel"],
        ],
        "the change and the reviewer, known by their keys"
    );
    assert_eq!(work("work/check_failed"), vec![vec!["kite-11"]]);
    assert_eq!(work("work/check_passed"), vec![vec!["kite-11"]]);
    assert_eq!(work("work/reviewed").len(), 6);
    let failed = events
        .iter()
        .find(|e| e.kind.as_str() == "work/check_failed")
        .unwrap();
    assert_eq!(
        failed.at,
        t("2026-11-02T10:20:00Z"),
        "when the notice was sent"
    );
    assert_eq!(
        failed.fields.get("pipeline"),
        Some(&Value::Text("801".into()))
    );
    // Each request in the month opened its question, already answered: the backtest.
    let l = ledger(&db);
    assert_eq!(reviews(&l).len(), 6, "{:#?}", l.forecasts());

    // Monday 30 November: two requests.
    clock.set(t("2026-11-30T10:00:00Z"));
    notices.extend([
        (
            "Mon, 30 Nov 2026 09:00:00 +0000",
            "You asked dan to review storage/kite!16.",
        ),
        (
            "Mon, 30 Nov 2026 09:00:00 +0000",
            "You asked tomas to review storage/atlas!42.",
        ),
    ]);
    add(&file, &mailbox(&mail, &notices), "mail");
    let l = ledger(&db);
    let kite = about(&l, "kite-16").clone();
    let atlas = about(&l, "atlas-42").clone();
    assert_eq!(kite.question.opened, t("2026-11-30T09:00:00Z"));
    assert_eq!(kite.question.due, t("2026-12-02T09:00:00Z"), "two days on");
    let (on_dan, on_tomas) = (p_yes(&kite), p_yes(&atlas));
    assert!(
        on_dan > 0.75 && on_tomas < 0.5,
        "p(reviewed in two days): Dan {on_dan}, Tomas {on_tomas}"
    );

    // An agent hands in the request to Tomas again, and Dan's review, from a hand-off
    // source that reads the host's notices only.
    for change in [
        serde_json::json!({"action": "add", "source": "agent"}),
        serde_json::json!({"action": "allow", "source": "agent", "on": "person", "value": HOST}),
    ] {
        let (code, body) = send_json(&file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{change} → {body}");
    }
    clock.set(t("2026-11-30T13:00:00Z"));
    let page = hand_in(
        &file,
        vec![
            handed(
                "h-1",
                "2026-11-30T09:00:00Z",
                "You asked tomas to review storage/atlas!42.",
            ),
            handed(
                "h-2",
                "2026-11-30T12:00:00Z",
                "dan approved storage/kite!16.",
            ),
        ],
    );
    assert_eq!(
        (&page["stored"][0]["outcome"], &page["stored"][1]["outcome"]),
        (&"linked".into(), &"added".into()),
        "the request is the one read from the mailbox: {page}"
    );
    let l = ledger(&db);
    scored(&l, &kite, "yes");
    assert!(l.current(&atlas.id).is_none(), "Atlas is still open");
    assert_eq!(
        reviews(&l).len(),
        8,
        "the same request opens nothing again, and a review opens nothing: {:#?}",
        reviews(&l)
    );
    let events = observed(&db);
    let waiting_on_atlas = events
        .iter()
        .filter(|e| {
            e.kind.as_str() == "work/review_waiting" && e.touches(&EntityId::new("atlas-42"))
        })
        .count();
    assert_eq!(waiting_on_atlas, 1, "one event, by two routes");

    // Thursday: Tomas reviews, a day after the window closed. Once the mailbox is read
    // past the due time, the silence inside the window counts.
    clock.set(t("2026-12-03T09:00:00Z"));
    notices.push((
        "Thu, 3 Dec 2026 08:00:00 +0000",
        "tomas approved storage/atlas!42.",
    ));
    add(&file, &mailbox(&mail, &notices), "mail");
    let l = ledger(&db);
    scored(&l, &atlas, "no");
    running.stop();
}

/// A self-hosted GitLab's mail about a merge request, with GitLab's own headers and
/// words. The server, the people and the project are invented.
fn gitlab(n: usize, date: &str, number: u32, reason: Option<&str>, says: &str) -> String {
    let url = format!("https://git.corp.example.invalid/cold/atlas/-/merge_requests/{number}");
    let reason = reason
        .map(|r| format!("X-GitLab-NotificationReason: {r}\n"))
        .unwrap_or_default();
    format!(
        "From builds@corp.example.invalid Mon Nov 30 09:00:00 2026\n\
         Message-ID: <g{n}@git.corp.example.invalid>\n\
         Date: {date}\n\
         From: Ana Ruiz <builds@corp.example.invalid>\n\
         To: {MAYA}\n\
         {reason}X-GitLab-Project: atlas\n\
         Subject: atlas | Retry window (!{number})\n\
         Content-Type: text/plain; charset=utf-8\n\
         \n\
         {says}\n\
         \n\
         Merge request URL: {url}\n\
         \n"
    )
}

/// Issue #233, sentences 2 to 4: a notice about a change the app does not hold drafts
/// that change, with the notice behind it, and raises nothing. Once you add it, the
/// notice already stored raises the review situation, and a later one, read against the
/// change you added, closes it. One you ignored is not drafted again.
#[test]
fn a_notice_about_an_unknown_change_drafts_it_and_once_added_the_stored_notice_counts() {
    let root = review_folder("unknown-change");
    let clock = clock();
    clock.set(t("2026-12-02T10:00:00Z"));
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Scored>(),
        server::intake_routes::routes(server::context_items::ContextItems::Absent),
        server::map_routes::routes(),
        server::situations::routes::<ingest::Unwired>(),
    ]));
    let file = running.info().clone();
    let dir = scratch("unknown-change-mail");
    let path = dir.join("gitlab.mbox");
    let asked = Some("review_requested");
    let day = "Mon, 30 Nov 2026 09:00:00 +0000";
    let mut mail = vec![
        gitlab(1, day, 42, asked, "Maya Lund was added as a reviewer."),
        gitlab(2, day, 43, asked, "Maya Lund was added as a reviewer."),
        // Not a notice: it shows the mailbox was read past the request's day.
        gitlab(
            9,
            "Wed, 2 Dec 2026 09:30:00 +0000",
            44,
            None,
            "Ana Ruiz commented: one more look?",
        ),
    ];
    let import = |mail: &[String]| {
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, mail.concat()).unwrap();
        add(&file, &path, "mail");
    };
    let pass = || {
        let db = Db::open(&root).unwrap();
        let job = server::situations::jobs().jobs.remove(0);
        (job.run)(&schedule::JobContext::new(&db, clock.now())).unwrap();
        let (code, body) = get(&file, "/situations");
        assert_eq!(code, 200, "{body}");
        let all: serde_json::Value = serde_json::from_str(&body).unwrap();
        all["situations"].as_array().unwrap().clone()
    };
    let found = || {
        let (code, body) = get(&file, "/view/world");
        assert_eq!(code, 200, "{body}");
        let world: serde_json::Value = serde_json::from_str(&body).unwrap();
        let items = world["panels"]["found"]["data"]["items"].clone();
        items
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["kind"] == "work/change")
            .cloned()
            .collect::<Vec<_>>()
    };
    let act = |body: serde_json::Value| {
        let (code, v) = send_json(&file, "POST", "/intake", &body);
        assert_eq!(code, 200, "{body} {v}");
        v
    };
    import(&mail);
    assert!(pass().is_empty(), "no change is known yet");

    // Each change is drafted, and the notice is what stands behind it.
    let drafts = found();
    let names: Vec<&str> = drafts.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["cold/atlas!42", "cold/atlas!43"], "{drafts:?}");
    let detail = "1 notice, the latest: review asked";
    assert_eq!(drafts[0]["detail"], detail);
    assert_eq!(drafts[0]["sources"], serde_json::json!(["mail"]));
    let id = |n: usize| drafts[n]["id"].as_str().unwrap();
    let (code, behind) = get(&file, &format!("/view/world/lead/{}/records", id(0)));
    assert_eq!(code, 200, "{behind}");
    let behind: serde_json::Value = serde_json::from_str(&behind).unwrap();
    assert_eq!(behind["total"], 1, "{behind}");
    assert_eq!(behind["items"][0]["title"], "atlas | Retry window (!42)");

    // You add one and ignore the other.
    let entity = act(serde_json::json!({"action": "confirm", "id": id(0)}))["entity"].clone();
    act(serde_json::json!({"action": "ignore", "id": id(1)}));
    let db = Db::open(&root).unwrap();
    let keys: String = db
        .read_sql(|c| {
            c.query_row(
                "SELECT keys FROM entities WHERE id = ?1",
                [entity.as_str().unwrap()],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(keys, r#"{"change_id":"cold/atlas!42"}"#);
    let raised = pass();
    assert_eq!(raised.len(), 1, "{raised:?}");
    let situation = &raised[0]["situation"];
    assert_eq!(situation["trigger"], "work/review_overdue-v1", "{raised:?}");
    assert_eq!(situation["subject"], entity, "{raised:?}");

    // A review read later is about the same change, so the situation closes; a second
    // notice about the one you ignored does not bring it back.
    clock.set(t("2026-12-02T12:00:00Z"));
    let later = "Wed, 2 Dec 2026 11:00:00 +0000";
    mail.push(gitlab(
        3,
        later,
        42,
        None,
        "Merge request !42 was approved by Maya Lund",
    ));
    mail.push(gitlab(
        4,
        later,
        43,
        asked,
        "Ana Ruiz requested a new review on it",
    ));
    import(&mail);
    assert!(found().is_empty(), "{:?}", found());
    assert!(pass().is_empty(), "the review closed it");
    let id = situation["id"].as_str().unwrap();
    let (_, card) = get(&file, &format!("/situations/{id}"));
    let card: serde_json::Value = serde_json::from_str(&card).unwrap();
    assert_eq!(card["situation"]["state"], "closed_by_itself", "{card}");
    running.stop();
}
