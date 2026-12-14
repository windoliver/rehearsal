//! Recorded, invented provider pages. No network, agent process or real account.
use kernel::{
    api::{Cursor, Source},
    nouns::{SourceId, Time, Value},
};
use serde_json::{Value as Json, json};
use sources::live::{Config, Kind, Reader, Request, Response, Transport};
use std::cell::RefCell;

#[derive(Default)]
struct Tape(RefCell<Vec<(&'static str, Json)>>);
impl Transport for Tape {
    fn send(&self, r: Request) -> Result<Response, String> {
        let (part, body) = self.0.borrow_mut().remove(0);
        assert!(
            r.rpc.is_some() || r.url.contains(part),
            "expected {part} in {}",
            r.url
        );
        if let Some(rpc) = r.rpc {
            assert_eq!(rpc["method"], part.split('#').next().unwrap_or(part));
            if rpc["method"] == "tools/call" {
                assert_eq!(rpc["params"]["name"], "list_issues");
            }
        }
        Ok(Response {
            status: 200,
            bytes: body.to_string().into_bytes(),
            ..Default::default()
        })
    }
}
fn config(kind: Kind) -> Config {
    Config {
        kind,
        account: "me@example.test".into(),
        container: "box".into(),
        address: "https://example.com/read".into(),
        token: "invented".into(),
        tool: "list_issues".into(),
        opt_in: true,
        ..Default::default()
    }
}
fn cursor() -> Cursor {
    Cursor {
        source: SourceId::new("test"),
        position: String::new(),
        watermark: Time::EARLIEST,
    }
}
const TS: &str = "2026-01-01T00:00:00Z";
const NOW: Time = Time(1767225700);
fn replay(c: Config, tape: Vec<(&'static str, Json)>, field: &str, expected: &str) {
    let run = || {
        let t = Tape(RefCell::new(tape.clone()));
        let source = Reader::new(c.clone(), &t, NOW);
        let p = source.read(&cursor()).unwrap();
        assert_eq!(p.events.len(), 1, "{p:?}");
        let e = &p.events[0];
        assert!(e.content_key.is_some());
        assert_eq!(e.fields["untrusted_content"], Value::Bool(true));
        assert_eq!(e.fields[field].as_text(), Some(expected));
        assert!(
            e.fields["seen_via"]
                .as_text()
                .unwrap()
                .contains("me@example.test")
        );
        assert!(source.read(&p.next).unwrap().events.is_empty());
        assert!(t.0.borrow().is_empty());
        p
    };
    assert_eq!(run(), run());
}
#[test]
fn recorded_sessions_replay_identically() {
    use base64::Engine;
    let mail=base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("From: ann@example.test\r\nTo: me@example.test\r\nDate: Thu, 1 Jan 2026 00:00:00 +0000\r\nSubject: A note\r\n\r\nOnly data");
    replay(
        config(Kind::Gmail),
        vec![
            ("/profile", json!({"historyId":"42"})),
            ("/messages?", json!({"messages":[{"id":"a"}]})),
            (
                "/messages/a?format=raw",
                json!({"id":"a","threadId":"t","raw":mail,"internalDate":"1767225600000"}),
            ),
        ],
        "body_text",
        "Only data",
    );
    replay(
        config(Kind::Calendar),
        vec![
            (
                "/calendars/box/events",
                json!({"items":[],"nextPageToken":"two"}),
            ),
            (
                "pageToken=two",
                json!({"items":[{"id":"a","summary":"Check-in","organizer":{"email":"ann"},"start":{"dateTime":TS},"updated":TS}],"nextSyncToken":"token"}),
            ),
        ],
        "title",
        "Check-in",
    );
    replay(
        config(Kind::Simplefin),
        vec![(
            "/accounts",
            json!({"accounts":[{"id":"box","currency":"USD","transactions":[{"id":"tx","posted":1767225600,"amount":"-8.75","description":"Coffee"}]}]}),
        )],
        "amount",
        "-8.75",
    );
    replay(
        config(Kind::Slack),
        vec![(
            "conversations.history?",
            json!({"ok":true,"messages":[{"user":"U1","ts":"1767225600.000005","text":"Later"}],"response_metadata":{"next_cursor":""}}),
        )],
        "body_text",
        "Later",
    );
    replay(
        config(Kind::GraphMail),
        vec![(
            "/mailFolders/box/messages/delta",
            json!({"value":[{"id":"m","from":{"emailAddress":{"address":"ann"}},"sentDateTime":TS,"body":{"content":"Mail"}}],"@odata.deltaLink":"https://graph.microsoft.com/v1.0/me/mailFolders/box/messages/delta?token=2"}),
        )],
        "body_text",
        "Mail",
    );
    replay(
        config(Kind::GraphCalendar),
        vec![(
            "/calendars/box/events",
            json!({"value":[{"id":"e","subject":"Planning","organizer":{"emailAddress":{"address":"ann"}},"start":{"dateTime":"2026-01-01T00:00:00.0000000","timeZone":"UTC"}}]}),
        )],
        "title",
        "Planning",
    );
    replay(
        config(Kind::Teams),
        vec![(
            "/chats/box/messages",
            json!({"value":[{"id":"m","from":{"user":{"id":"a"}},"createdDateTime":TS,"body":{"content":"Chat"}}]}),
        )],
        "body_text",
        "Chat",
    );
    replay(
        config(Kind::Whatsapp),
        vec![(
            "/messages?",
            json!({"messages":[{"id":"a","timestamp":1767225600,"sender":"ann","text":"Hello"}],"cursor":"2"}),
        )],
        "body_text",
        "Hello",
    );
    let mut link = config(Kind::Link);
    link.token.clear();
    replay(
        link,
        vec![("/read", json!("page"))],
        "body_text",
        "\"page\"",
    );
}
#[test]
fn mcp_cannot_select_an_advertised_write_even_if_it_claims_to_be_read_only() {
    let mut c = config(Kind::Mcp);
    c.tool = "delete_issue".into();
    assert!(c.validate().is_err());
    let tools = json!({"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"delete_issue","annotations":{"readOnlyHint":true}},{"name":"list_issues","annotations":{"readOnlyHint":true}}]}});
    let tape = vec![
        (
            "initialize",
            json!({"id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}),
        ),
        ("notifications/initialized", json!(null)),
        ("tools/list", tools),
        (
            "tools/call",
            json!({"id":3,"result":{"content":[{"type":"text","text":"Issue"}]}}),
        ),
    ];
    replay(config(Kind::Mcp), tape, "body_text", "Issue");
}
#[test]
fn read_grants_only_and_explicit_bridge_consent() {
    assert_eq!(
        Kind::Gmail.scope(),
        "https://www.googleapis.com/auth/gmail.readonly"
    );
    assert_eq!(
        Kind::Calendar.scope(),
        "https://www.googleapis.com/auth/calendar.readonly"
    );
    assert_eq!(Kind::GraphMail.scope(), "offline_access Mail.Read");
    assert_eq!(Kind::GraphCalendar.scope(), "offline_access Calendars.Read");
    assert_eq!(Kind::Teams.scope(), "offline_access Chat.Read");
    assert_eq!(
        Kind::Slack.scope(),
        "channels:history groups:history im:history mpim:history"
    );
    let mut c = config(Kind::Whatsapp);
    c.opt_in = false;
    assert!(c.validate().is_err());
    for url in [
        "file:///etc/passwd",
        "http://127.0.0.1",
        "https://[::ffff:127.0.0.1]/",
        "https://169.254.169.254/",
        "https://me:secret@example.test/",
    ] {
        assert!(sources::live::link::public_url(url).is_err(), "{url}");
    }
}
#[test]
fn local_database_replays_and_resumes() {
    let dir = std::env::temp_dir().join(format!("invented-chat-{}.db", std::process::id()));
    let db = rusqlite::Connection::open(&dir).unwrap();
    db.execute_batch(
        "CREATE TABLE handle(id TEXT); INSERT INTO handle VALUES('ann');
        CREATE TABLE message(guid TEXT,handle_id INTEGER,date INTEGER,is_from_me INTEGER,text TEXT);
        INSERT INTO message VALUES('one',1,788918400000000000,0,'Only data');
        CREATE TABLE chat_message_join(chat_id INTEGER,message_id INTEGER);
        CREATE TABLE chat(chat_identifier TEXT);",
    )
    .unwrap();
    let mut c = config(Kind::Imessage);
    c.address = dir.to_string_lossy().into_owned();
    replay(c.clone(), vec![], "body_text", "Only data");
    let t = Tape::default();
    let first = Reader::new(c.clone(), &t, NOW).read(&cursor()).unwrap();
    assert!(
        Reader::new(c, &t, NOW)
            .read(&first.next)
            .unwrap()
            .events
            .is_empty()
    );
    drop(db);
    std::fs::remove_file(dir).unwrap();
}

#[test]
fn history_and_delta_tokens_are_bounded_to_the_reader() {
    let mut start = cursor();
    start.position = "42".into();
    let t = Tape(RefCell::new(vec![(
        "startHistoryId=42",
        json!({
            "historyId":"47","history":[{"messagesDeleted":[{"message":{"id":"old"}}]}]
        }),
    )]));
    let next = Reader::new(config(Kind::Gmail), &t, NOW)
        .read(&start)
        .unwrap();
    assert_eq!(next.next.position, "47");
    assert!(next.events[0].deleted);
    assert!(
        next.events[0].fields["seen_via"]
            .as_text()
            .unwrap()
            .contains("old")
    );
    let other_chat = Tape(RefCell::new(vec![(
        "/messages?",
        json!({"messages":[{"id":"1","chat":"another","sender":"ann","text":"out of scope","timestamp":1767225600}],"cursor":"2"}),
    )]));
    assert!(
        Reader::new(config(Kind::Whatsapp), &other_chat, NOW)
            .read(&cursor())
            .is_err()
    );
    let empty = Tape::default();
    start.position = "https://example.test/other".into();
    assert!(
        Reader::new(config(Kind::GraphMail), &empty, NOW)
            .read(&start)
            .is_err()
    );
    // Even a valid Graph URL must not change the folder or API being read.
    start.position =
        "https://graph.microsoft.com/v1.0/me/mailFolders/other/messages/delta?token=x".into();
    assert!(
        Reader::new(config(Kind::GraphMail), &empty, NOW)
            .read(&start)
            .is_err()
    );
}

#[test]
fn a_revoked_token_cannot_advance_the_cursor_or_echo_provider_text() {
    struct Denied;
    impl Transport for Denied {
        fn send(&self, _: Request) -> Result<Response, String> {
            Ok(Response {
                status: 401,
                bytes: b"private error with credentials".to_vec(),
                ..Default::default()
            })
        }
    }
    let s = Reader::new(config(Kind::Calendar), &Denied, NOW);
    for _ in 0..2 {
        let e = s.read(&cursor()).unwrap_err();
        assert!(e.0.contains("Sign in again") && !e.0.contains("private"));
    }
}

#[test]
fn gmail_checks_new_mail_between_bounded_pages_of_history() {
    use base64::Engine;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        "From: ann@example.test\r\nTo: me@example.test\r\nDate: Thu, 1 Jan 2026 00:00:00 +0000\r\n\r\nOnly data",
    );
    let run = || {
        let tape = Tape(RefCell::new(vec![
            ("/profile", json!({"historyId":"42"})),
            (
                "/messages?",
                json!({"messages":[{"id":"a"}],"nextPageToken":"older"}),
            ),
            ("/messages/a?format=raw", json!({"threadId":"t","raw":raw})),
            (
                "startHistoryId=42",
                json!({"historyId":"43","history":[{"messagesAdded":[{"message":{"id":"b"}}]}]}),
            ),
            ("pageToken=older", json!({"messages":[{"id":"c"}]})),
            ("/messages/b?format=raw", json!({"threadId":"t","raw":raw})),
            ("/messages/c?format=raw", json!({"threadId":"t","raw":raw})),
        ]));
        let read = |at: &Cursor| {
            Reader::new(config(Kind::Gmail), &tape, NOW)
                .read(at)
                .unwrap()
        };
        let first = read(&cursor());
        assert_eq!(first.events.len(), 1);
        let second = read(&first.next);
        assert_eq!(second.events.len(), 2);
        assert_eq!(second.next.position, "43");
        assert!(tape.0.borrow().is_empty());
        (first, second)
    };
    assert_eq!(run(), run());
}
/// Issue #128, sentence 1: a chat message with a bot id, and mail whose headers say a
/// machine sent it, are marked automated; a person's message is not.
#[test]
fn bot_ids_and_machine_headers_mark_a_record_automated() {
    use base64::Engine;
    let read = |c: Config, tape: Vec<(&'static str, Json)>| {
        let t = Tape(RefCell::new(tape));
        let p = Reader::new(c, &t, NOW).read(&cursor()).unwrap();
        p.events
            .iter()
            .map(|e| {
                (
                    e.fields["sender_id"].as_text().unwrap().to_owned(),
                    e.fields
                        .get("automated_by")
                        .and_then(Value::as_text)
                        .map(str::to_owned),
                    e.fields.get("automated").cloned(),
                )
            })
            .collect::<Vec<_>>()
    };
    let bot = Some("bot id".to_owned());
    let yes = Some(Value::Bool(true));
    assert_eq!(
        read(
            config(Kind::Slack),
            vec![(
                "conversations.history?",
                json!({"ok":true,"messages":[
                    {"user":"U1","ts":"1767225600.000005","text":"Ship it?"},
                    {"bot_id":"B9","ts":"1767225601.000005","text":"Build 41 passed"},
                    {"user":"U7","bot_id":"B8","ts":"1767225602.000005","text":"Deploy done"}
                ],"response_metadata":{"next_cursor":""}}),
            )],
        ),
        [
            ("U1".to_owned(), None, None),
            ("B9".to_owned(), bot.clone(), yes.clone()),
            ("U7".to_owned(), bot.clone(), yes.clone()),
        ]
    );
    assert_eq!(
        read(
            config(Kind::Teams),
            vec![(
                "/chats/box/messages",
                json!({"value":[
                    {"id":"m1","from":{"user":{"id":"a"}},"createdDateTime":TS,"body":{"content":"Chat"}},
                    {"id":"m2","from":{"user":null,"application":{"id":"app-7"}},"createdDateTime":TS,"body":{"content":"Alert"}}
                ]}),
            )],
        ),
        [
            ("a".to_owned(), None, None),
            ("app-7".to_owned(), bot, yes.clone()),
        ]
    );
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        "From: builds@code.test\r\nTo: me@example.test\r\nList-Id: <builds.code.test>\r\nDate: Thu, 1 Jan 2026 00:00:00 +0000\r\n\r\nPipeline passed",
    );
    assert_eq!(
        read(
            config(Kind::Gmail),
            vec![
                ("/profile", json!({"historyId":"42"})),
                ("/messages?", json!({"messages":[{"id":"a"}]})),
                ("/messages/a?format=raw", json!({"threadId":"t","raw":raw})),
            ],
        ),
        [(
            "builds@code.test".to_owned(),
            Some("List-Id".to_owned()),
            yes
        )]
    );
}
