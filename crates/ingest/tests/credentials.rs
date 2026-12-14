//! #129: credentials in record text are found at ingest and replaced by a fixed marker
//! before a record is stored (sentences 1, 2 and 5). The raw item keeps the original.
//!
//! Every credential here is invented. Each is joined from pieces at run time, so no file
//! of the repository holds one in a provider's shape.

mod support;

use ingest::credentials::{FIELD, MARKER, mask, mask_record};
use ingest::{NoHooks, Outcome, hand_in};
use kernel::nouns::Value;
use proptest::prelude::*;
use support::*;

fn key_block(kind: &str, edge: &str) -> String {
    format!("{0}{edge} {kind}PRIVATE KEY{0}", "-----")
}

fn github_token() -> String {
    ["gh", "p_", "FAKEfakeFAKEfakeFAKEfakeFAKEfake0000"].concat()
}

/// One text with one invented credential: what must go, and what must stay.
struct Case {
    kind: &'static str,
    text: String,
    gone: Vec<String>,
    kept: Vec<&'static str>,
}

fn case(kind: &'static str, text: String, gone: &[&str], kept: &[&'static str]) -> Case {
    Case {
        kind,
        text,
        gone: gone.iter().map(|s| (*s).to_owned()).collect(),
        kept: kept.to_vec(),
    }
}

/// A key in a provider's shape, in a sentence.
fn provider(kind: &'static str, pieces: &[&str]) -> Case {
    let key = pieces.concat();
    Case {
        kind,
        text: format!("Use {key} for the deploy."),
        gone: vec![key],
        kept: vec!["Use ", " for the deploy."],
    }
}

/// One of each kind sentence 1 names.
fn cases() -> Vec<Case> {
    vec![
        case(
            "a private key block",
            format!(
                "Here is the deploy key:\n{}\nMIIEfakeKEYbodyLINEone\nQUJDfakeKEYbodyLINEtwo\n{}\nThanks, Maya",
                key_block("RSA ", "BEGIN"),
                key_block("RSA ", "END"),
            ),
            &["MIIEfakeKEYbodyLINEone", "QUJDfakeKEYbodyLINEtwo", "PRIVATE KEY"],
            &["Here is the deploy key:\n", "\nThanks, Maya"],
        ),
        case(
            "a private key block cut off before its end",
            format!(
                "The key follows\n{}\nb3BlbnNzaC1rZXktdjEfake\nstill the key",
                key_block("OPENSSH ", "BEGIN")
            ),
            &["b3BlbnNzaC1rZXktdjEfake", "still the key"],
            &["The key follows\n"],
        ),
        provider("an AWS access key id", &["AK", "IA", "ZZZZTESTFAKE0001"]),
        provider("a GitHub token", &[&github_token()]),
        provider(
            "a GitHub fine-grained token",
            &["github", "_pat_", "11FAKE0000fakeFAKEfake_fakeFAKE00000000fake"],
        ),
        provider("a GitLab token", &["gl", "pat-", "FAKEfakeFAKEfake0000"]),
        provider("a Slack token", &["xo", "xb-", "0000-fake-FAKE-notreal"]),
        provider("an sk- API key", &["s", "k-", "proj-FAKEfakeFAKEfakeFAKE0000"]),
        provider("a Stripe secret key", &["sk", "_live_", "FAKEfakeFAKE0000fake"]),
        provider(
            "a Google API key",
            &["AI", "za", "SyFAKEfakeFAKEfakeFAKEfake000000000"],
        ),
        provider(
            "a JSON web token",
            &["ey", "JhbGciOiJIUzI1NiJ9", ".", "ey", "JzdWIiOiJmYWtlIn0", ".FAKEsignatureFAKE0000"],
        ),
        case(
            "a bearer token",
            r#"curl -H "Authorization: Bearer fakeTOKENfake0000fakeTOKEN" https://api.example.org/v1"#.into(),
            &["fakeTOKENfake0000fakeTOKEN"],
            &["curl -H \"Authorization: Bearer ", "\" https://api.example.org/v1"],
        ),
        case(
            "a connection string with a password",
            "The app reads postgres://ada:hunter2-fake@db.example.org:5432/app on start.".into(),
            &["hunter2-fake"],
            &["postgres://ada:", "@db.example.org:5432/app on start."],
        ),
        case(
            "a password: pair",
            "Wifi password: kite-string-fake (ask Dan for the guest one)".into(),
            &["kite-string-fake"],
            &["Wifi password: ", " (ask Dan for the guest one)"],
        ),
        case(
            "a NAME=value pair in a pasted command",
            "export DB_PASSWORD=kite-string-fake && make run".into(),
            &["kite-string-fake"],
            &["export DB_PASSWORD=", " && make run"],
        ),
        case(
            "a quoted value",
            r#"{"api_key": "kite string fake", "region": "eu"}"#.into(),
            &["kite string fake"],
            &[r#"{"api_key": ""#, r#"", "region": "eu"}"#],
        ),
        case(
            "a pair inside a connection string",
            "Server=db;Uid=ada;Pwd=kite-fake;Database=app".into(),
            &["kite-fake"],
            &["Server=db;Uid=ada;Pwd=", ";Database=app"],
        ),
        case(
            "a pair in bold",
            "**Password:** kite-fake".into(),
            &["kite-fake"],
            &["**Password:** "],
        ),
    ]
}

#[test]
fn each_kind_of_credential_is_found_and_only_it_is_replaced_by_the_marker() {
    for c in cases() {
        let (masked, found) = mask(&c.text);
        assert_eq!(found, 1, "{}: {masked}", c.kind);
        assert!(masked.contains(MARKER), "{}: {masked}", c.kind);
        for gone in &c.gone {
            assert!(!masked.contains(gone.as_str()), "{}: {masked}", c.kind);
        }
        for kept in &c.kept {
            assert!(masked.contains(kept), "{} lost {kept:?}: {masked}", c.kind);
        }
    }
}

#[test]
fn ordinary_text_is_left_as_it_is() {
    for text in [
        "The password reset is due Friday.",
        "Password:\nask Maya at the desk.",
        "Our secretary: Dan books the room.",
        "Two tokens: one for each of you.",
        "The guide is at https://example.org/guide and postgres://db.example.org/app holds the data.",
        "Be the bearer of good news.",
        "Write to maya@example.org before 10:30.",
        "A risk-assessment-for-the-quarterly-review is due.",
        "The Asia-Pacific office opens at nine.",
        "Kite festival: Saturday, 10:00, the north field.",
    ] {
        assert_eq!(mask(text), (text.to_owned(), 0), "{text}");
    }
}

fn page(records: serde_json::Value) -> ingest::handoff::Page {
    serde_json::from_value(serde_json::json!({
        "source": "chat", "account_id": ME, "records": records,
    }))
    .unwrap()
}

#[test]
fn a_handed_in_message_is_stored_masked_and_only_its_raw_item_keeps_the_original() {
    let db = folder("credentials-handoff");
    open_source(&db, "chat");
    let secret = github_token();
    let body = format!("The deploy token is {secret} until Friday.");
    let p = page(serde_json::json!([{
        "type": "message", "native_id": "1", "source_ts": "2026-12-08T09:00:00Z",
        "thread_id": "t", "sender_id": MAYA, "recipients": {"to": [ME], "cc": []},
        "subject": "Deploy", "body_text": body,
    }]));
    let first = hand_in(&db, &p, &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    assert_eq!(first.stored[0].outcome, Outcome::Added);

    let rows = observed(&db);
    assert_eq!(rows.len(), 1);
    let e = &rows[0];
    assert_eq!(
        text(e, "body_text"),
        format!("The deploy token is {MARKER} until Friday.")
    );
    assert_eq!(text(e, "subject"), "Deploy");
    assert_eq!(e.fields.get(FIELD), Some(&Value::Number(1.0)));
    let stored = serde_json::to_string(&e.fields).unwrap();
    assert!(!stored.contains(&secret), "{stored}");
    let key = e.content_key.as_deref().unwrap();
    assert!(!key.contains(&secret), "{key}");
    assert!(key.contains(MARKER), "{key}");
    assert_eq!(
        e.id.as_str(),
        sources::files::envelope::id_of(key),
        "the record's identity is its masked key"
    );

    // The raw item stays where originals live: in blobs/, under the source's retention.
    let hash = text(e, "raw_ref").strip_prefix("blob://").unwrap();
    let raw = db.blob(hash).unwrap().expect("the raw item is kept");
    assert!(String::from_utf8_lossy(&raw).contains(&secret));

    // Handed in again, it is the same record.
    let again = hand_in(&db, &p, &NoHooks, t("2026-12-10T13:00:00Z")).unwrap();
    assert_eq!(again.stored[0].outcome, Outcome::Unchanged);
    assert_eq!(again.stored[0].id, first.stored[0].id);
    assert_eq!(observed(&db).len(), 1);
}

/// Pieces of text that sit next to each other in credentials, and the marker itself.
fn piece() -> impl Strategy<Value = String> {
    let fixed: Vec<String> = [
        "password",
        "Password",
        "DB_",
        "token",
        "api_key",
        "x-api-key",
        "Pwd",
        "secret_key",
        ": ",
        ":",
        "=",
        ":=",
        "=>",
        "\"",
        "'",
        "`",
        " ",
        "\t",
        "\n",
        ",",
        ";",
        "**",
        "!",
        MARKER,
        "[masked",
        " credential]",
        "Bearer ",
        "bearer\t",
        "postgres://",
        "redis://",
        "ada",
        "@",
        "/",
        "db.example.org",
        "-----",
        "hunter2",
        "kite string",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain([
        key_block("RSA ", "BEGIN"),
        key_block("RSA ", "END"),
        key_block("", "BEGIN"),
        github_token(),
        ["xo", "xb-", "0000-fake"].concat(),
        ["s", "k-", "FAKEfakeFAKEfakeFAKE0000"].concat(),
        ["AK", "IA", "ZZZZTESTFAKE0001"].concat(),
        [
            "ey",
            "JhbGciOiJIUzI1NiJ9.",
            "ey",
            "JzdWIiOiJmYWtlIn0.FAKEsig0000",
        ]
        .concat(),
    ])
    .collect();
    prop_oneof![prop::sample::select(fixed), "[A-Za-z0-9_.:=@/ -]{0,24}",]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Sentence 5: masking a text twice gives the same text as masking it once.
    #[test]
    fn masking_twice_is_masking_once(pieces in prop::collection::vec(piece(), 0..14)) {
        let text = pieces.concat();
        let (once, _) = mask(&text);
        let (twice, found) = mask(&once);
        prop_assert_eq!(&twice, &once, "from {:?}", text);
        prop_assert_eq!(found, 0, "from {:?}", text);

        let mut record = message("chat", "1", t("2026-12-08T09:00:00Z"), MAYA, &[ME], "t", &text);
        mask_record(&mut record);
        let mut again = record.clone();
        prop_assert_eq!(mask_record(&mut again), 0);
        prop_assert_eq!(again, record);
    }
}
