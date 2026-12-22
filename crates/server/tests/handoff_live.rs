use kernel::nouns::{SourceId, Time};
use privacy::{Book, Marks, On, Rule};
use server::live::handoff::{arguments, attempt};
use store::Db;

#[test]
fn launch_is_narrow_attended_throttled_and_sensitive_safe() {
    let args = arguments("mcp__gmail__get_message").unwrap();
    assert_eq!(&args[..2], ["-p", "/rehearsal:sync"]);
    let flag = |k: &str| args[args.iter().position(|s| s == k).unwrap() + 1].as_str();
    assert_eq!(flag("--permission-prompts"), "none");
    assert_eq!(
        flag("--allowedTools"),
        "mcp__gmail__get_message,mcp__plugin_rehearsal_rehearsal__get_scope,mcp__plugin_rehearsal_rehearsal__ingest_records"
    );
    assert_eq!(flag("--tools"), "");
    assert_eq!(flag("--permission-mode"), "dontAsk");
    for unsafe_name in [
        "Read",
        "Bash",
        "mcp__gmail__send_message",
        "mcp__gmail__get_message,Edit",
        "mcp__fs__read_file",
    ] {
        assert!(arguments(unsafe_name).is_err());
    }
    let root = std::env::temp_dir().join(format!("handoff-live-{}", std::process::id()));
    let db = Db::create(&root).unwrap();
    let book = Book::open(&db).unwrap();
    let id = SourceId::new("office");
    book.add(&id, Marks::default(), Time(1)).unwrap();
    book.allow(&id, &Rule::new(On::All, "")).unwrap();
    let denied = || panic!("unexpected launch");
    assert!(!attempt(&db, &id, Time(5), false, denied).unwrap());
    assert!(
        attempt(&db, &id, Time(5), true, || {
            assert!(!attempt(&db, &id, Time(1900), true, denied)?);
            Ok(())
        })
        .unwrap()
    );
    drop(db);
    let db = Db::open(&root).unwrap();
    assert!(!attempt(&db, &id, Time(1804), true, denied).unwrap());
    server::settings::set(&root, "handoff.unattended", "on").unwrap();
    assert!(attempt(&db, &id, Time(1805), false, || Ok(())).unwrap());
    Book::open(&db)
        .unwrap()
        .mark(
            &id,
            Marks {
                work: false,
                sensitive: true,
            },
        )
        .unwrap();
    assert!(!attempt(&db, &id, Time(4000), true, denied).unwrap());
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_slack_history_tool_brings_its_thread_reader_and_nothing_that_writes() {
    let allowed = |read: &str| {
        let args = arguments(read).unwrap();
        args[args.iter().position(|s| s == "--allowedTools").unwrap() + 1].clone()
    };
    let rest = "mcp__plugin_rehearsal_rehearsal__get_scope,mcp__plugin_rehearsal_rehearsal__ingest_records";
    assert_eq!(
        allowed("mcp__slack__conversations_history"),
        format!("mcp__slack__conversations_history,mcp__slack__conversations_replies,{rest}")
    );
    assert_eq!(
        allowed("mcp__slack__slack_get_channel_history"),
        format!(
            "mcp__slack__slack_get_channel_history,mcp__slack__slack_get_thread_replies,{rest}"
        )
    );
    assert_eq!(
        allowed("mcp__gmail__list_messages"),
        format!("mcp__gmail__list_messages,{rest}")
    );
    for write in [
        "mcp__slack__slack_reply_to_thread",
        "mcp__slack__conversations_add_message",
        "mcp__slack__conversations_replies",
    ] {
        assert!(arguments(write).is_err(), "{write}");
    }
}

#[test]
fn gmail_on_claude_ai_brings_its_thread_reader_and_refuses_its_other_tools() {
    let args = arguments("mcp__claude_ai_Gmail__search_threads").unwrap();
    let flag = |k: &str| args[args.iter().position(|s| s == k).unwrap() + 1].as_str();
    assert_eq!(
        flag("--allowedTools"),
        "mcp__claude_ai_Gmail__search_threads,mcp__claude_ai_Gmail__get_thread,mcp__claude_ai_Gmail__get_message,mcp__plugin_rehearsal_rehearsal__get_scope,mcp__plugin_rehearsal_rehearsal__ingest_records"
    );
    assert_eq!(flag("--tools"), "");
    assert_eq!(flag("--permission-mode"), "dontAsk");
    assert_eq!(flag("--permission-prompts"), "none");
    // Its message waits for the connector, so it is not among the arguments.
    assert_eq!(flag("--input-format"), "stream-json");
    assert!(!args.iter().any(|a| a == "/rehearsal:sync"), "{args:?}");
    // Refused even where your own Claude Code settings allow the whole connector.
    let refused: Vec<&str> = flag("--disallowedTools").split(',').collect();
    for tool in [
        "send_message",
        "reply",
        "forward",
        "create_draft",
        "update_draft",
        "delete_draft",
        "label_thread",
        "label_message",
        "create_label",
        "delete_label",
        "trash_thread",
        "trash_message",
        "mark_thread_spam",
        "download_gmail_attachment",
    ] {
        let tool = format!("mcp__claude_ai_Gmail__{tool}");
        assert!(refused.contains(&tool.as_str()), "{tool}");
        assert!(arguments(&tool).is_err(), "{tool}");
    }
    for read in ["search_threads", "get_thread", "get_message"] {
        assert!(!refused.contains(&format!("mcp__claude_ai_Gmail__{read}").as_str()));
    }
}

#[test]
fn personal_sign_in_binds_the_callback_and_requests_one_read_grant() {
    use sources::live::{Config, Kind};
    for kind in [
        Kind::Gmail,
        Kind::Calendar,
        Kind::GraphMail,
        Kind::GraphCalendar,
        Kind::Teams,
    ] {
        let config = Config {
            kind,
            client_id: "invented".into(),
            ..Default::default()
        };
        let u = server::live::oauth::authorization(
            &config,
            "http://127.0.0.1:1234",
            "challenge",
            "state",
        );
        let p = u.query_pairs().collect::<std::collections::HashMap<_, _>>();
        assert_eq!(p["scope"], kind.scope());
        assert_eq!(p["state"], "state");
        assert_eq!(p["code_challenge_method"], "S256");
        assert_eq!(p["redirect_uri"], "http://127.0.0.1:1234");
    }
}
