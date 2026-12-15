//! A coding-agent session that waits on you (issue 135, sentence 3). A session whose last
//! turn asks you to decide or approve, and has waited past the window, raises one
//! check-in that quotes the question and names the session. A question you answered in
//! the session raises none, and your answer closes an open one. The transcripts are the
//! invented fixtures of `sources`, read by the real importer into a real data folder.

mod situation_support;
mod support;

use std::path::{Path, PathBuf};

use advisor::delivery::{
    CheckIn, CheckInKind, CheckInState, Config, Delivery, SESSION_WAITS, Silent,
};
use jiff::tz::TimeZone;
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, SourceId, Time, Value};
use situation_support::*;
use sources::files::{FileSource, Format, Options};
use store::Db;
use support::{scratch, t};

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

fn body(e: &Event) -> &str {
    e.fields.get("body_text").and_then(Value::as_text).unwrap()
}

#[test]
fn a_session_that_asks_and_waits_past_the_window_raises_one_check_in_quoting_the_question() {
    let db = fresh("session-waits");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let claude = import(
        &db,
        &fixture("claude-code.jsonl"),
        t("2026-12-08T10:21:00Z"),
    );
    let asking = claude.last().unwrap();
    assert!(body(asking).ends_with("wait for Maya's review?"));

    // Inside the window: nothing yet.
    let inside = asking.at.plus(SESSION_WAITS).plus(kernel::nouns::Span(-60));
    d.tick(&templates(), &Silent, inside).unwrap();
    assert!(sessions(&d).is_empty(), "{:?}", sessions(&d));

    // Past it: one check-in, for the question the session ends on.
    let past = asking.at.plus(SESSION_WAITS).plus(kernel::nouns::Span(60));
    d.tick(&templates(), &Silent, past).unwrap();
    let raised = sessions(&d);
    assert_eq!(raised.len(), 1, "{raised:?}");
    let c = &raised[0];
    assert_eq!(c.state, CheckInState::Open);
    assert!(
        c.text
            .contains("“Should I deploy it to staging now, or wait for Maya's review?”"),
        "it quotes the question: {}",
        c.text
    );
    assert!(
        c.text.contains("Claude Code session “Kite launch page”"),
        "it names the session: {}",
        c.text
    );
    assert!(c.text.contains("kite"), "and its project: {}", c.text);
    assert_eq!(c.raised_by.as_ref(), Some(&asking.id));
    assert!(c.question.is_none(), "you answer in the session, not here");

    // Another tick raises no second one.
    d.tick(&templates(), &Silent, past.plus(kernel::nouns::Span(3_600)))
        .unwrap();
    assert_eq!(sessions(&d).len(), 1);

    // The Codex session asked once, and you answered in the session: nothing from it.
    import(&db, &fixture("codex.jsonl"), t("2026-12-09T16:36:00Z"));
    d.tick(&templates(), &Silent, t("2026-12-09T20:00:00Z"))
        .unwrap();
    assert_eq!(sessions(&d).len(), 1, "{:?}", sessions(&d));

    // You answer in the Claude Code session: its check-in closes by itself.
    let dir = scratch("session-answered");
    std::fs::create_dir_all(&dir).unwrap();
    let mut more = std::fs::read_to_string(fixture("claude-code.jsonl")).unwrap();
    more.push_str(
        &serde_json::json!({
            "type": "user", "uuid": "u11", "timestamp": "2026-12-09T21:00:00.000Z",
            "sessionId": "5f0c1d2e-0000-4000-8000-00000000c1a0",
            "cwd": "/home/sam/projects/kite", "isSidechain": false,
            "origin": {"kind": "human"},
            "message": {"role": "user", "content": "Wait for Maya's review."}
        })
        .to_string(),
    );
    more.push('\n');
    let path = dir.join("answered.jsonl");
    std::fs::write(&path, more).unwrap();
    import(&db, &path, t("2026-12-09T21:01:00Z"));
    d.tick(&templates(), &Silent, t("2026-12-09T21:05:00Z"))
        .unwrap();
    let c = &sessions(&d)[0];
    assert_eq!(c.state, CheckInState::Closed);
    assert_eq!(c.note.as_deref(), Some("closed by itself"));
}

#[test]
fn a_session_whose_last_turn_asks_nothing_raises_no_check_in() {
    let db = fresh("session-done");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    import(&db, &fixture("codex.jsonl"), t("2026-12-09T16:36:00Z"));
    d.tick(&templates(), &Silent, t("2026-12-12T09:00:00Z"))
        .unwrap();
    assert!(sessions(&d).is_empty(), "{:?}", sessions(&d));
}

/// Issue #236, sentences 1, 2 and 4: a question asked through the agent's question tool
/// raises the same check-in, quoting it, though the turn is not over; your answer in the
/// session closes it.
#[test]
fn a_question_asked_through_the_agents_tool_raises_the_check_in_and_your_answer_closes_it() {
    let db = fresh("session-tool-question");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let path = fixture("claude-code-question.jsonl");
    let asking = import(&db, &path, t("2026-12-10T10:06:00Z")).pop().unwrap();
    let waits = asking.at.plus(SESSION_WAITS);
    d.tick(&templates(), &Silent, waits.plus(kernel::nouns::Span(-60)))
        .unwrap();
    assert!(sessions(&d).is_empty(), "{:?}", sessions(&d));
    d.tick(&templates(), &Silent, waits.plus(kernel::nouns::Span(60)))
        .unwrap();
    let raised = sessions(&d);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert!(
        raised[0]
            .text
            .contains("“Where should sign-ups go? Pick a colour for the button”"),
        "{}",
        raised[0].text
    );
    assert_eq!(raised[0].raised_by.as_ref(), Some(&asking.id));

    let dir = scratch("session-tool-answered");
    std::fs::create_dir_all(&dir).unwrap();
    let mut more = std::fs::read_to_string(&path).unwrap();
    more.push_str(
        &serde_json::json!({
            "type": "user", "uuid": "u9", "timestamp": "2026-12-10T12:00:00.000Z",
            "sessionId": "5f0c1d2e-0000-4000-8000-00000000c1a5",
            "cwd": "/home/sam/projects/kite", "isSidechain": false,
            "message": {"role": "user", "content": [
                {"tool_use_id": "toolu_q2", "type": "tool_result", "content": "answered"}
            ]},
            "toolUseResult": {"answers": {"Where should sign-ups go?": "The mail list"}}
        })
        .to_string(),
    );
    more.push('\n');
    let answered = dir.join("answered.jsonl");
    std::fs::write(&answered, more).unwrap();
    import(&db, &answered, t("2026-12-10T12:01:00Z"));
    d.tick(&templates(), &Silent, t("2026-12-10T12:05:00Z"))
        .unwrap();
    let c = &sessions(&d)[0];
    assert_eq!(c.state, CheckInState::Closed);
    assert_eq!(c.note.as_deref(), Some("closed by itself"));

    // Codex goes on working after it asks: its turn closed, and the question still waits.
    import(
        &db,
        &fixture("codex-question.jsonl"),
        t("2026-12-11T15:21:00Z"),
    );
    d.tick(&templates(), &Silent, t("2026-12-11T17:00:00Z"))
        .unwrap();
    let open: Vec<String> = sessions(&d)
        .into_iter()
        .filter(|c| c.state == CheckInState::Open)
        .map(|c| c.text)
        .collect();
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(
        open[0].contains("“Who pays the return postage?”"),
        "{open:?}"
    );
}
/// Issue #236, sentence 4: an agent that asks and goes on working closes its turn with the
/// question still open. It is one question, so it has one check-in, raised from the record
/// that asked it, and your answer closes that.
#[test]
fn a_turn_that_closes_after_its_check_in_was_raised_does_not_raise_it_again() {
    let db = fresh("session-closes-late");
    let world = world();
    let d = Delivery::new(&db, &world, utc()).unwrap();
    let dir = scratch("session-closes-late-log");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rollout.jsonl");
    let whole = std::fs::read_to_string(fixture("codex-question.jsonl")).unwrap();
    let (asking, closing) = whole.trim_end().rsplit_once('\n').unwrap();

    // Asked at 15:08. At 16:10 the agent is still at work.
    std::fs::write(&path, format!("{asking}\n")).unwrap();
    let question = import(&db, &path, t("2026-12-11T15:30:00Z")).pop().unwrap();
    assert_eq!(body(&question), "Who pays the return postage?");
    d.tick(&templates(), &Silent, t("2026-12-11T16:10:00Z"))
        .unwrap();
    let raised = sessions(&d);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].raised_by.as_ref(), Some(&question.id));

    // Its turn closes at 17:20, and nothing comes in for another hour.
    let closing = closing.replace("T15:20:00.000Z", "T17:20:00.000Z");
    let log = format!("{asking}\n{closing}\n");
    std::fs::write(&path, &log).unwrap();
    import(&db, &path, t("2026-12-11T17:21:00Z"));
    for now in ["2026-12-11T17:25:00Z", "2026-12-11T18:30:00Z"] {
        d.tick(&templates(), &Silent, t(now)).unwrap();
        let all = sessions(&d);
        assert_eq!(all.len(), 1, "at {now}: {all:?}");
        assert_eq!(all[0].state, CheckInState::Open, "at {now}");
    }

    // You answer it.
    let answer = serde_json::json!({
        "timestamp": "2026-12-11T19:00:00.000Z", "type": "event_msg",
        "payload": {"type": "item_completed", "turn_id": "t3", "item": {
            "type": "UserMessage", "id": "item-u9",
            "content": [{"type": "text", "text": "They do."}]
        }}
    });
    std::fs::write(&path, format!("{log}{answer}\n")).unwrap();
    import(&db, &path, t("2026-12-11T19:01:00Z"));
    d.tick(&templates(), &Silent, t("2026-12-11T19:05:00Z"))
        .unwrap();
    let all = sessions(&d);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].note.as_deref(), Some("closed by itself"));
}
