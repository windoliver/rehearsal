//! Machine senders (issue #128): an invented mailbox of 50 notices and 3 personal
//! messages is imported; every notice is stored, marked automated and counted by sender;
//! promise extraction calls the model for the 3 personal messages only; and your word on
//! a sender stands over the marks, either way. Every address and text here is invented,
//! and the model is a port that answers from a stored reply.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use commitments::Commitments;
use commitments::extract::{ByGateway, NoPeople, extraction_prompt};
use gateway::{
    Dialect, Endpoint, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier,
};
use ingest::{AddFile, NoHooks, Sender, Senders, add_file};
use kernel::api::{Call, ModelError, ModelPort, Reply};
use kernel::nouns::{SourceId, Value};
use sources::files::{Format, Options};
use store::Db;
use support::*;

/// A model that finds no promise, and keeps which record each call was about.
#[derive(Clone, Default)]
struct NoPromises(Arc<Mutex<Vec<String>>>);

impl NoPromises {
    fn asked(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl ModelPort for NoPromises {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        let from = call.prompt.find("record=\"").expect("a record") + "record=\"".len();
        let len = call.prompt[from..].find('"').unwrap();
        self.0
            .lock()
            .unwrap()
            .push(call.prompt[from..from + len].to_owned());
        Ok(Reply {
            text: r#"{"promises":[]}"#.into(),
            finish_reason: "end_turn".into(),
        })
    }
}

fn gateway(db: Arc<Db>, model: &NoPromises) -> Gateway {
    let models: BTreeMap<Tier, String> = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, format!("{}-model", t.name())))
        .collect();
    let prices = models
        .values()
        .map(|m| {
            (
                m.clone(),
                Price {
                    input: 0.0,
                    output: 0.0,
                },
            )
        })
        .collect();
    let settings = Settings {
        endpoints: [(
            "main".to_owned(),
            EndpointSettings {
                dialect: Dialect::Hosted,
                url: "http://stored.invalid".into(),
                key_env: None,
                approved_for_work: true,
                models,
                prices,
                batch_percent: None,
                batch_poll_ms: 10,
                timeout_secs: 10,
            },
        )]
        .into(),
        sources: BTreeMap::new(),
        personal: "main".into(),
        work: None,
        budget: 100.0,
        check_every: None,
    };
    let mut registry = Registry::default();
    let prompt = extraction_prompt();
    let (name, version) = (prompt.name.clone(), prompt.version);
    registry.add(prompt).unwrap();
    registry.pin(&name, version).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(model.clone())) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings, registry, endpoints).expect("the gateway opens")
}

/// One message of an mbox, sent `n` minutes after 08:00.
fn mail(n: usize, from: &str, headers: &str, subject: &str, body: &str) -> String {
    let (h, m) = (8 + n / 60, n % 60);
    let headers = if headers.is_empty() {
        String::new()
    } else {
        format!("{headers}\n")
    };
    format!(
        "From {from} Tue Dec  8 {h:02}:{m:02}:00 2026\n\
         From: {from}\n\
         To: {ME}\n\
         Date: Tue, 08 Dec 2026 {h:02}:{m:02}:00 +0000\n\
         Message-ID: <n{n}@example.org>\n\
         Subject: {subject}\n\
         {headers}\n\
         {body}\n\n"
    )
}

/// 50 notices from four machine senders, and 3 messages from two people.
fn mailbox() -> String {
    let notices = [
        (
            "merge-requests@code.test",
            "List-Id: <reviews.code.test>",
            "Merge request !{n} needs your review",
        ),
        (
            "pipelines@code.test",
            "Auto-Submitted: auto-generated",
            "Pipeline {n} failed",
        ),
        (
            "it-desk@example.org",
            "Precedence: bulk",
            "Patch window {n}",
        ),
        ("noreply@code.test", "", "Issue {n} was assigned to you"),
    ];
    let mut out = String::new();
    for n in 0..50 {
        let (from, headers, subject) = notices[n % 4];
        let subject = subject.replace("{n}", &n.to_string());
        out += &mail(
            n,
            from,
            headers,
            &subject,
            &format!("{subject}. I will retry by Friday."),
        );
    }
    out += &mail(
        50,
        MAYA,
        "",
        "Survey budget",
        "Sam, can you send me the survey budget by Thursday? I'll book the room.",
    );
    out += &mail(
        51,
        BOB,
        "",
        "Lunch",
        "Lunch on Friday? I'll bring the notes.",
    );
    out += &mail(
        52,
        MAYA,
        "",
        "Re: Survey budget",
        "Thanks, I'll read it tonight.",
    );
    out
}

#[test]
fn a_mailbox_of_50_notices_and_3_personal_messages_calls_the_model_for_the_3_only() {
    let db = Arc::new(folder("automated-mailbox"));
    let path = scratch("automated-mailbox-file").with_extension("mbox");
    std::fs::write(&path, mailbox()).unwrap();
    let now = t("2026-12-10T12:00:00Z");
    let added = add_file(
        &db,
        &AddFile {
            path: path.clone(),
            format: Format::Mbox,
            options: Options {
                me: vec![ME.into()],
                ..Options::default()
            },
            source: SourceId::new("mail"),
        },
        &NoHooks,
        now,
    )
    .unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(added.counts.added, 53, "every notice is stored");

    let rows = observed(&db);
    let personal: Vec<String> = rows
        .iter()
        .filter(|e| e.fields.get("automated").is_none())
        .map(|e| e.id.to_string())
        .collect();
    assert_eq!(personal.len(), 3);
    assert!(
        rows.iter()
            .filter(|e| !personal.contains(&e.id.to_string()))
            .all(|e| e.fields.get("automated") == Some(&Value::Bool(true))),
        "every notice is marked"
    );

    let senders = Senders::open(&db).unwrap();
    let marked: Vec<(String, usize, Vec<String>)> = senders
        .list()
        .unwrap()
        .into_iter()
        .map(|s| (s.sender.clone(), s.automated(), s.why))
        .collect();
    let row = |sender: &str, n: usize, why: &str| (sender.to_owned(), n, vec![why.to_owned()]);
    assert_eq!(
        marked,
        [
            row("merge-requests@code.test", 13, "List-Id"),
            row("pipelines@code.test", 13, "Auto-Submitted: auto-generated"),
            row("it-desk@example.org", 12, "Precedence: bulk"),
            row("noreply@code.test", 12, "no-reply address"),
        ]
    );

    let model = NoPromises::default();
    let gateway = gateway(db.clone(), &model);
    let c = Commitments::open(&db).unwrap();
    let done = c
        .extract(&ByGateway(&gateway), &NoPeople, now.plus(hours(1)))
        .unwrap();
    assert_eq!((done.records, done.automated), (3, 50));
    let mut asked = model.asked();
    asked.sort();
    let mut expected = personal.clone();
    expected.sort();
    assert_eq!(
        asked, expected,
        "the model reads the 3 personal messages only"
    );

    // You say the no-reply sender is a person: the next pass reads its 12 notices, and
    // nothing else.
    senders
        .overrule("noreply@code.test", Some(false), now.plus(hours(2)))
        .unwrap();
    let again = c
        .extract(&ByGateway(&gateway), &NoPeople, now.plus(hours(3)))
        .unwrap();
    assert_eq!(again.records, 12);
    assert_eq!(model.asked().len(), 15);
    let after = c
        .extract(&ByGateway(&gateway), &NoPeople, now.plus(hours(4)))
        .unwrap();
    assert_eq!(after.records, 0, "each notice is read once");

    // And that Bob is a machine: every record from him is read as automated.
    senders
        .overrule(BOB, Some(true), now.plus(hours(5)))
        .unwrap();
    let listed = senders.list().unwrap();
    let find = |who: &str| listed.iter().find(|s| s.sender == who).cloned();
    assert_eq!(
        find(BOB),
        Some(Sender {
            sender: BOB.into(),
            records: 1,
            marked: 0,
            why: vec![],
            overrule: Some(true),
        })
    );
    assert_eq!(find("noreply@code.test").map(|s| s.automated()), Some(0));

    // Taking your word back leaves the marks as ingest made them.
    senders
        .overrule("noreply@code.test", None, now.plus(hours(6)))
        .unwrap();
    let listed = senders.list().unwrap();
    let noreply = listed
        .iter()
        .find(|s| s.sender == "noreply@code.test")
        .unwrap();
    assert_eq!((noreply.overrule, noreply.automated()), (None, 12));
}
