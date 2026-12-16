//! A coding-agent session that waits on you (issue 135, sentence 3) is listed under "You
//! owe" since #274, so that it is said once: it raises no check-in, and a session check-in
//! raised before is closed. The transcripts are the invented fixtures of `sources`, read
//! by the real importer into a real data folder.

mod situation_support;
mod support;

use std::path::{Path, PathBuf};

use advisor::delivery::{CheckIn, CheckInKind, CheckInState, Config, Delivery, Silent};
use jiff::tz::TimeZone;
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, SourceId, Time};
use situation_support::*;
use sources::files::{FileSource, Format, Options};
use store::Db;
use support::t;

fn utc() -> Config {
    Config {
        zone: TimeZone::UTC,
        review: None,
        ..Config::default()
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures/sessions")
        .join(name)
}

/// A transcript read by the importer and stored as a sync at `now` would store it.
fn import(db: &Db, path: &Path, now: Time) -> Vec<Event> {
    let events = FileSource::new(SourceId::new("sessions"), path, Format::AgentSession, now)
        .with_options(Options {
            me: vec!["sam@example.com".into()],
            ..Options::default()
        })
        .import()
        .unwrap_or_else(|r| panic!("{r}"))
        .events;
    let rows: Vec<Row> = events
        .iter()
        .map(|e| {
            Row::Event(Event {
                recorded_at: now,
                ..e.clone()
            })
        })
        .filter(|r| {
            let Row::Event(e) = r else { return false };
            !stored(db, e)
        })
        .collect();
    db.append(LogId::Observed, now, &rows, None).unwrap();
    events
}

fn stored(db: &Db, e: &Event) -> bool {
    db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) > 0 FROM observed WHERE id = ?1",
            [e.id.as_str()],
            |r| r.get(0),
        )
    })
    .unwrap()
}

fn sessions(d: &Delivery<'_>) -> Vec<CheckIn> {
    d.check_ins()
        .unwrap()
        .into_iter()
        .filter(|c| c.kind == CheckInKind::Session)
        .collect()
}

#[test]
fn a_session_waiting_for_your_answer_raises_no_check_in() {
    let db = fresh("session-waits");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    // Each ends on a question: in a closing message, through Claude Code's question tool,
    // and through Codex's, asked before its turn closed.
    import(
        &db,
        &fixture("claude-code.jsonl"),
        t("2026-12-08T10:21:00Z"),
    );
    import(
        &db,
        &fixture("claude-code-question.jsonl"),
        t("2026-12-10T10:06:00Z"),
    );
    import(
        &db,
        &fixture("codex-question.jsonl"),
        t("2026-12-11T15:21:00Z"),
    );
    for now in ["2026-12-11T17:00:00Z", "2026-12-12T09:00:00Z"] {
        d.tick(&templates(), &Silent, t(now)).unwrap();
        assert!(sessions(&d).is_empty(), "at {now}: {:?}", sessions(&d));
    }
}

/// A folder that raised a session check-in before #274 still holds it, open. The next pass
/// closes it: the session is listed under "You owe" now.
#[test]
fn a_session_check_in_raised_before_is_closed_as_listed_under_you_owe() {
    let db = fresh("session-check-in-before");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let asking = import(
        &db,
        &fixture("claude-code.jsonl"),
        t("2026-12-08T10:21:00Z"),
    )
    .pop()
    .unwrap();
    let raised = CheckIn {
        id: "chk-0123456789abcdef".into(),
        key: format!("session:{}", asking.id),
        kind: CheckInKind::Session,
        text: "Claude Code session “Kite launch page” in kite is waiting for you: \
               “Should I deploy it to staging now, or wait for Maya's review?”"
            .into(),
        subject: None,
        situation: None,
        trigger: None,
        raised_by: Some(asking.id.clone()),
        raised_by_at: Some(asking.at),
        plan: None,
        fires_at: t("2026-12-08T11:21:00Z"),
        due: t("2026-12-11T11:21:00Z"),
        state: CheckInState::Open,
        compared: Vec::new(),
        question: None,
        review: None,
        choices: Vec::new(),
        meeting: None,
        answer: None,
        answered_at: None,
        answer_event: None,
        closed_at: None,
        note: None,
        made_at: t("2026-12-08T11:21:00Z"),
    };
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO delivery_checkins
                 (id, key, kind, trigger, subject, state, fires_at, due, body)
             VALUES (?1, ?2, 'session', NULL, NULL, 'open', ?3, ?4, ?5)",
            store::rusqlite::params![
                raised.id,
                raised.key,
                raised.fires_at.0,
                raised.due.0,
                serde_json::to_string(&raised).unwrap()
            ],
        )
    })
    .unwrap();
    assert_eq!(sessions(&d)[0].state, CheckInState::Open);

    d.tick(&templates(), &Silent, t("2026-12-08T12:00:00Z"))
        .unwrap();
    let all = sessions(&d);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].state, CheckInState::Closed);
    assert_eq!(all[0].note.as_deref(), Some("listed under You owe"));
}
