//! Issue #49, option 1: the kernel declares the record types the importers write
//! (`message`, `event`, `transaction`, `document`) as a base schema. A pack names them in
//! `on`, `emits` and `governs` without owning them, and cannot declare one itself.
//!
//! The packs here are invented and written to a scratch folder per test.

use std::fs;
use std::path::{Path, PathBuf};

use kernel::nouns::{EventType, Value};
use kernel::schema::{Pack, load_pack};

const MANIFEST: &str =
    "pack: fx\nversion: 0.1.0\nkernel: \">=1.0 <2.0\"\npurpose: test the record types\n";

const PERSON: &str = "kind: fx/person\nversion: 1\nabout: someone you write to\nkeys: [email]\n";

/// Answers a message with a message of its own, at a stated rate, an hour later.
const REPLY: &str = "\
behaviour: fx/reply-v1
kind: fx/person
about: answers a message at a stated rate, an hour later
governs: {event: message}
form: base_rate
form_version: \"1\"
grounding: fitted
backtest: fixtures only
on: [message]
emits: [message]
params: {rate: 0.6, after: 1, unit: hours}
";

/// Write a pack into a fresh scratch folder: `files` are (path in the pack, text).
fn pack(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("record-types")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn loads(dir: &Path, uses: &[&Pack]) -> Pack {
    load_pack(dir, uses).unwrap_or_else(|e| panic!("{} does not load: {e}", dir.display()))
}

fn reasons(dir: &Path) -> String {
    match load_pack(dir, &[]) {
        Ok(_) => panic!("{} loaded, and it should not", dir.display()),
        Err(e) => e.reasons.join("\n"),
    }
}

#[test]
fn a_behaviour_reacts_to_emits_and_governs_message() {
    let dir = pack(
        "governs-message",
        &[
            ("pack.yaml", MANIFEST),
            ("kinds/person.yaml", PERSON),
            ("behaviours/reply.yaml", REPLY),
        ],
    );
    let pack = loads(&dir, &[]);
    // The pack does not own the record types; its full schema holds them.
    assert!(pack.schema.event_types.is_empty());
    for record in ["message", "event", "transaction", "document"] {
        assert!(
            pack.full.event_types.contains_key(&EventType::new(record)),
            "{record} is not in the full schema"
        );
    }
}

#[test]
fn a_kind_cannot_declare_a_record_type() {
    let kind = format!("{PERSON}events:\n  message:\n    version: 1\n    about: mine\n");
    let dir = pack(
        "declares-message",
        &[("pack.yaml", MANIFEST), ("kinds/person.yaml", &kind)],
    );
    let why = reasons(&dir);
    assert!(
        why.contains("event type message is a record type the kernel declares"),
        "{why}"
    );
}

#[test]
fn a_record_type_carries_the_fields_of_the_envelope_and_no_others() {
    let wait = "choice: fx/wait\nfor: fx/person\nchange: nothing\n";
    let nudge = |field: &str| {
        format!(
            "choice: fx/nudge\nfor: fx/person\nchange:\n  inject:\n    - event: message\n      fields: {{{field}: x}}\n"
        )
    };
    let ok = nudge("body_text");
    let dir = pack(
        "inject-message",
        &[
            ("pack.yaml", MANIFEST),
            ("kinds/person.yaml", PERSON),
            ("behaviours/reply.yaml", REPLY),
            ("choices/wait.yaml", wait),
            ("choices/nudge.yaml", &ok),
        ],
    );
    loads(&dir, &[]);

    let bad = nudge("colour");
    let dir = pack(
        "inject-message-colour",
        &[
            ("pack.yaml", MANIFEST),
            ("kinds/person.yaml", PERSON),
            ("behaviours/reply.yaml", REPLY),
            ("choices/wait.yaml", wait),
            ("choices/nudge.yaml", &bad),
        ],
    );
    let why = reasons(&dir);
    assert!(why.contains("message has no field `colour`"), "{why}");
}

#[test]
fn a_pack_that_uses_another_holds_each_record_type_once() {
    let base = loads(
        &pack(
            "uses-base",
            &[("pack.yaml", MANIFEST), ("kinds/person.yaml", PERSON)],
        ),
        &[],
    );
    let manifest = "pack: fy\nversion: 0.1.0\nkernel: \">=1.0 <2.0\"\nuses: [fx]\n";
    let reply = REPLY.replace("fx/reply-v1", "fy/reply-v1");
    let dir = pack(
        "uses-top",
        &[("pack.yaml", manifest), ("behaviours/reply.yaml", &reply)],
    );
    let top = loads(&dir, &[&base]);
    assert!(
        top.full
            .event_types
            .contains_key(&EventType::new("message"))
    );
}

/// A field reads back as the value that was written, and nothing else is a value.
#[test]
fn a_value_reads_back_as_what_was_written() {
    let read = |json: &str| serde_json::from_str::<Value>(json);
    for (json, value) in [
        ("true", Value::Bool(true)),
        ("\"true\"", Value::Text("true".into())),
        ("\"12\"", Value::Text("12".into())),
        ("\"a \\\"b\\\"\"", Value::Text("a \"b\"".into())),
        ("12", Value::Number(12.0)),
        ("-3", Value::Number(-3.0)),
        ("0.25", Value::Number(0.25)),
    ] {
        assert_eq!(read(json).unwrap(), value, "{json}");
    }
    let amount = r#"{"unit":"USD","amount":"0.10"}"#;
    let exact = read(amount).unwrap();
    assert!(matches!(exact, Value::Decimal(_)), "{exact:?}");
    assert_eq!(serde_json::to_string(&exact).unwrap(), amount);
    for json in [
        "null",
        "[1]",
        "{}",
        r#"{"unit":"USD","amount":"1","of":"x"}"#,
    ] {
        assert!(read(json).is_err(), "{json}");
    }
}
