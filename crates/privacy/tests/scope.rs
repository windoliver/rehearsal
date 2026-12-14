//! Scope (package 2.1, sentences 7 and 12; design §08 defaults "Scope", §04 "Source"):
//! block rules first, then the allow-list; in a mixed thread only allowed authors are
//! read; a work source is off until you enable it; a sensitive source is never read by
//! hand-off. Every name here is invented.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::nouns::{Event, SourceId, Time, Value};
use privacy::{Book, Effect, Marks, On, Route, Rule, Verdict};
use store::Db;

fn t(s: &str) -> Time {
    Time::parse(s).unwrap()
}

fn db(name: &str) -> Db {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("privacy")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    Db::create(&dir).unwrap()
}

/// A message in the envelope of section 10.
fn message(from: &str, to: &[&str], thread: &str, from_self: bool) -> Event {
    let mut fields = BTreeMap::new();
    fields.insert("sender_id".into(), Value::Text(from.into()));
    fields.insert(
        "recipients".into(),
        Value::Text(serde_json::json!({ "to": to, "cc": [] }).to_string()),
    );
    fields.insert("thread_id".into(), Value::Text(thread.into()));
    fields.insert("is_from_self".into(), Value::Bool(from_self));
    fields.insert("body_text".into(), Value::Text("invented".into()));
    Event::draft("message", t("2026-12-08T10:00:00Z"), vec![], fields)
}

fn person(handle: &str) -> Rule {
    Rule::new(On::Person, handle)
}

fn channel(id: &str) -> Rule {
    Rule::new(On::Channel, id)
}

const MAIL: &str = "mail";
const ME: &str = "me@example.com";
const MAYA: &str = "maya@example.org";
const BOB: &str = "bob@example.net";

fn source(book: &Book) -> SourceId {
    let id = SourceId::new(MAIL);
    book.add(&id, Marks::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    id
}

#[test]
fn with_no_allow_list_nothing_is_read() {
    let db = db("empty");
    let book = Book::open(&db).unwrap();
    let mail = source(&book);
    let scope = book.get(&mail).unwrap().unwrap();
    assert_eq!(
        scope.judge(&message(MAYA, &[ME], "t1", false)),
        Verdict::OutOfScope
    );
}

#[test]
fn an_allowed_author_is_read_and_another_in_the_same_thread_is_not() {
    let db = db("mixed");
    let book = Book::open(&db).unwrap();
    let mail = source(&book);
    book.allow(&mail, &person("Maya@Example.org")).unwrap();
    let scope = book.get(&mail).unwrap().unwrap();

    assert_eq!(
        scope.judge(&message(MAYA, &[ME, BOB], "t1", false)),
        Verdict::Read
    );
    // Bob writes in the same thread: he is not on the allow-list.
    assert_eq!(
        scope.judge(&message(BOB, &[ME, MAYA], "t1", false)),
        Verdict::OutOfScope
    );
    // What you send is read when it goes to someone allowed, and not otherwise.
    assert_eq!(
        scope.judge(&message(ME, &[MAYA], "t1", true)),
        Verdict::Read
    );
    assert_eq!(
        scope.judge(&message(ME, &[BOB], "t2", true)),
        Verdict::OutOfScope
    );
}

#[test]
fn an_allowed_channel_is_read_whoever_writes_in_it() {
    let db = db("channel");
    let book = Book::open(&db).unwrap();
    let mail = source(&book);
    book.allow(&mail, &channel("team-room")).unwrap();
    let scope = book.get(&mail).unwrap().unwrap();
    assert_eq!(
        scope.judge(&message(BOB, &[ME], "team-room", false)),
        Verdict::Read
    );
    assert_eq!(
        scope.judge(&message(BOB, &[ME], "elsewhere", false)),
        Verdict::OutOfScope
    );
}

/// A chat message: its own thread inside a channel (#130).
fn chat(from: &str, thread: &str, channel: &str) -> Event {
    let mut e = message(from, &[], thread, false);
    e.fields
        .insert("channel_id".into(), Value::Text(channel.into()));
    e
}

#[test]
fn a_channel_rule_reads_and_blocks_every_thread_of_a_chat_channel() {
    let db = db("chat-channel");
    let book = Book::open(&db).unwrap();
    let chat_source = source(&book);
    book.allow(&chat_source, &channel("C0CEDAR")).unwrap();
    let scope = book.get(&chat_source).unwrap().unwrap();
    let reply = chat(MAYA, "C0CEDAR/1772445600.000100", "C0CEDAR");
    assert_eq!(scope.judge(&reply), Verdict::Read);
    assert_eq!(
        scope.judge(&chat(MAYA, "C0OTHER/1772445600.000100", "C0OTHER")),
        Verdict::OutOfScope
    );
    // A rule may still name one thread.
    book.allow(&chat_source, &channel("C0OTHER/1772445600.000100"))
        .unwrap();
    let scope = book.get(&chat_source).unwrap().unwrap();
    assert_eq!(
        scope.judge(&chat(MAYA, "C0OTHER/1772445600.000100", "C0OTHER")),
        Verdict::Read
    );

    book.allow(&chat_source, &Rule::new(On::All, "")).unwrap();
    book.block(&chat_source, &channel("C0CEDAR")).unwrap();
    let scope = book.get(&chat_source).unwrap().unwrap();
    assert_eq!(scope.judge(&reply), Verdict::Blocked);
}

#[test]
fn block_rules_come_first_and_always_win() {
    let db = db("block");
    let book = Book::open(&db).unwrap();
    let mail = source(&book);
    book.allow(&mail, &Rule::new(On::All, "")).unwrap();
    book.allow(&mail, &person(BOB)).unwrap();
    book.block(&mail, &person(BOB)).unwrap();
    book.block(&mail, &channel("health")).unwrap();
    let scope = book.get(&mail).unwrap().unwrap();

    // Allowed by two rules, blocked by one: blocked.
    assert_eq!(
        scope.judge(&message(BOB, &[ME], "t1", false)),
        Verdict::Blocked
    );
    // Blocked as a recipient of what you send, too.
    assert_eq!(
        scope.judge(&message(ME, &[BOB], "t1", true)),
        Verdict::Blocked
    );
    // A blocked channel, whoever writes.
    assert_eq!(
        scope.judge(&message(MAYA, &[ME], "health", false)),
        Verdict::Blocked
    );
    // Everything else is allowed by `all`.
    assert_eq!(
        scope.judge(&message(MAYA, &[ME], "t1", false)),
        Verdict::Read
    );

    // Taking the block rule away lets Bob back in.
    book.remove(&mail, Effect::Block, &person(BOB)).unwrap();
    let scope = book.get(&mail).unwrap().unwrap();
    assert_eq!(
        scope.judge(&message(BOB, &[ME], "t1", false)),
        Verdict::Read
    );
}

#[test]
fn a_work_source_is_off_until_you_enable_it_and_a_sensitive_one_is_never_read_by_hand_off() {
    let db = db("marks");
    let book = Book::open(&db).unwrap();
    let now = t("2026-12-01T00:00:00Z");
    let work = SourceId::new("work-chat");
    let health = SourceId::new("health-mail");
    let home = SourceId::new("home-mail");
    book.add(
        &work,
        Marks {
            work: true,
            sensitive: false,
        },
        now,
    )
    .unwrap();
    book.add(
        &health,
        Marks {
            work: false,
            sensitive: true,
        },
        now,
    )
    .unwrap();
    book.add(&home, Marks::default(), now).unwrap();

    let get = |s: &SourceId| book.get(s).unwrap().unwrap();
    assert!(!get(&work).enabled, "a work source starts off");
    assert!(get(&work).may_read(Route::Direct).is_err());
    assert!(get(&work).may_read(Route::Handoff).is_err());
    assert!(get(&home).enabled);
    assert!(get(&home).may_read(Route::Handoff).is_ok());

    book.enable(&work, true).unwrap();
    assert!(get(&work).may_read(Route::Direct).is_ok());
    assert!(get(&work).may_read(Route::Handoff).is_ok());

    assert!(get(&health).may_read(Route::Direct).is_ok());
    let refused = get(&health).may_read(Route::Handoff).unwrap_err();
    assert!(refused.contains("sensitive"), "{refused}");

    // Marking a source as work later turns it off until you enable it again.
    book.mark(
        &home,
        Marks {
            work: true,
            sensitive: false,
        },
    )
    .unwrap();
    assert!(!get(&home).enabled);

    // Off is off, by any route.
    book.enable(&health, false).unwrap();
    assert!(get(&health).may_read(Route::Direct).is_err());

    // The book lists every source with what it holds; a second open sees the same.
    let again = Book::open(&db).unwrap();
    let names: Vec<String> = again
        .list()
        .unwrap()
        .into_iter()
        .map(|s| s.source.to_string())
        .collect();
    assert_eq!(names, ["health-mail", "home-mail", "work-chat"]);
}

#[test]
fn adding_a_source_twice_keeps_the_first_and_rules_need_a_known_source() {
    let db = db("twice");
    let book = Book::open(&db).unwrap();
    let mail = source(&book);
    book.allow(&mail, &person(MAYA)).unwrap();
    // Adding again changes nothing: the marks, the rules and the switch stay.
    book.add(
        &mail,
        Marks {
            work: true,
            sensitive: true,
        },
        t("2026-12-02T00:00:00Z"),
    )
    .unwrap();
    let scope = book.get(&mail).unwrap().unwrap();
    assert!(!scope.marks.work && scope.enabled);
    assert_eq!(scope.allow, vec![person(MAYA)]);

    let unknown = SourceId::new("nowhere");
    assert!(book.allow(&unknown, &person(MAYA)).is_err());
    assert!(book.get(&unknown).unwrap().is_none());
}

#[test]
fn a_change_as_scope_sends_it_is_applied_and_the_source_after_it_comes_back() {
    let db = db("changes");
    let book = Book::open(&db).unwrap();
    let apply = |json: serde_json::Value| {
        let change: privacy::Change = serde_json::from_value(json).unwrap();
        book.apply(&change, t("2026-12-01T00:00:00Z"))
    };
    let added =
        apply(serde_json::json!({"action": "add", "source": "team", "work": true})).unwrap();
    assert!(added.marks.work && !added.enabled);
    apply(serde_json::json!({"action": "enable", "source": "team"})).unwrap();
    apply(serde_json::json!({"action": "allow", "source": "team", "on": "all"})).unwrap();
    let after = apply(serde_json::json!({
        "action": "block", "source": "team", "on": "person", "value": "Bob@Example.net",
    }))
    .unwrap();
    assert!(after.enabled);
    assert_eq!(after.block, vec![person(BOB)]);
    assert_eq!(
        after.judge(&message(BOB, &[ME], "t", false)),
        Verdict::Blocked
    );
    assert_eq!(
        after.judge(&message(MAYA, &[ME], "t", false)),
        Verdict::Read
    );
    let after = apply(serde_json::json!({
        "action": "remove", "source": "team", "effect": "block", "on": "person", "value": BOB,
    }))
    .unwrap();
    assert!(after.block.is_empty());
    let off = apply(serde_json::json!({"action": "disable", "source": "team"})).unwrap();
    assert!(!off.enabled);
    assert!(apply(serde_json::json!({"action": "enable", "source": "nowhere"})).is_err());
}

#[test]
fn registering_an_export_cannot_reopen_or_widen_an_existing_source() {
    let db = db("export-scope");
    let book = Book::open(&db).unwrap();
    let mail = SourceId::new("mail");
    let now = t("2026-12-08T10:00:00Z");
    assert!(book.add_export(&mail, now).unwrap());
    assert!(book.get(&mail).unwrap().unwrap().may_keep_archive());
    book.remove(&mail, Effect::Allow, &Rule::new(On::All, ""))
        .unwrap();
    book.allow(&mail, &person("one@example.org")).unwrap();
    let restricted = book.get(&mail).unwrap().unwrap();
    assert!(!restricted.may_keep_archive());
    assert!(!book.add_export(&mail, now).unwrap());
    assert_eq!(book.get(&mail).unwrap().unwrap(), restricted);
}
