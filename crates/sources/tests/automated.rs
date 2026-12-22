//! Machine senders (issue #128, sentence 1): a mail read from an export is marked
//! automated when its headers say so, how to unsubscribe among them (issue #330), or its
//! sender is a no-reply or bot address; mail from a person is not. Every address and text
//! here is invented.

mod support;

use std::path::Path;

use kernel::nouns::{Event, SourceId, Value};
use sources::files::{FileSource, Format, Options};
use support::*;

/// One message of an mbox, from `from`, with these extra header lines.
fn mail(n: usize, from: &str, headers: &str, body: &str) -> String {
    let headers = if headers.is_empty() {
        String::new()
    } else {
        format!("{headers}\n")
    };
    format!(
        "From {from} Tue Dec  8 10:{n:02}:00 2026\n\
         From: {from}\n\
         To: sam@example.com\n\
         Date: Tue, 08 Dec 2026 10:{n:02}:00 +0000\n\
         Message-ID: <m{n}@example.org>\n\
         Subject: Note {n}\n\
         {headers}\n\
         {body}\n\n"
    )
}

fn read(mbox: &str) -> Vec<Event> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("inbox.mbox");
    std::fs::write(&path, mbox).unwrap();
    import(&path, Format::Mbox)
}

fn import(path: &Path, format: Format) -> Vec<Event> {
    FileSource::new(SourceId::new("mail"), path, format, fetched())
        .with_options(Options {
            me: vec!["sam@example.com".into()],
            ..Options::default()
        })
        .import()
        .unwrap_or_else(|r| panic!("the mailbox does not read: {r}"))
        .events
}

/// The reason a record is marked automated, or `None` when it is not marked.
fn why(e: &Event) -> Option<&str> {
    match (e.fields.get("automated"), e.fields.get("automated_by")) {
        (Some(Value::Bool(true)), Some(Value::Text(why))) => Some(why),
        (None, None) => None,
        other => panic!("the mark of {} is {other:?}", e.id),
    }
}

#[test]
fn mail_is_marked_when_its_headers_or_its_sender_say_a_machine_sent_it() {
    let mbox = [
        mail(
            1,
            "builds@code.test",
            "List-Id: <builds.code.test>",
            "Pipeline 41 passed.",
        ),
        mail(
            2,
            "reviews@code.test",
            "Auto-Submitted: auto-generated",
            "A review was asked of you.",
        ),
        mail(3, "it@example.org", "Precedence: bulk", "Patching tonight."),
        mail(4, "noreply@example.org", "", "Your password expires soon."),
        mail(
            5,
            "maya@example.org",
            "Auto-Submitted: no",
            "Can you send the survey budget by Thursday?",
        ),
        mail(6, "dan@example.org", "", "Lunch on Friday?"),
        mail(
            7,
            "offers@lantern-shop.test",
            "List-Unsubscribe: <https://lantern-shop.test/leave?u=1>",
            "Two lanterns for one.",
        ),
        mail(
            8,
            "offers@lantern-shop.test",
            "List-Unsubscribe:\n <https://lantern-shop.test/leave?u=1>\n\
             List-Unsubscribe-Post: List-Unsubscribe=One-Click",
            "Last day for lanterns.",
        ),
    ]
    .concat();
    let es = read(&mbox);
    let marks: Vec<(&str, Option<&str>)> =
        es.iter().map(|e| (text(e, "sender_id"), why(e))).collect();
    assert_eq!(
        marks,
        [
            ("builds@code.test", Some("List-Id")),
            ("reviews@code.test", Some("Auto-Submitted: auto-generated")),
            ("it@example.org", Some("Precedence: bulk")),
            ("noreply@example.org", Some("no-reply address")),
            ("maya@example.org", None),
            ("dan@example.org", None),
            ("offers@lantern-shop.test", Some("List-Unsubscribe")),
            ("offers@lantern-shop.test", Some("List-Unsubscribe-Post")),
        ]
    );
    let keys: Vec<_> = es.iter().map(|e| e.content_key.clone()).collect();
    let unmarked: Vec<_> = read(&mbox.replace("List-Id: <builds.code.test>\n", ""))
        .iter()
        .map(|e| e.content_key.clone())
        .collect();
    assert_eq!(
        keys, unmarked,
        "the mark is not part of a record's identity: one message is one record"
    );
}

/// Outlook keeps a message's internet headers beside it, and they say the same (#330).
#[test]
fn mail_in_an_outlook_file_is_marked_by_the_headers_kept_with_it() {
    let es = import(&fixture("mail/offers.pst"), Format::Pst);
    let marks: Vec<(&str, Option<&str>)> =
        es.iter().map(|e| (text(e, "sender_id"), why(e))).collect();
    assert_eq!(
        marks,
        [
            ("offers@lantern-shop.test", Some("List-Unsubscribe")),
            ("offers@lantern-shop.test", Some("List-Unsubscribe-Post")),
            ("ada@example.org", None),
        ]
    );
}
