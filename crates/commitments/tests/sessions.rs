//! A decision you gave in a coding-agent session can close an item you owed (issue 135,
//! sentence 4). Your answer to a question the session asked is read for the items you owe,
//! by the judge against the kept rubric; nothing else said in a session is. Session
//! records are not read for promises: they are a work stream, not messages between
//! people. The transcripts are the invented fixtures of `sources`, read by the real
//! importer.

mod support;

use std::cell::Cell;
use std::path::{Path, PathBuf};

use commitments::extract::{Extraction, Extractor, Failed, Listed, NoPeople};
use commitments::records::{Record, Texts};
use commitments::{Commitments, Found, Reader, State, kept};
use judge::Judge;
use kernel::nouns::{Event, SourceId, Time, Value};
use sources::files::{FileSource, Format, Options};
use support::*;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures/sessions")
        .join(name)
}

/// The Claude Code session, read by the importer and stored at `now`.
fn session(c: &Commitments<'_>, now: Time) -> Vec<Event> {
    let events = FileSource::new(
        SourceId::new("sessions"),
        fixture("claude-code.jsonl"),
        Format::AgentSession,
        now,
    )
    .with_options(Options {
        me: vec![YOU.into()],
        ..Options::default()
    })
    .import()
    .unwrap_or_else(|r| panic!("{r}"))
    .events;
    for e in &events {
        put(c.db(), e, now);
    }
    events
}

/// Your promise to Maya, in mail, on Monday 7 December: to decide by Friday.
fn promised(c: &Commitments<'_>) -> String {
    let at = t("2026-12-07T09:00:00Z");
    let found: Found = promise(
        "I'll decide how we store signups by Friday.",
        "decide how signups are stored",
        "author",
        "recipient",
        Some("2026-12-11"),
        0.9,
    );
    let e = message("m1", at, MAIL, YOU, &[MAYA], "launch", &found.sentence);
    put(c.db(), &e, at);
    let record = record_of(c.db(), &e.id);
    c.apply(
        &record,
        &Extraction {
            found: vec![found],
            label: String::new(),
        },
        &NoPeople,
        at,
    )
    .unwrap()
    .items
    .remove(0)
}

#[test]
fn your_decision_in_a_session_closes_an_item_you_owed() {
    let folder = Folder::graduated("session-decision");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let c = folder.commitments();
    let id = promised(&c);
    let events = session(&c, t("2026-12-08T10:21:00Z"));
    let decisions: Vec<&Event> = events
        .iter()
        .filter(|e| e.fields.get("decision") == Some(&Value::Bool(true)))
        .collect();
    let [decided] = decisions[..] else {
        panic!("the session holds one decision: {decisions:?}")
    };
    assert_eq!(
        decided.fields.get("body_text"),
        Some(&Value::Text("Use the mail list.".into())),
        "your answer to the question the session asked"
    );
    model.judges(decided.id.as_str(), "done");

    let read = c.read(Some(reader), t("2026-12-08T12:00:00Z")).unwrap();
    assert_eq!(
        (read.by_rule, read.by_judge, read.done),
        (0, 1, 1),
        "{read:?}"
    );
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!((item.state, item.kept), (State::Done, Some(true)));
    assert_eq!(
        model.judge_calls(),
        1,
        "only the decision is read: not your other prompts, not the agent's messages"
    );
}

#[test]
fn a_decision_never_closes_a_promise_only_to_write_back() {
    let folder = Folder::graduated("session-reply");
    let c = folder.commitments();
    let at = t("2026-12-07T09:00:00Z");
    let found = Found {
        kind: commitments::extract::FoundKind::Reply,
        ..promise(
            "I'll get back to you on the signups.",
            "get back to Maya",
            "author",
            "recipient",
            Some("2026-12-11"),
            0.9,
        )
    };
    let e = message("m1", at, MAIL, YOU, &[MAYA], "launch", &found.sentence);
    put(c.db(), &e, at);
    let id = c
        .apply(
            &record_of(c.db(), &e.id),
            &Extraction {
                found: vec![found],
                label: String::new(),
            },
            &NoPeople,
            at,
        )
        .unwrap()
        .items
        .remove(0);
    session(&c, t("2026-12-08T10:21:00Z"));
    let read = c.read(None, t("2026-12-08T12:00:00Z")).unwrap();
    assert_eq!(
        read.by_rule, 0,
        "writing to an agent is not writing back to Maya"
    );
    assert_eq!(c.item(&id).unwrap().unwrap().state, State::Open);
}

/// Counts the records it is asked about, and finds nothing.
#[derive(Default)]
struct Counting(Cell<usize>);

impl Extractor for Counting {
    fn extract(&self, _: &Record, _: &[Listed]) -> Result<Extraction, Failed> {
        self.0.set(self.0.get() + 1);
        Ok(Extraction {
            found: Vec::new(),
            label: String::new(),
        })
    }
}

#[test]
fn session_records_are_not_read_for_promises() {
    let folder = Folder::new("session-extract");
    let c = folder.commitments();
    let events = session(&c, t("2026-12-08T10:21:00Z"));
    let mail = message(
        "m1",
        t("2026-12-08T11:00:00Z"),
        MAIL,
        MAYA,
        &[YOU],
        "launch",
        "Can you send the signup numbers?",
    );
    put(c.db(), &mail, t("2026-12-08T11:00:00Z"));
    let extractor = Counting::default();
    c.extract(&extractor, &NoPeople, t("2026-12-08T12:00:00Z"))
        .unwrap();
    assert_eq!(
        extractor.0.get(),
        1,
        "only Maya's message, not the {} session records",
        events.len()
    );
}

// ---------------------------------------------------------------------------
// Issue #274, sentence 2: a session waiting for your answer is listed under "You owe"

fn utc() -> scoring::calendar::WorkingHours {
    scoring::calendar::WorkingHours::office(jiff::tz::TimeZone::UTC)
}

/// A transcript read by the importer and stored at `now`, but for the records already
/// stored: a later read of the same log hands over the earlier records again.
fn read_again(c: &Commitments<'_>, path: &Path, now: Time) {
    let events = FileSource::new(SourceId::new("sessions"), path, Format::AgentSession, now)
        .with_options(Options {
            me: vec![YOU.into()],
            ..Options::default()
        })
        .import()
        .unwrap_or_else(|r| panic!("{r}"))
        .events;
    for e in &events {
        let held: bool = c
            .db()
            .read_sql(|q| {
                q.query_row(
                    "SELECT count(*) > 0 FROM observed WHERE id = ?1",
                    [e.id.as_str()],
                    |r| r.get(0),
                )
            })
            .unwrap();
        if !held {
            put(c.db(), e, now);
        }
    }
}

#[test]
fn a_session_that_ends_on_its_question_is_listed_until_you_answer_it() {
    let folder = Folder::new("session-waiting");
    let c = folder.commitments();
    session(&c, t("2026-12-08T10:21:00Z"));
    // The Codex session asked once, and you answered: it waits on nothing.
    read_again(&c, &fixture("codex.jsonl"), t("2026-12-09T16:36:00Z"));

    let lists = c.lists(&utc(), t("2026-12-09T17:00:00Z")).unwrap();
    let [waiting] = &lists.waiting_sessions[..] else {
        panic!("one session waits: {:?}", lists.waiting_sessions)
    };
    assert_eq!(
        waiting.name,
        "Claude Code session “Kite launch page” in kite"
    );
    assert_eq!(
        waiting.question,
        "Should I deploy it to staging now, or wait for Maya's review?"
    );
    assert_eq!(waiting.asked_at, t("2026-12-08T10:20:00Z"), "its age");
    assert_eq!(
        waiting.thread,
        "claude-code:5f0c1d2e-0000-4000-8000-00000000c1a0"
    );
    assert!(lists.you_owe.is_empty(), "no item is stored for it");

    // You answer in the session.
    let dir = std::env::temp_dir().join(format!("session-waiting-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut log = std::fs::read_to_string(fixture("claude-code.jsonl")).unwrap();
    log.push_str(
        &serde_json::json!({
            "type": "user", "uuid": "u11", "timestamp": "2026-12-09T21:00:00.000Z",
            "sessionId": "5f0c1d2e-0000-4000-8000-00000000c1a0",
            "cwd": "/home/sam/projects/kite", "isSidechain": false,
            "origin": {"kind": "human"},
            "message": {"role": "user", "content": "Wait for Maya's review."}
        })
        .to_string(),
    );
    log.push('\n');
    let answered = dir.join("answered.jsonl");
    std::fs::write(&answered, log).unwrap();
    read_again(&c, &answered, t("2026-12-09T21:01:00Z"));
    let lists = c.lists(&utc(), t("2026-12-09T21:05:00Z")).unwrap();
    assert!(
        lists.waiting_sessions.is_empty(),
        "answered: {:?}",
        lists.waiting_sessions
    );
}
