//! End to end, with the real `rehearsal` binary: `voice` shows your own card, read only
//! from messages you sent, each line with its records; `voice edit` and `voice remove`
//! change a line, through the server it starts (issue #133).
//!
//! The test runs on its own data folder and stops its server through `rehearsal down`,
//! even when it fails. Every name and text here is invented.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use kernel::nouns::{EntityId, EventId, SourceId, Span, Time};
use memory::{Episode, Line, Memory};
use serde_json::Value;
use store::Db;

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-voice")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn rehearsal(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("the binary runs")
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", text(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stops the server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"]);
    }
}

fn now() -> Time {
    Time(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
    )
}

/// Six messages you sent ten days ago, each in its own thread with a reply: five open
/// with "Hi", all close with "Thanks".
fn sent(root: &Path) {
    let db = Db::create(root).unwrap();
    let memory = Memory::open(&db).unwrap();
    let start = Time(now().0 - 10 * 86_400);
    let said = [
        (
            "person/maya",
            "Hi Maya,\nCould you look over the seating plan before Friday?\nThanks",
        ),
        (
            "person/tomas",
            "Hi Tomas,\nCould you send me the venue quote when you have it?\nThanks",
        ),
        (
            "person/odile",
            "Hi Odile,\nThe caterer confirmed the date. Could you check the menu with them?\nThanks",
        ),
        (
            "person/maya",
            "Hi Maya,\nI moved the rehearsal to Thursday at six. Could you tell the band?\nThanks",
        ),
        (
            "person/tomas",
            "Hello Tomas,\nThe invoice is attached and the total matches the quote.\nThanks",
        ),
        (
            "person/odile",
            "Hi Odile,\nCan you book the room for the second day as well?\nThanks",
        ),
    ];
    for (n, (who, words)) in said.iter().enumerate() {
        let at = start.plus(Span(n as i64 * 3_600));
        let line = |record: String, from: &str, text: &str, at: Time| Line {
            record: EventId::new(record),
            source: SourceId::new("mail"),
            at,
            from: from.to_owned(),
            text: text.to_owned(),
        };
        memory
            .store_episode(
                &Episode {
                    id: format!("ep-{n}"),
                    thread: format!("th-{n}"),
                    about: vec![EntityId::new(*who)],
                    lines: vec![
                        line(format!("you-{n}"), "me", words, at),
                        line(
                            format!("them-{n}"),
                            who,
                            "Hey! Sure thing, will do after lunch. Cheers",
                            at.plus(Span(600)),
                        ),
                    ],
                    importance: 0.4,
                },
                start.plus(Span(86_400)),
            )
            .unwrap();
    }
}

#[test]
fn voice_shows_your_card_with_its_records_and_takes_your_edits() {
    let root = scratch("card");
    let _folder = Folder(root.clone());
    sent(&root);

    let out = ok(rehearsal(&root, &["voice"]));
    assert!(
        out.contains("Your card, read from 6 messages you sent."),
        "{out}"
    );
    assert!(
        out.contains("- opening: You open with “Hi” in 5 of 6 messages."),
        "{out}"
    );
    assert!(
        out.contains("records: you-0, you-1, you-2, you-3, you-5"),
        "{out}"
    );
    assert!(!out.contains("them-"), "their replies are not yours: {out}");
    assert!(!out.contains("Cheers"), "{out}");
    assert!(!out.contains("do not use it yet"), "{out}");

    let out = ok(rehearsal(
        &root,
        &[
            "voice", "edit", "opening", "I", "open", "with", "Hello", "to", "people", "I", "have",
            "not", "met.",
        ],
    ));
    assert!(
        out.contains("- opening (your words): I open with Hello to people I have not met."),
        "{out}"
    );
    assert!(
        out.contains("read as: You open with “Hi” in 5 of 6 messages."),
        "{out}"
    );
    let out = ok(rehearsal(&root, &["voice", "remove", "closing"]));
    assert!(out.contains("Removed closing"), "{out}");

    let card: Value = serde_json::from_str(&ok(rehearsal(&root, &["voice", "--json"]))).unwrap();
    let keys: Vec<&str> = card["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["length", "opening", "language", "request"]);
    assert_eq!(card["removed"], serde_json::json!(["closing"]));
    let opening = &card["lines"][1];
    assert_eq!(opening["edited"], true);
    assert_eq!(opening["records"].as_array().unwrap().len(), 5);

    let refused = rehearsal(&root, &["voice", "edit", "mood", "cheerful"]);
    assert!(!refused.status.success());
    assert!(
        text(&refused).contains("your card has no line mood"),
        "{}",
        text(&refused)
    );
    assert_eq!(rehearsal(&root, &["voice", "frob"]).status.code(), Some(2));
}

#[test]
fn voice_says_when_too_few_sent_messages_are_stored_for_drafts() {
    let root = scratch("empty");
    let _folder = Folder(root.clone());
    drop(Db::create(&root).unwrap());
    let out = ok(rehearsal(&root, &["voice"]));
    assert!(out.contains("read from 0 messages you sent"), "{out}");
    assert!(
        out.contains("First drafts do not use it yet: 5 sent messages are needed."),
        "{out}"
    );
}
