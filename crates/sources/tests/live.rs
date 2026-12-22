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
        "channels:history groups:history im:history mpim:history im:read search:read"
    );
    for kind in [Kind::Slack, Kind::Teams, Kind::GraphMail, Kind::Gmail] {
        assert!(!kind.scope().contains("write"), "{kind:?}");
    }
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
    let other = "https://graph.microsoft.com/v1.0/me/mailFolders/other/messages/delta?token=x";
    for position in [other.to_owned(), format!("headers:{other}")] {
        start.position = position;
        assert!(
            Reader::new(config(Kind::GraphMail), &empty, NOW)
                .read(&start)
                .is_err()
        );
    }
}

/// #136, sentence 3. Graph has no `status` on an event: it marks a cancelled meeting with
/// `isCancelled`, and keeps its time and its people.
#[test]
fn a_meeting_graph_marks_cancelled_is_read_with_the_status_cancelled() {
    let item = |cancelled: bool| {
        json!({"id":"e","subject":"Planning","isCancelled":cancelled,"lastModifiedDateTime":TS,
            "organizer":{"emailAddress":{"address":"ann"}},
            "attendees":[{"emailAddress":{"address":"me@example.test"},"status":{"response":"accepted"}}],
            "start":{"dateTime":"2026-01-02T09:00:00.0000000","timeZone":"UTC"}})
    };
    for (cancelled, status) in [(false, None), (true, Some("cancelled"))] {
        let tape = Tape(RefCell::new(vec![(
            "/calendars/box/events",
            json!({"value":[item(cancelled)]}),
        )]));
        let read = Reader::new(config(Kind::GraphCalendar), &tape, NOW)
            .read(&cursor())
            .unwrap();
        let [e] = read.events.as_slice() else {
            panic!("one event: {read:?}");
        };
        assert!(
            !e.deleted,
            "a cancelled meeting keeps its time and its people"
        );
        assert_eq!(e.kind.as_str(), "event");
        assert_eq!(e.fields.get("status").and_then(Value::as_text), status);
        assert_eq!(e.fields["title"].as_text(), Some("Planning"));
        assert_eq!(
            e.fields["attendees"].as_text(),
            Some(r#"["me@example.test"]"#)
        );
    }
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

// ---------------------------------------------------------------------------
// #330: the headers and the words of Outlook mail. Every address and text is invented.

const FOLDER: &str = "https://graph.microsoft.com/v1.0/me/mailFolders/box/messages/delta";

/// A mail folder as Microsoft Graph answers for it. With `$select` a message has the
/// fields named there and its id, and only then can it have its headers. A link keeps what
/// its first request named: `token=old` named nothing, `token=new` the headers. A body is
/// HTML, or plain text in a reply to a request that prefers it.
struct Folder {
    /// Gives HTML whatever is preferred.
    html_only: bool,
    mail: Vec<Json>,
    /// What has changed since `token=old`.
    since: Vec<Json>,
    asked: RefCell<Vec<String>>,
}
impl Transport for Folder {
    fn send(&self, r: Request) -> Result<Response, String> {
        let query = r.url.strip_prefix(FOLDER).expect("this folder").to_owned();
        let named: Option<Vec<&str>> = query
            .strip_prefix("?$select=")
            .map(|names| names.split(',').collect());
        let plain = r.prefer == Some("outlook.body-content-type=\"text\"") && !self.html_only;
        let of = |item: &Json| {
            let mut item = item.as_object().unwrap().clone();
            if !plain && let Some(body) = item.get_mut("body") {
                let lines = body["content"].as_str().unwrap().split("\r\n");
                let lines: String = lines.map(|l| format!("<div>{l}</div>")).collect();
                *body = json!({"contentType":"html", "content":format!(
                    "<html><head><style>div {{}}</style></head><body>{lines}</body></html>")});
            }
            item.retain(|k, _| match &named {
                Some(named) => k == "id" || named.contains(&k.as_str()),
                None => k != "internetMessageHeaders",
            });
            Json::from(item)
        };
        let (items, next) = match query.as_str() {
            "?token=old" => (&self.since[..], "old2"),
            "?token=new" => (&[][..], "new"),
            _ if named.is_some() => (&self.mail[..], "new"),
            _ => (&self.mail[..], "old"),
        };
        let page = json!({"value": items.iter().map(of).collect::<Vec<_>>(),
            "@odata.deltaLink": format!("{FOLDER}?token={next}")});
        self.asked.borrow_mut().push(query);
        Ok(Response {
            status: 200,
            bytes: page.to_string().into_bytes(),
            ..Default::default()
        })
    }
}

/// An offer from a shop, a mail from Ann, whose message has no headers to give, and one
/// from Ann that came later.
fn folder() -> Folder {
    let mail = |id: &str, from: &str, body: &str, changed: &str, headers: Json| {
        json!({"id":id, "from":{"emailAddress":{"address":from}},
            "toRecipients":[{"emailAddress":{"address":"me@example.test"}}],
            "ccRecipients":[{"emailAddress":{"address":"dan@example.test"}}],
            "conversationId":format!("t-{id}"), "subject":format!("About {id}"),
            "sentDateTime":TS, "lastModifiedDateTime":changed,
            "body":{"contentType":"text","content":body}, "internetMessageHeaders":headers})
    };
    let offer = mail(
        "offer",
        "offers@lantern-shop.test",
        "Two lanterns for one.",
        "2026-01-01T00:05:00Z",
        json!([{"name":"MIME-Version","value":"1.0"},
               {"name":"list-unsubscribe","value":"<https://lantern-shop.test/leave?u=1>"}]),
    );
    let ann = |id, body, changed| mail(id, "ann@example.test", body, changed, Json::Null);
    let note = ann("note", "Hi all,\r\nLunch?", "2026-01-01T00:05:00Z");
    let late = ann("late", "Supper?", "2026-01-01T02:00:00Z");
    Folder {
        html_only: false,
        since: vec![
            json!({"id":"gone","@removed":{"reason":"deleted"}}),
            offer.clone(),
        ],
        mail: vec![offer, note, late],
        asked: RefCell::default(),
    }
}

#[test]
fn outlook_mail_is_marked_by_its_headers_and_keeps_every_field_it_had() {
    let folder = folder();
    let page = Reader::new(config(Kind::GraphMail), &folder, NOW)
        .read(&cursor())
        .unwrap();
    let field = |n: usize, name: &str| {
        let e = &page.events[n];
        e.fields
            .get(name)
            .and_then(Value::as_text)
            .map(str::to_owned)
    };
    let said = |s: &str| Some(s.to_owned());
    assert_eq!(page.events.len(), 3);
    assert_eq!(field(0, "automated_by"), said("List-Unsubscribe"));
    assert_eq!(field(1, "automated_by"), None);
    // A request that names fields gets no other, so each one read must be named.
    assert_eq!(field(1, "sender_id"), said("ann@example.test"));
    assert_eq!(field(1, "body_text"), said("Hi all,\nLunch?"));
    assert_eq!(field(1, "subject"), said("About note"));
    assert_eq!(field(1, "thread_id"), said("t-note"));
    assert_eq!(field(1, "edited_at"), said("2026-01-01T00:05:00Z"));
    let to: Json = serde_json::from_str(&field(1, "recipients").unwrap()).unwrap();
    assert_eq!(
        to,
        json!({"to":["me@example.test"],"cc":["dan@example.test"]})
    );
    assert_eq!(page.events[1].at, Time::parse(TS).unwrap());
}

/// Graph gives HTML unless plain text is asked for, and its pages do not say whether a
/// folder's changes heed that. The words are the same either way, line by line.
#[test]
fn outlook_mail_is_read_as_plain_text_even_where_graph_gives_html() {
    for html_only in [false, true] {
        let folder = Folder {
            html_only,
            ..folder()
        };
        let page = Reader::new(config(Kind::GraphMail), &folder, NOW)
            .read(&cursor())
            .unwrap();
        let words = |n: usize| page.events[n].fields["body_text"].as_text().unwrap();
        assert_eq!(
            words(1).lines().collect::<Vec<_>>(),
            ["Hi all,", "Lunch?"],
            "HTML only: {html_only}"
        );
    }
}

/// Teams cannot be asked for plain text. It says of each message which of the two it is.
#[test]
fn a_teams_message_is_read_as_plain_text_and_one_that_is_plain_is_left_as_written() {
    let message = |id: &str, body: Json| json!({"id":id,"from":{"user":{"id":"a"}},"createdDateTime":TS,"body":body});
    let html = "<p>Hi all,</p><p><at id=\"0\">Sam Ferro</at>&nbsp;can you bring the keys &amp; the log?</p>";
    let tape = Tape(RefCell::new(vec![(
        "/chats/box/messages",
        json!({"value":[
            message("m1", json!({"contentType":"html","content":html})),
            message("m2", json!({"contentType":"text","content":"Is a <p> 5 < 6?"})),
        ]}),
    )]));
    let page = Reader::new(config(Kind::Teams), &tape, NOW)
        .read(&cursor())
        .unwrap();
    let words: Vec<Vec<&str>> = page
        .events
        .iter()
        .map(|e| e.fields["body_text"].as_text().unwrap().lines().collect())
        .collect();
    assert_eq!(
        words,
        [
            vec!["Hi all,", "Sam Ferro can you bring the keys & the log?"],
            vec!["Is a <p> 5 < 6?"],
        ]
    );
}

/// A chat also lists what happened in it, such as a new name, mostly with no sender. A
/// plain request is given the kind of those as `unknownFutureValue`. Nobody wrote them.
#[test]
fn what_happened_in_a_teams_chat_is_passed_over_and_its_messages_are_read() {
    let item = |id: &str, kind: &str, from: Json, words: &str| {
        json!({"id":id,"messageType":kind,"from":from,"createdDateTime":TS,
            "body":{"contentType":"html","content":words}})
    };
    let ann = || json!({"user":{"id":"ann"}});
    let event = "<systemEventMessage/>";
    let tape = Tape(RefCell::new(vec![(
        "/chats/box/messages",
        json!({"value":[
            item("m1", "message", ann(), "<p>First</p>"),
            item("s1", "unknownFutureValue", Json::Null, event),
            item("s2", "systemEventMessage", Json::Null, event),
            item("s3", "systemEventMessage", ann(), event),
            item("m2", "message", ann(), "<p>Second</p>"),
        ]}),
    )]));
    let page = Reader::new(config(Kind::Teams), &tape, NOW)
        .read(&cursor())
        .unwrap();
    let words: Vec<&str> = page
        .events
        .iter()
        .map(|e| e.fields["body_text"].as_text().unwrap().trim())
        .collect();
    assert_eq!(words, ["First", "Second"]);
}

#[test]
fn what_a_request_prefers_is_sent_with_it() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let heard = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let head: Vec<String> = lines
            .map(|l| l.unwrap())
            .take_while(|l| !l.is_empty())
            .collect();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
        head
    });
    sources::live::Http
        .send(Request {
            url,
            prefer: Some("outlook.body-content-type=\"text\""),
            ..Default::default()
        })
        .unwrap();
    let head = heard.join().unwrap();
    assert!(
        head.iter()
            .any(|l| l.eq_ignore_ascii_case("prefer: outlook.body-content-type=\"text\"")),
        "{head:?}"
    );
}

/// A link stored before the headers were read never gives them, so the folder is listed
/// whole, once. Only what is new since the last read is taken from it: mail read then is
/// held with other words, and would come in again as changed.
#[test]
fn an_outlook_connection_made_before_the_headers_were_read_starts_to_get_them() {
    let folder = folder();
    let read = |from: &Cursor| {
        Reader::new(config(Kind::GraphMail), &folder, NOW)
            .read(from)
            .unwrap()
    };
    let from = Cursor {
        position: format!("{FOLDER}?token=old"),
        watermark: Time::parse("2026-01-01T01:00:00Z").unwrap(),
        ..cursor()
    };
    let page = read(&from);
    let seen: Vec<(bool, &str, Option<&str>)> = page
        .events
        .iter()
        .map(|e| {
            let field = |name| e.fields.get(name).and_then(Value::as_text);
            (
                e.deleted,
                field("subject").unwrap_or_default(),
                field("automated_by"),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (true, "", None),
            (false, "About offer", Some("List-Unsubscribe")),
            (false, "About late", None)
        ],
        "the deletion, what the old link gave, and what came after the last read"
    );
    assert!(read(&page.next).events.is_empty());
    let asked = folder.asked.borrow();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert_eq!((&*asked[0], &*asked[2]), ("?token=old", "?token=new"));
}

// ---------------------------------------------------------------------------
// #130: Slack threads, direct messages and mentions. Every id and text is invented.

/// A recorded session from a fixture: each call's part of the address and its reply, in
/// the order the reader makes them.
struct Recorded(RefCell<Vec<(String, Json)>>);
impl Recorded {
    fn of(name: &str) -> Recorded {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/chat")
            .join(name);
        let tape: Json = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        Recorded::from(&tape["pages"])
    }
    fn from(pages: &Json) -> Recorded {
        Recorded(RefCell::new(
            pages
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap().to_owned(), p[1].clone()))
                .collect(),
        ))
    }
}
impl Transport for Recorded {
    fn send(&self, r: Request) -> Result<Response, String> {
        assert!(!self.0.borrow().is_empty(), "an unrecorded call: {}", r.url);
        let (part, body) = self.0.borrow_mut().remove(0);
        assert!(r.url.contains(&part), "expected {part} in {}", r.url);
        Ok(Response {
            status: 200,
            bytes: body.to_string().into_bytes(),
            ..Default::default()
        })
    }
}
fn slack(container: &str) -> Config {
    Config {
        kind: Kind::Slack,
        account: "U0SAM".into(),
        container: container.into(),
        token: "invented".into(),
        ..Default::default()
    }
}
/// What a record says about its conversation: its thread, channel, sender, whom it was
/// to and whether you wrote it, by the id its source knows it by.
fn said(events: &[kernel::nouns::Event]) -> std::collections::BTreeMap<String, Json> {
    events
        .iter()
        .map(|e| {
            let seen: Json = serde_json::from_str(e.fields["seen_via"].as_text().unwrap()).unwrap();
            let to: Json = serde_json::from_str(e.fields["recipients"].as_text().unwrap()).unwrap();
            let text = |k: &str| e.fields.get(k).and_then(Value::as_text);
            (
                seen[0]["native_id"].as_str().unwrap().to_owned(),
                json!({
                    "thread": text("thread_id"),
                    "channel": text("channel_id"),
                    "from": text("sender_id"),
                    "to": to["to"],
                    "mine": e.fields["is_from_self"],
                }),
            )
        })
        .collect()
}
fn read_all(c: Config, t: &dyn Transport, from: &Cursor) -> kernel::api::Page {
    Reader::new(c, t, NOW).read(from).unwrap()
}

#[test]
fn slack_reads_thread_replies_into_their_own_thread_and_names_who_each_was_to() {
    let run = || {
        let tape = Recorded::of("slack-cedar.json");
        let page = read_all(slack("C0CEDAR"), &tape, &cursor());
        assert!(tape.0.borrow().is_empty(), "every recorded call was made");
        page
    };
    let page = run();
    assert_eq!(page, run(), "a replay gives identical events");
    let ask = "C0CEDAR/1772445600.000100";
    assert_eq!(
        json!(said(&page.events)),
        json!({
            // Your ask opens a thread of its own and is to the person it mentions.
            ask: {"thread": ask, "channel": "C0CEDAR", "from": "U0SAM", "to": ["U0MAYA"], "mine": true},
            // A second ask, in the channel: another thread.
            "C0CEDAR/1772445900.000200": {"thread": "C0CEDAR/1772445900.000200", "channel": "C0CEDAR", "from": "U0SAM", "to": ["U0MAYA"], "mine": true},
            // An unrelated message in the same channel mentions nobody and starts its own.
            "C0CEDAR/1772446500.000300": {"thread": "C0CEDAR/1772446500.000300", "channel": "C0CEDAR", "from": "U0MAYA", "to": [], "mine": false},
            // The reply, read from the thread, names the ask as its thread.
            "C0CEDAR/1772449200.000400": {"thread": ask, "channel": "C0CEDAR", "from": "U0MAYA", "to": [], "mine": false},
        })
    );
    assert_eq!(page.next.position, "1772449200.000400");
}

#[test]
fn a_later_slack_read_takes_new_replies_in_recent_threads_and_nothing_twice() {
    let mut from = cursor();
    from.position = "1772449200.000400".into();
    let ask = json!({"type":"message","user":"U0SAM","ts":"1772445600.000100","text":"<@U0MAYA> could you review the first section of the river survey?","thread_ts":"1772445600.000100","reply_count":2,"latest_reply":"1772452800.000500"});
    let quiet = json!({"type":"message","user":"U0MAYA","ts":"1772445000.000050","text":"Morning.","thread_ts":"1772445000.000050","reply_count":1,"latest_reply":"1772445300.000060"});
    let tape = Recorded::from(&json!([
        // Seven days back from the last read, for threads that may have new replies.
        ["conversations.history?channel=C0CEDAR&limit=100&oldest=1771844400", {"ok":true,"messages":[ask, quiet],"response_metadata":{"next_cursor":""}}],
        // Only the thread with a reply after the last read is read again, from there.
        ["conversations.replies?channel=C0CEDAR&ts=1772445600.000100&limit=100&oldest=1772449200.000400", {"ok":true,"messages":[ask, {"type":"message","user":"U0MAYA","ts":"1772452800.000500","text":"Section two looks fine too.","thread_ts":"1772445600.000100"}],"response_metadata":{"next_cursor":""}}],
    ]));
    let page = read_all(slack("C0CEDAR"), &tape, &from);
    assert!(tape.0.borrow().is_empty());
    assert_eq!(
        json!(said(&page.events)),
        json!({"C0CEDAR/1772452800.000500": {"thread": "C0CEDAR/1772445600.000100", "channel": "C0CEDAR", "from": "U0MAYA", "to": [], "mine": false}})
    );
    assert_eq!(page.next.position, "1772452800.000500");
}

#[test]
fn slack_direct_messages_are_one_conversation_to_the_other_person() {
    let dm = json!({
        "D0DAN/1772443800.000500": {"thread": "D0DAN", "channel": "D0DAN", "from": "U0DAN", "to": ["U0SAM"], "mine": false},
        "D0DAN/1772444400.000600": {"thread": "D0DAN", "channel": "D0DAN", "from": "U0SAM", "to": ["U0DAN"], "mine": true},
    });
    // A connection scoped to your direct messages.
    let tape = Recorded::of("slack-direct.json");
    let page = read_all(slack("direct"), &tape, &cursor());
    assert!(tape.0.borrow().is_empty());
    assert_eq!(json!(said(&page.events)), dm);
    assert_eq!(page.next.position, "1772444400.000600");

    // One direct message as the channel: Slack says who the other person is.
    let history = Recorded::of("slack-direct.json").0.borrow()[1].1.clone();
    let tape = Recorded::from(&json!([
        ["conversations.info?channel=D0DAN", {"ok":true,"channel":{"id":"D0DAN","is_im":true,"user":"U0DAN"}}],
        ["conversations.history?channel=D0DAN&limit=100", history],
    ]));
    let page = read_all(slack("D0DAN"), &tape, &cursor());
    assert!(tape.0.borrow().is_empty());
    assert_eq!(json!(said(&page.events)), dm);
}

#[test]
fn slack_mentions_read_each_mention_and_the_rest_of_its_thread() {
    let parent = json!({"type":"message","user":"U0PRIYA","ts":"1772449500.000600","text":"Who can check the field site photos?","thread_ts":"1772449500.000600","reply_count":3});
    let mention = json!({"type":"message","user":"U0DAN","ts":"1772449800.000700","text":"<@U0SAM> can you? <!here> anyone else?","thread_ts":"1772449500.000600"});
    let answer = json!({"type":"message","user":"U0SAM","ts":"1772450400.000800","text":"Yes, by noon.","thread_ts":"1772449500.000600"});
    let thanks = json!({"type":"message","user":"U0PRIYA","ts":"1772450700.000900","text":"Thanks <@U0SAM|sam> and <@U0DAN>.","thread_ts":"1772449500.000600"});
    let tape = Recorded::from(&json!([
        ["search.messages?query=%3C%40U0SAM%3E&sort=timestamp&sort_dir=desc&count=100&page=1", {"ok":true,"messages":{"matches":[
            {"type":"message","user":"U0DAN","ts":"1772449800.000700","text":"<@U0SAM> can you? <!here> anyone else?","channel":{"id":"C0FIELD","is_channel":true}}
        ],"paging":{"count":100,"total":1,"page":1,"pages":1}}}],
        ["conversations.replies?channel=C0FIELD&ts=1772449800.000700&limit=100", {"ok":true,"messages":[parent, mention, answer, thanks],"response_metadata":{"next_cursor":""}}],
    ]));
    let page = read_all(slack("mentions"), &tape, &cursor());
    assert!(tape.0.borrow().is_empty());
    let thread = "C0FIELD/1772449500.000600";
    assert_eq!(
        json!(said(&page.events)),
        json!({
            // `@here` names nobody; the mention names you.
            "C0FIELD/1772449800.000700": {"thread": thread, "channel": "C0FIELD", "from": "U0DAN", "to": ["U0SAM"], "mine": false},
            "C0FIELD/1772450400.000800": {"thread": thread, "channel": "C0FIELD", "from": "U0SAM", "to": [], "mine": true},
            "C0FIELD/1772450700.000900": {"thread": thread, "channel": "C0FIELD", "from": "U0PRIYA", "to": ["U0SAM", "U0DAN"], "mine": false},
        }),
        "the question before the mention is not read"
    );
    assert_eq!(page.next.position, "1772450700.000900");
}

// ---------------------------------------------------------------------------
// #136: the exceptions to a repeating event. Every id and title is invented.

fn weekly() -> Json {
    json!({"id":"weekly","summary":"Weekly planning","organizer":{"email":"ann"},
        "start":{"dateTime":"2026-02-02T15:00:00Z","timeZone":"Europe/London"},
        "recurrence":["EXDATE;TZID=Europe/London:20260323T150000","RRULE:FREQ=WEEKLY;BYDAY=MO"],
        "updated":TS})
}
fn read(kind: Kind, from: &Cursor, tape: Vec<(&'static str, Json)>) -> kernel::api::Page {
    let t = Tape(RefCell::new(tape));
    let page = Reader::new(config(kind), &t, NOW).read(from).unwrap();
    assert!(t.0.borrow().is_empty());
    page
}
fn text<'e>(e: &'e kernel::nouns::Event, field: &str) -> Option<&'e str> {
    e.fields.get(field).and_then(Value::as_text)
}

#[test]
fn a_google_series_keeps_its_excluded_cancelled_and_moved_sittings() {
    let page = read(
        Kind::Calendar,
        &cursor(),
        vec![(
            "/calendars/box/events?showDeleted=true",
            json!({"items":[
                // Google gives a cancelled sitting only these fields.
                {"id":"weekly_20260330T140000Z","status":"cancelled","recurringEventId":"weekly",
                 "originalStartTime":{"dateTime":"2026-03-30T15:00:00+01:00","timeZone":"Europe/London"}},
                // The first sitting, changed in place: its organiser, start and title are
                // the series' own.
                {"id":"weekly_20260202T150000Z","summary":"Weekly planning","organizer":{"email":"ann"},
                 "recurringEventId":"weekly","location":"Room 4","start":{"dateTime":"2026-02-02T15:00:00Z"},
                 "originalStartTime":{"dateTime":"2026-02-02T15:00:00Z"},"updated":TS},
                {"id":"weekly_20260406T140000Z","summary":"Weekly planning","organizer":{"email":"ann"},
                 "recurringEventId":"weekly","start":{"dateTime":"2026-04-07T11:00:00+01:00"},
                 "originalStartTime":{"dateTime":"2026-04-06T15:00:00+01:00"},"updated":TS},
                {"id":"gone","status":"cancelled"},
                weekly(),
            ],"nextSyncToken":"one"}),
        )],
    );
    let of = |native: &str| {
        page.events
            .iter()
            .find(|e| {
                let seen: Json = serde_json::from_str(text(e, "seen_via").unwrap()).unwrap();
                seen[0]["native_id"] == native
            })
            .unwrap_or_else(|| panic!("{native}: {:#?}", page.events))
    };
    let series = of("weekly");
    assert_eq!(text(series, "exdates"), Some(r#"["2026-03-23T15:00:00Z"]"#));
    assert_eq!(text(series, "time_zone"), Some("Europe/London"));

    let cancelled = of("weekly_20260330T140000Z");
    assert!(cancelled.deleted);
    assert_eq!(cancelled.kind.as_str(), "event");
    assert_eq!(text(cancelled, "series_id"), Some("weekly"));
    assert_eq!(
        text(cancelled, "original_start"),
        Some("2026-03-30T14:00:00Z")
    );
    let moved = of("weekly_20260406T140000Z");
    assert!(!moved.deleted);
    assert_eq!(text(moved, "start"), Some("2026-04-07T10:00:00Z"));
    assert_eq!(text(moved, "series_id"), Some("weekly"));
    assert_eq!(text(moved, "original_start"), Some("2026-04-06T14:00:00Z"));

    let first = of("weekly_20260202T150000Z");
    assert_ne!(
        first.id, series.id,
        "a sitting changed in place is not taken for its series"
    );
    assert_eq!(
        series.content_key.as_deref(),
        Some(r#"["event","ann","2026-02-02T15:00Z","weekly planning"]"#)
    );
    let gone = of("gone");
    assert!(gone.deleted && text(gone, "series_id").is_none());
}

/// A calendar read before its exceptions were kept had its cancelled sittings dropped, and
/// a sync from that token does not send them again: it is read whole, once.
#[test]
fn a_google_calendar_read_before_exceptions_were_kept_is_read_whole_once() {
    struct Asked(RefCell<Vec<String>>);
    impl Transport for Asked {
        fn send(&self, r: Request) -> Result<Response, String> {
            self.0.borrow_mut().push(r.url);
            Ok(Response {
                status: 200,
                bytes: json!({"items":[],"nextSyncToken":"new"})
                    .to_string()
                    .into_bytes(),
                ..Default::default()
            })
        }
    }
    let asked = Asked(RefCell::default());
    let mut at = cursor();
    at.position = "old".into();
    for _ in 0..3 {
        at = Reader::new(config(Kind::Calendar), &asked, NOW)
            .read(&at)
            .unwrap()
            .next;
    }
    let tokens: Vec<bool> = asked
        .0
        .borrow()
        .iter()
        .map(|url| url.contains("syncToken="))
        .collect();
    assert_eq!(tokens, [false, true, true], "{asked:?}", asked = asked.0);
    assert!(asked.0.borrow()[1].ends_with("syncToken=new"));
}

/// A weekly meeting as Microsoft lists it: a pattern, a Windows zone, no exceptions.
fn microsoft_weekly() -> Json {
    json!({"id":"w=","type":"seriesMaster","subject":"Weekly planning","isCancelled":false,
        "organizer":{"emailAddress":{"address":"ann"}},"lastModifiedDateTime":TS,
        "originalStartTimeZone":"GMT Standard Time",
        "start":{"dateTime":"2026-02-02T15:00:00.0000000","timeZone":"UTC"},
        "recurrence":{"pattern":{"type":"weekly","interval":1,"daysOfWeek":["monday"],"firstDayOfWeek":"sunday"},
                      "range":{"type":"noEnd","startDate":"2026-02-02","endDate":"0001-01-01"}}})
}
fn with(mut item: Json, more: Json) -> Json {
    for (name, value) in more.as_object().unwrap() {
        item[name] = value.clone();
    }
    item
}
const LISTED: &str = "/calendars/box/events";
/// The one request for a series: its id as a path, and what it adds to the list.
const ASKED: &str = "/me/calendars/box/events/w%3D?$select=";

/// Microsoft's list of a calendar leaves the exceptions out. One more request for a
/// series gives the days of its cancelled sittings and each changed sitting.
#[test]
fn a_microsoft_series_keeps_its_cancelled_and_moved_sittings() {
    let changed = |id: &str, original: &str, start: &str| {
        json!({"id":id,"type":"exception","subject":"Weekly planning","isCancelled":false,
            "organizer":{"emailAddress":{"address":"ann"}},"lastModifiedDateTime":TS,
            "originalStart":original,"start":{"dateTime":start,"timeZone":"UTC"}})
    };
    let page = read(
        Kind::GraphCalendar,
        &cursor(),
        vec![
            (LISTED, json!({"value":[microsoft_weekly()]})),
            (
                ASKED,
                json!({"id":"w=","cancelledOccurrences":["OID.w=.2026-03-30"],"exceptionOccurrences":[
                    // The first sitting, changed in place.
                    changed("first","2026-02-02T15:00:00Z","2026-02-02T15:00:00.0000000"),
                    changed("moved","2026-04-06T14:00:00Z","2026-04-07T10:00:00.0000000"),
                    with(changed("off","2026-04-13T14:00:00Z","2026-04-13T14:00:00.0000000"),
                         json!({"isCancelled":true})),
                ]}),
            ),
        ],
    );
    assert_eq!(page.events.len(), 4, "{:#?}", page.events);
    let of = |native: &str| {
        page.events
            .iter()
            .find(|e| {
                let seen: Json = serde_json::from_str(text(e, "seen_via").unwrap()).unwrap();
                seen[0]["native_id"] == native
            })
            .unwrap_or_else(|| panic!("{native}: {:#?}", page.events))
    };
    let series = of("w=");
    assert_eq!(text(series, "exdates"), Some(r#"["2026-03-30"]"#));
    assert_eq!(text(series, "time_zone"), Some("Europe/London"));
    assert_eq!(text(series, "series_id"), None);
    for (native, original) in [
        ("first", "2026-02-02T15:00:00Z"),
        ("moved", "2026-04-06T14:00:00Z"),
        ("off", "2026-04-13T14:00:00Z"),
    ] {
        assert_eq!(text(of(native), "series_id"), Some("w="), "{native}");
        assert_eq!(text(of(native), "original_start"), Some(original));
    }
    assert_eq!(text(of("moved"), "start"), Some("2026-04-07T10:00:00Z"));
    assert_eq!(text(of("off"), "status"), Some("cancelled"));
    assert_ne!(of("first").id, series.id);
    assert_eq!(
        series.content_key.as_deref(),
        Some(r#"["event","ann","2026-02-02T15:00Z","weekly planning"]"#)
    );
}

/// Microsoft names a cancelled sitting by a day and does not say in which zone. Monday at
/// 09:00 in Auckland is Sunday in UTC: whichever it means, that sitting is off.
#[test]
fn a_microsoft_sitting_cancelled_by_its_day_is_off_by_its_own_day_and_the_utc_one() {
    for (day, off) in [
        ("2026-03-23", r#"["2026-03-23","2026-03-24"]"#),
        ("2026-03-22", r#"["2026-03-22","2026-03-23"]"#),
    ] {
        let page = read(
            Kind::GraphCalendar,
            &cursor(),
            vec![
                (
                    LISTED,
                    json!({"value":[with(microsoft_weekly(), json!({
                        "originalStartTimeZone":"New Zealand Standard Time",
                        "start":{"dateTime":"2026-03-01T20:00:00.0000000","timeZone":"UTC"}}))]}),
                ),
                (
                    ASKED,
                    json!({"cancelledOccurrences":[format!("OID.w=.{day}")],"exceptionOccurrences":[]}),
                ),
            ],
        );
        assert_eq!(text(&page.events[0], "exdates"), Some(off), "{day}");
        assert_eq!(text(&page.events[0], "time_zone"), Some("Pacific/Auckland"));
    }
}

/// A series is asked for only if a later sitting can be read from it: not one that has
/// ended, is cancelled, is all day, repeats by month, or is in a zone with no known name.
/// Those do not say their exceptions are known. The tape holds no second reply, so a
/// request fails the test.
#[test]
fn a_microsoft_series_with_no_later_sitting_to_read_is_not_asked_for() {
    let range = |range: Json| {
        let mut recurrence = microsoft_weekly()["recurrence"].clone();
        recurrence["range"] = range;
        json!({ "recurrence": recurrence })
    };
    for (why, more) in [
        (
            "ended",
            range(json!({"type":"endDate","startDate":"2025-02-03","endDate":"2025-12-29"})),
        ),
        ("cancelled", json!({"isCancelled":true})),
        ("all day", json!({"isAllDay":true})),
        (
            "monthly",
            json!({"recurrence":{"pattern":{"type":"absoluteMonthly","interval":1,"dayOfMonth":2},
                                 "range":{"type":"noEnd","startDate":"2026-02-02"}}}),
        ),
        (
            "custom zone",
            json!({"originalStartTimeZone":"tzone://Microsoft/Custom"}),
        ),
    ] {
        let page = read(
            Kind::GraphCalendar,
            &cursor(),
            vec![(LISTED, json!({"value":[with(microsoft_weekly(), more)]}))],
        );
        assert_eq!(page.events.len(), 1, "{why}");
        assert!(text(&page.events[0], "recurrence").is_some(), "{why}");
        assert_eq!(text(&page.events[0], "exdates"), None, "{why}");
    }
    // Its last day is still to come: it is asked for.
    let ends = range(json!({"type":"endDate","startDate":"2025-02-03","endDate":"2026-01-05"}));
    let page = read(
        Kind::GraphCalendar,
        &cursor(),
        vec![
            (LISTED, json!({"value":[with(microsoft_weekly(), ends)]})),
            (
                ASKED,
                json!({"cancelledOccurrences":[],"exceptionOccurrences":[]}),
            ),
        ],
    );
    assert_eq!(text(&page.events[0], "exdates"), Some("[]"));
}

/// An answer that may leave a sitting out does not say the exceptions are known.
#[test]
fn a_microsoft_series_whose_exceptions_are_not_all_read_says_so() {
    for (why, answer) in [
        (
            "no cancelled sittings given",
            json!({"exceptionOccurrences":[]}),
        ),
        (
            "no changed sittings given",
            json!({"cancelledOccurrences":[]}),
        ),
        (
            "more changed sittings to fetch",
            json!({"cancelledOccurrences":[],"exceptionOccurrences":[],
                   "exceptionOccurrences@odata.nextLink":"https://example.com/more"}),
        ),
        (
            "a cancelled sitting with no day",
            json!({"cancelledOccurrences":["OID.w="],"exceptionOccurrences":[]}),
        ),
        (
            "a changed sitting with no place",
            json!({"cancelledOccurrences":[],"exceptionOccurrences":[
                {"id":"moved","subject":"Weekly planning","start":{"dateTime":"2026-04-07T10:00:00Z"}}]}),
        ),
    ] {
        let page = read(
            Kind::GraphCalendar,
            &cursor(),
            vec![
                (LISTED, json!({"value":[microsoft_weekly()]})),
                (ASKED, answer),
            ],
        );
        assert!(text(&page.events[0], "recurrence").is_some(), "{why}");
        assert_eq!(text(&page.events[0], "exdates"), None, "{why}");
    }
}

/// Microsoft does not report a deleted event: its list leaves it out. A series that was
/// there at the last read and is not now, in the list or when asked for, is deleted.
#[test]
fn a_microsoft_series_no_longer_listed_is_deleted() {
    struct Calendar(RefCell<Vec<(u16, Json)>>);
    impl Transport for Calendar {
        fn send(&self, _: Request) -> Result<Response, String> {
            let (status, body) = self.0.borrow_mut().remove(0);
            Ok(Response {
                status,
                bytes: body.to_string().into_bytes(),
                ..Default::default()
            })
        }
    }
    let known = json!({"cancelledOccurrences":[],"exceptionOccurrences":[]});
    let listed = || (200, json!({"value":[microsoft_weekly()]}));
    let read = |from: &Cursor, tape: Vec<(u16, Json)>| {
        let t = Calendar(RefCell::new(tape));
        let page = Reader::new(config(Kind::GraphCalendar), &t, NOW)
            .read(from)
            .unwrap();
        assert!(t.0.borrow().is_empty());
        page
    };
    let held = read(&cursor(), vec![listed(), (200, known.clone())]);
    assert_eq!(held.events.len(), 1);
    let again = read(&held.next, vec![listed(), (200, known)]);
    assert!(again.events.iter().all(|e| !e.deleted));

    // One that has ended is still listed, and only not asked for any more.
    let mut ended = microsoft_weekly();
    ended["recurrence"]["range"] =
        json!({"type":"endDate","startDate":"2025-02-03","endDate":"2025-12-29"});
    let page = read(&again.next, vec![(200, json!({"value":[ended]}))]);
    assert_eq!(page.events.len(), 1);
    assert!(!page.events[0].deleted, "it has ended, not gone");

    for (how, tape) in [
        ("not listed", vec![(200, json!({"value":[]}))]),
        ("gone when asked for", vec![listed(), (404, json!({}))]),
    ] {
        let page = read(&again.next, tape);
        let [gone] = page.events.as_slice() else {
            panic!("{how}: {:#?}", page.events);
        };
        assert!(gone.deleted, "{how}");
        assert!(text(gone, "seen_via").unwrap().contains(r#""w=""#), "{how}");
        // It is said once.
        assert!(
            read(&page.next, vec![(200, json!({"value":[]}))])
                .events
                .is_empty()
        );
    }
}
