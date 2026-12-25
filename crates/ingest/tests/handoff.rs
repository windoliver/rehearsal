//! Hand-off (sentences 9, 11 and 12; done when 5): pages an agent read through its own
//! connectors come in and the ids stored go back; attachments are read by type (PDF,
//! calendar, CSV and OFX on; images off); a work source stores nothing until enabled; a
//! sensitive source is never read by hand-off.

mod support;

use base64::Engine;
use ingest::{NoHooks, Outcome, hand_in, sync};
use kernel::api::Source;
use kernel::nouns::{EntityId, SourceId};
use privacy::{Book, Marks, On, Rule};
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
    let mut named = m("1", "2026-12-08T09:00:00Z", "First.");
    named["sender_name"] = "Maya Lin".into();
    let p = page(
        "chat",
        serde_json::json!([named, m("2", "2026-12-08T09:01:00Z", "Second.")]),
    );
    let first = hand_in(&db, &p, &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    let ids: Vec<_> = first.stored.iter().map(|s| s.id.clone().unwrap()).collect();
    assert_eq!(first.stored[0].native_id, "1");
    let rows = observed(&db);
    assert_eq!(rows.iter().map(|e| e.id.clone()).collect::<Vec<_>>(), ids);
    assert_eq!(text(&rows[0], "method"), "agent");
    assert_eq!(text(&rows[0], "sender_name"), "Maya Lin");
    assert!(!rows[1].fields.contains_key("sender_name"));

    let again = hand_in(&db, &p, &NoHooks, t("2026-12-10T13:00:00Z")).unwrap();
    let same: Vec<_> = again.stored.iter().map(|s| s.id.clone().unwrap()).collect();
    assert_eq!(same, ids, "the same ids, so the agent resends nothing");
    assert!(again.stored.iter().all(|s| s.outcome == Outcome::Unchanged));
    assert_eq!(observed(&db).len(), 2);
}

/// The Outlook connector hands over no headers. An out-of-office answer was read as the
/// person's own words, and "Can it wait?" in it as something they ask of you.
#[test]
fn an_automatic_reply_handed_in_without_headers_is_marked_by_its_subject() {
    let db = folder("handoff-auto-reply");
    open_source(&db, "mail");
    let mut away = m("1", "2026-12-08T09:00:00Z", "I am away. Can it wait?");
    away["subject"] = "Automatic reply: Station keys".into();
    let mut answer = m("2", "2026-12-08T09:01:00Z", "They are in the front office.");
    answer["subject"] = "Re: Station keys".into();
    let p = page("mail", serde_json::json!([away, answer]));
    hand_in(&db, &p, &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    let rows = observed(&db);
    assert_eq!(text(&rows[0], "automated_by"), "automatic reply");
    assert!(!rows[1].fields.contains_key("automated"));
    // Sources lists the machines that write to you, and Maya was only away.
    let machines = ingest::Senders::open(&db).unwrap().list().unwrap();
    assert_eq!(machines, []);
}

/// A chat names people by user ID and mail by address, so one person was two on the map.
/// A page says who each ID is, and their chat is kept under the address their mail has. An
/// ID that a rule or a card names already stays, as yours does.
#[test]
fn a_page_keeps_chat_people_under_the_address_their_mail_has() {
    let db = folder("handoff-people");
    let source = open_source(&db, "chat");
    let now = t("2026-12-10T12:00:00Z");
    Book::open(&db)
        .unwrap()
        .allow(&source, &Rule::new(On::Person, "U0DAN"))
        .unwrap();
    ingest::Identities::open(&db)
        .unwrap()
        .link("U0KIM", &EntityId::new("kim"), &["confirmed"], now)
        .unwrap();
    let from = |n: &str, sender: &str, to: &str, body: &str| {
        serde_json::json!({
            "type": "message", "native_id": n, "source_ts": format!("2026-12-08T09:0{n}:00Z"),
            "thread_id": "D0", "channel_id": "D0", "sender_id": sender,
            "recipients": {"to": [to], "cc": []}, "is_from_self": sender == "U0SAM",
            "body_text": body,
        })
    };
    let mut p = page(
        "chat",
        serde_json::json!([
            from(
                "1",
                "U0MAYA",
                "U0SAM",
                "<@U0SAM> did <@U0DAN> or <@U0INES> ask you?"
            ),
            from("2", "U0SAM", "U0MAYA", "Dan did."),
            from("3", "U0DAN", "U0SAM", "I did."),
            from("4", "U0KIM", "U0SAM", "Not me."),
            from("5", "U0INES", "U0SAM", "Nor me."),
        ]),
    );
    p.account_id = "U0SAM".into();
    let ids = |p: &ingest::handoff::Page| -> Vec<_> {
        let done = hand_in(&db, p, &NoHooks, now).unwrap();
        done.stored.into_iter().map(|s| (s.id, s.outcome)).collect()
    };
    let bare = p.clone();
    p.people = serde_json::from_value(serde_json::json!({
        "U0SAM": {"name": "Sam Rivera", "email": "sam@example.com"},
        "U0MAYA": {"name": "Maya Lin", "email": "Maya@Example.com"},
        "U0DAN": {"name": "Dan Ortiz", "email": "dan@example.com"},
        "U0KIM": {"name": "Kim Park", "email": "kim@example.com"},
        "U0INES": {"name": "Ines Vale", "email": null},
    }))
    .unwrap();
    let first = ids(&p);
    let rows = observed(&db);
    let who: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|e| {
            let to = text(e, "recipients");
            (text(e, "sender_id"), text(e, "sender_name"), to)
        })
        .collect();
    let to_you = r#"{"cc":[],"to":["U0SAM"]}"#;
    assert_eq!(
        who,
        [
            ("maya@example.com", "Maya Lin", to_you),
            (
                "U0SAM",
                "Sam Rivera",
                r#"{"cc":[],"to":["maya@example.com"]}"#
            ),
            ("U0DAN", "Dan Ortiz", to_you),
            ("U0KIM", "Kim Park", to_you),
            ("U0INES", "Ines Vale", to_you),
        ]
    );
    // The text stays as it came, with the names of the people it mentions beside it.
    assert_eq!(
        sources::files::words_of(&rows[0]).unwrap(),
        "@Sam Rivera did @Dan Ortiz or @Ines Vale ask you?"
    );
    assert!(text(&rows[0], "body_text").starts_with("<@U0SAM> did"));

    // The same page without the names is the same five records.
    let again = ids(&bare);
    for ((id, _), (same, outcome)) in first.iter().zip(&again) {
        assert_eq!((id, outcome), (same, &Outcome::Unchanged));
    }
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

// ---------------------------------------------------------------------------
// #130: the chat mapping the sync skills give an agent is the Slack reader's.

/// An invented Slack session of the importers' fixtures, replayed in order.
struct Recorded(std::cell::RefCell<Vec<(String, serde_json::Value)>>);

impl Recorded {
    fn of(name: &str) -> Recorded {
        let bytes = std::fs::read(importer_fixture(&format!("chat/{name}"))).unwrap();
        let tape: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        Recorded(std::cell::RefCell::new(
            tape["pages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap().to_owned(), p[1].clone()))
                .collect(),
        ))
    }
}

impl sources::live::Transport for Recorded {
    fn send(&self, r: sources::live::Request) -> Result<sources::live::Response, String> {
        let (part, body) = self.0.borrow_mut().remove(0);
        assert!(r.url.contains(&part), "expected {part} in {}", r.url);
        Ok(sources::live::Response {
            status: 200,
            bytes: body.to_string().into_bytes(),
            ..Default::default()
        })
    }
}

/// The example page a sync skill shows under `heading`, as `ingest_records` takes it.
fn example_page(skill: &str, heading: &str) -> ingest::handoff::Page {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../integrations")
        .join(skill);
    let text = std::fs::read_to_string(path).unwrap();
    let text = &text[text.find(heading).expect("the skill has this part")..];
    let start = text.find("```json\n").expect("the skill shows a page") + "```json\n".len();
    let end = start + text[start..].find("\n```").unwrap();
    serde_json::from_str(&text[start..end]).unwrap()
}

fn native_id(e: &kernel::nouns::Event) -> String {
    let seen: serde_json::Value = serde_json::from_str(text(e, "seen_via")).unwrap();
    seen[0]["native_id"].as_str().unwrap().to_owned()
}

#[test]
fn the_sync_skills_example_page_stores_what_the_slack_reader_stores() {
    use sources::live::{Config, Kind, Reader};
    let heading = "## A chat message as a record";
    let page = example_page("claude/skills/sync/SKILL.md", heading);
    let codex = example_page("codex/skills/rehearsal-sync/SKILL.md", heading);
    assert_eq!(page, codex);
    assert_eq!(
        page.records.len(),
        5,
        "an ask, its reply, an unrelated message, and a direct message and its answer"
    );
    let now = t("2026-03-02T12:00:00Z");
    let handed = folder("handoff-chat-page");
    open_source(&handed, &page.source);
    hand_in(&handed, &page, &NoHooks, now).unwrap();

    // The same channel and direct messages, read by the app itself.
    let read = folder("handoff-chat-reader");
    let tapes = [
        ("chat", "C0CEDAR", Recorded::of("slack-cedar.json")),
        ("chat-direct", "direct", Recorded::of("slack-direct.json")),
    ];
    let readers: Vec<(SourceId, Box<dyn Source + '_>)> = tapes
        .iter()
        .map(|(source, container, tape)| {
            let config = Config {
                kind: Kind::Slack,
                account: page.account_id.clone(),
                container: (*container).into(),
                token: "invented".into(),
                ..Default::default()
            };
            (
                open_source(&read, source),
                Box::new(Reader::new(config, tape, now)) as Box<dyn Source + '_>,
            )
        })
        .collect();
    sync(&read, readers, &NoHooks, now).unwrap();
    let by_reader: std::collections::BTreeMap<_, _> = observed(&read)
        .into_iter()
        .map(|e| (e.id.clone(), e))
        .collect();

    let stored = observed(&handed);
    assert_eq!(stored.len(), 5);
    let cedar = stored
        .iter()
        .filter(|e| text(e, "channel_name") == "cedar-survey");
    assert_eq!(cedar.count(), 3);
    for e in &stored {
        let body = text(e, "body_text");
        let r = by_reader
            .get(&e.id)
            .unwrap_or_else(|| panic!("the reader stored nothing like {body:?}"));
        assert_eq!(native_id(e), native_id(r), "{body}");
        for field in ["thread_id", "channel_id", "is_from_self", "body_text"] {
            assert_eq!(
                e.fields.get(field),
                r.fields.get(field),
                "{field} of {body}"
            );
        }
        // The page says what the channel is called. A direct message has no name.
        let named = page.channels.get(text(e, "channel_id"));
        assert_eq!(text(e, "channel_name"), named.map_or("", |n| n), "{body}");
        // The page says who each user ID is, so a person is kept under their address. The
        // reader has only the ID.
        for field in ["sender_id", "recipients"] {
            let mut named = text(r, field).to_owned();
            for (id, who) in &page.people {
                named = named.replace(id, who.email.as_deref().unwrap());
            }
            assert_eq!(text(e, field), named, "{field} of {body}");
        }
    }
}

#[test]
fn the_sync_skills_gmail_page_stores_what_the_gmail_reader_stores() {
    use sources::live::{Config, Kind, Reader};
    let heading = "## A Gmail message as a record";
    let page = example_page("claude/skills/sync/SKILL.md", heading);
    let codex = example_page("codex/skills/rehearsal-sync/SKILL.md", heading);
    assert_eq!(page, codex);
    let now = t("2026-03-02T12:00:00Z");
    let handed = folder("handoff-gmail-page");
    let source = open_source(&handed, &page.source);
    hand_in(&handed, &page, &NoHooks, now).unwrap();
    // The next read starts at the newest message handed in.
    let cursor = ingest::Ingest::open(&handed)
        .unwrap()
        .cursor(&source)
        .unwrap();
    assert_eq!(cursor.watermark, t("2026-03-02T10:15:00Z"));

    // The same two messages, read by the app itself.
    let raw = |from: &str, to: &str, cc: &str, at: &str, subject: &str, body: &str| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(format!(
            "From: {from}\r\nTo: {to}\r\n{cc}Date: Mon, 2 Mar 2026 {at} +0000\r\nSubject: {subject}\r\n\r\n{body}"
        ))
    };
    let ask = raw(
        "Ana Reyes <Ana.Reyes@example.com>",
        "sam@example.com",
        "Cc: dan@example.com\r\n",
        "09:30:00",
        "River survey",
        "Could you review section two by Friday?",
    );
    let answer = raw(
        "sam@example.com",
        "ana.reyes@example.com",
        "",
        "10:15:00",
        "Re: River survey",
        "Yes, I will send notes on Thursday.",
    );
    let (one, two) = ("19cadf0a1b2c3d01", "19cadf0a1b2c3d02");
    let tape = Recorded(std::cell::RefCell::new(vec![
        ("/profile".into(), serde_json::json!({"historyId": "42"})),
        (
            "/messages?".into(),
            serde_json::json!({"messages": [{"id": one}, {"id": two}]}),
        ),
        (
            format!("/messages/{one}?format=raw"),
            serde_json::json!({"id": one, "threadId": one, "raw": ask}),
        ),
        (
            format!("/messages/{two}?format=raw"),
            serde_json::json!({"id": two, "threadId": one, "raw": answer, "labelIds": ["SENT"]}),
        ),
    ]));
    let config = Config {
        kind: Kind::Gmail,
        account: page.account_id.clone(),
        token: "invented".into(),
        ..Default::default()
    };
    let read = folder("handoff-gmail-reader");
    let reader: Box<dyn Source + '_> = Box::new(Reader::new(config, &tape, now));
    let readers = vec![(open_source(&read, "gmail"), reader)];
    sync(&read, readers, &NoHooks, now).unwrap();

    let (stored, by_reader) = (observed(&handed), observed(&read));
    assert_eq!((stored.len(), by_reader.len()), (2, 2));
    for e in &stored {
        let r = by_reader.iter().find(|r| native_id(r) == native_id(e));
        let r = r.expect("the reader stored this message too");
        assert_eq!((&e.id, e.at), (&r.id, r.at));
        for field in [
            "thread_id",
            "sender_id",
            "recipients",
            "is_from_self",
            "subject",
            "body_text",
        ] {
            assert_eq!(e.fields.get(field), r.fields.get(field), "{field}");
        }
    }
}

/// A page, a change and a directory entry keep who made them, in the fields a message has.
#[test]
fn the_sync_skills_page_of_work_keeps_who_made_each_and_what_it_is() {
    let heading = "## Something somebody made, as a record";
    let mut page = example_page("claude/skills/sync/SKILL.md", heading);
    let codex = example_page("codex/skills/rehearsal-sync/SKILL.md", heading);
    assert_eq!(page, codex);
    let now = t("2026-03-02T12:00:00Z");
    let db = folder("handoff-made");
    open_source(&db, &page.source);
    hand_in(&db, &page, &NoHooks, now).unwrap();
    let stored = observed(&db);
    assert_eq!(stored.len(), 3);
    let change = stored
        .iter()
        .find(|e| native_id(e) == "tide/harbor-map!12")
        .unwrap();
    let fields = [
        "what",
        "status",
        "container",
        "link",
        "sender_id",
        "sender_name",
    ];
    assert_eq!(
        fields.map(|f| text(change, f)),
        [
            "merge request",
            "merged",
            "tide/harbor-map",
            "https://code.example.com/tide/harbor-map/12",
            "dan@example.com",
            "Dan Ortiz"
        ]
    );
    assert_eq!(privacy::others(change), ["maya@example.com"]);
    assert_eq!(privacy::channel(change).as_deref(), Some("tide/harbor-map"));

    // Another change with the same few words is another record. The same one, closed since,
    // is its next version.
    let mut other = page.records[0].clone();
    other["native_id"] = "tide/harbor-map!13".into();
    let mut closed = page.records[0].clone();
    closed["state"] = "closed".into();
    closed["source_ts"] = "2026-03-02T11:00:00Z".into();
    page.records = vec![other, closed];
    hand_in(&db, &page, &NoHooks, now).unwrap();
    let rows = observed(&db);
    let replaced: Vec<_> = rows.iter().filter_map(|e| e.supersedes.clone()).collect();
    let standing = rows.iter().filter(|e| !replaced.contains(&e.id));
    let mut changes: Vec<_> = standing
        .filter(|e| text(e, "what") == "merge request")
        .map(|e| (native_id(e), text(e, "status").to_owned()))
        .collect();
    changes.sort();
    let of = |id: &str, state: &str| (format!("tide/harbor-map!{id}"), state.to_owned());
    assert_eq!(changes, [of("12", "closed"), of("13", "merged")]);
}

/// Work is in scope by who made it, or by the repository it is in.
#[test]
fn work_by_somebody_you_did_not_allow_stays_out() {
    let heading = "## Something somebody made, as a record";
    let page = example_page("claude/skills/sync/SKILL.md", heading);
    let now = t("2026-03-02T12:00:00Z");
    for (rule, kept) in [
        (
            privacy::Rule::new(privacy::On::Person, "maya@example.com"),
            1,
        ),
        (
            privacy::Rule::new(privacy::On::Channel, "tide/harbor-map"),
            1,
        ),
    ] {
        let db = folder(&format!("handoff-made-scope-{:?}", rule.on).to_lowercase());
        let source = SourceId::new(page.source.clone());
        let book = privacy::Book::open(&db).unwrap();
        book.add(&source, privacy::Marks::default(), now).unwrap();
        book.allow(&source, &rule).unwrap();
        hand_in(&db, &page, &NoHooks, now).unwrap();
        assert_eq!(observed(&db).len(), kept, "{:?}", rule.on);
    }
}

/// What the calendar holds now: each event's title with its status.
fn on_calendar(db: &store::Db) -> Vec<(String, String)> {
    let rows = observed(db);
    let replaced: Vec<_> = rows.iter().filter_map(|e| e.supersedes.clone()).collect();
    rows.iter()
        .filter(|e| !e.deleted && !replaced.contains(&e.id))
        .map(|e| (text(e, "title").to_owned(), text(e, "status").to_owned()))
        .collect()
}

/// An Outlook list gives times without an offset beside a zone that Microsoft names, no
/// status for a meeting that was called off, and no attendees.
#[test]
fn the_sync_skills_calendar_page_stores_when_each_meeting_is_and_which_is_off() {
    let heading = "## A calendar event as a record";
    let page = example_page("claude/skills/sync/SKILL.md", heading);
    let codex = example_page("codex/skills/rehearsal-sync/SKILL.md", heading);
    assert_eq!(page, codex);
    let db = folder("handoff-calendar-page");
    let source = open_source(&db, &page.source);
    hand_in(&db, &page, &NoHooks, t("2026-03-02T17:00:00Z")).unwrap();
    let rows = observed(&db);
    let when: Vec<_> = rows
        .iter()
        .map(|e| [text(e, "start"), text(e, "end"), text(e, "status")])
        .collect();
    assert_eq!(
        when,
        [
            ["2026-03-03T18:00:00Z", "2026-03-03T18:30:00Z", ""],
            ["2026-03-05T22:00:00Z", "2026-03-05T23:00:00Z", "cancelled"],
            ["2026-03-06", "2026-03-07", ""],
        ]
    );
    // It says nothing of how far the mail was read.
    let cursor = ingest::Ingest::open(&db).unwrap().cursor(&source).unwrap();
    assert!(cursor.watermark < t("2026-03-02T00:00:00Z"));

    // A time that could be any zone's is not guessed.
    let mut unclear = page.clone();
    unclear.records[0]["time_zone"] = serde_json::Value::Null;
    let why = hand_in(&db, &unclear, &NoHooks, t("2026-03-02T18:00:00Z")).unwrap_err();
    let why = why.to_string();
    assert!(
        why.contains("record 1") && why.contains("`time_zone`"),
        "{why}"
    );
}

/// A list of what is on says nothing of a meeting that was deleted, moved out of its days or
/// declined. The page that holds the whole calendar tells it apart from one not read.
#[test]
fn an_event_that_a_whole_calendar_leaves_out_was_taken_off_it() {
    let db = folder("handoff-calendar-whole");
    open_source(&db, "agenda");
    let event = |id: &str, title: &str, start: &str| {
        serde_json::json!({
            "type": "event", "native_id": id, "source_ts": "2026-12-01T09:00:00Z",
            "organiser": MAYA, "attendees": [ME], "title": title, "start": start,
            "all_day": start.len() == 10,
        })
    };
    let tide = event("1", "Tide table", "2026-12-09T10:00:00Z");
    let rope = event("2", "Rope count", "2026-12-11T10:00:00Z");
    let walk = event("3", "Shore walk", "2026-12-10");
    let late = event("4", "Winter plan", "2026-12-20T10:00:00Z");
    let whole = |records: &[&serde_json::Value], now: &str| {
        let mut p = page("agenda", serde_json::json!(records));
        p.calendar = Some(ingest::handoff::Whole {
            from: "2026-12-08T00:00:00Z".into(),
            to: "2026-12-15T00:00:00Z".into(),
        });
        hand_in(&db, &p, &NoHooks, t(now)).unwrap()
    };
    let titles = || -> Vec<String> { on_calendar(&db).into_iter().map(|(t, _)| t).collect() };

    // A page of some events says nothing of the others.
    hand_in(
        &db,
        &page("agenda", serde_json::json!([tide, rope, walk, late])),
        &NoHooks,
        t("2026-12-08T09:00:00Z"),
    )
    .unwrap();
    let some = page("agenda", serde_json::json!([tide]));
    hand_in(&db, &some, &NoHooks, t("2026-12-08T10:00:00Z")).unwrap();
    assert_eq!(
        titles(),
        ["Tide table", "Rope count", "Shore walk", "Winter plan"]
    );

    // The whole of it does, for its own days.
    let done = whole(&[&tide], "2026-12-08T11:00:00Z");
    let gone: Vec<_> = done
        .stored
        .iter()
        .map(|s| (&*s.native_id, s.outcome))
        .collect();
    assert_eq!(
        gone,
        [
            ("1", Outcome::Unchanged),
            ("2", Outcome::Tombstone),
            ("3", Outcome::Tombstone)
        ]
    );
    assert_eq!(titles(), ["Tide table", "Winter plan"]);
    assert_eq!(whole(&[&tide], "2026-12-08T12:00:00Z").counts.tombstones, 0);

    // Put back with the words and the source time it had, then read once more.
    whole(&[&tide, &rope], "2026-12-08T13:00:00Z");
    assert_eq!(titles(), ["Tide table", "Winter plan", "Rope count"]);
    let rows = observed(&db).len();
    whole(&[&tide, &rope], "2026-12-08T14:00:00Z");
    assert_eq!(observed(&db).len(), rows, "nothing changed");
}
