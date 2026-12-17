//! #129, sentences 2, 3 and 4, on a real data folder: invented keys handed in through
//! the agent door reach no prompt, card, citation, export or tool result. Only the raw
//! items in `blobs/` keep them. Sources counts the records that had one masked and never
//! shows one.
//!
//! The only stub is the model behind the gateway: it keeps every prompt it is sent and
//! cites every record it is shown, so the card and the context quote them. Every name, message and credential here is invented;
//! each credential is joined from pieces at run time, so no file holds one in a
//! provider's shape.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gateway::{Dialect, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier};
use ingest::credentials::MARKER;
use kernel::api::{Call, ModelError, ModelPort, Reply};
use kernel::nouns::{Entity, EntityId, KindId, SourceId};
use privacy::{Book, Marks, On, Rule};
use serde_json::{Value, json};
use server::context_items::ContextItems;
use server::remember;
use server::wire;
use store::Db;
use support::{get, scratch, start_with, t};

const ME: &str = "me@example.com";
const MAYA: &str = "maya@example.org";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// The invented credentials, and Maya's messages that carry them, one of each kind.
fn credentials() -> (Vec<String>, Vec<String>) {
    let github = ["gh", "p_", "KITEfakeKITEfakeKITEfakeKITEfake0000"].concat();
    let aws = ["AK", "IA", "KITEFAKEKEY00001"].concat();
    let password = "spool-of-string-fake".to_owned();
    let database = "hunter2-kite-fake".to_owned();
    let bearer = "kiteTOKENfake0000kiteTOKEN".to_owned();
    let key_body = "MIIEkiteFAKEkeyBODYline".to_owned();
    let block = |edge: &str| format!("{0}{edge} RSA PRIVATE KEY{0}", "-----");
    let bodies = vec![
        format!("Kite deploy: the token is {github} for now."),
        format!("Kite bucket key {aws} is on the shared drive."),
        format!("Kite login password: {password} (change it after Saturday)"),
        format!("Kite scores live in postgres://maya:{database}@db.example.org/kites today."),
        format!(
            "Kite API check: curl -H \"Authorization: Bearer {bearer}\" https://api.example.org/v1"
        ),
        format!(
            "Kite deploy key:\n{}\n{key_body}\n{}\nThat is all.",
            block("BEGIN"),
            block("END")
        ),
    ];
    (
        vec![github, aws, password, database, bearer, key_body],
        bodies,
    )
}

/// A data folder with its key, the invented pack `fx`, Maya as a person you write to, and
/// a chat source that reads everyone. Its records go to a hosted model, so context gives
/// an agent text rather than a link.
fn world(name: &str) -> PathBuf {
    let root = scratch(name);
    privacy::keys::prepare(&root, false).expect("a key is made");
    server::settings::set(&root, "endpoints.default", "hosted").unwrap();
    copy_dir(&fixtures().join("packs/fx"), &root.join("packs/fx"));
    let db = Db::create(&root).expect("a new folder, made with its key");
    let at = t("2026-11-20T09:00:00Z");
    let packs = wire::packs(&root).expect("the fixture pack loads");
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    db.put_entity(
        &Entity {
            id: EntityId::new("maya"),
            kind: KindId::new("fx/person"),
            keys: BTreeMap::from([("email".to_owned(), MAYA.into())]),
            stated: BTreeMap::new(),
        },
        at,
    )
    .unwrap();
    let chat = SourceId::new("chat");
    let book = Book::open(&db).unwrap();
    book.add(&chat, Marks::default(), at).unwrap();
    book.allow(&chat, &Rule::new(On::All, "")).unwrap();
    ingest::Ingest::open(&db).unwrap();
    ingest::Identities::open(&db)
        .unwrap()
        .link(MAYA, &EntityId::new("maya"), &["email"], at)
        .unwrap();
    root
}

/// The records of a written-out prompt: each item's record id.
fn record_ids(prompt: &str) -> Vec<String> {
    prompt
        .split(" record=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next().map(str::to_owned))
        .collect()
}

/// Keeps every call. Answers an extraction with one belief about Maya that cites every
/// record it was shown.
#[derive(Clone, Default)]
struct Keeper {
    calls: Arc<Mutex<Vec<Call>>>,
}

impl ModelPort for Keeper {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.calls.lock().unwrap().push(call.clone());
        let evidence = record_ids(&call.prompt);
        let reply = json!({"candidates": [{
            "about": "maya", "situation": "a kite deploy needs a detail",
            "behaviour": "sends it in chat the same morning",
            "evidence": evidence, "op": "add", "target": null,
        }]});
        Ok(Reply {
            text: reply.to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

/// The gateway over the keeper, approved for work, with the extraction prompt pinned.
fn gateway(root: &Path, model: Keeper) -> Gateway {
    let db = Arc::new(Db::open(root).unwrap());
    let models: BTreeMap<Tier, String> = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, format!("{t:?}-model").to_lowercase()))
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
    let main = EndpointSettings {
        dialect: Dialect::Hosted,
        url: "http://stub.invalid".into(),
        key_env: None,
        approved_for_work: true,
        models,
        prices,
        batch_percent: None,
        batch_poll_ms: 10,
        timeout_secs: 10,
    };
    let settings = Settings {
        endpoints: [("main".to_owned(), main)].into(),
        sources: BTreeMap::new(),
        personal: "main".into(),
        work: None,
        budget: 100.0,
        check_every: None,
    };
    let mut registry = Registry::default();
    let prompt = memory::extraction_prompt();
    let (name, version) = (prompt.name.clone(), prompt.version);
    registry.add(prompt).unwrap();
    registry.pin(&name, version).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn gateway::Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(model)) as Arc<dyn gateway::Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings, registry, endpoints).expect("the gateway opens")
}

/// One tool call through the agent door, as `rehearsal mcp` makes it.
fn tool(door: &server::mcp::Door, name: &str, arguments: Value) -> Value {
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    });
    let reply = door
        .request(request.to_string().as_bytes(), &mut |_| {
            Err("this test has no client to ask".into())
        })
        .expect("a reply");
    let result = reply["result"].clone();
    assert_ne!(result["isError"], true, "{name}: {result}");
    result
}

/// The credentials found in `text`.
fn leaked<'a>(text: &str, secrets: &'a [String]) -> Vec<&'a str> {
    secrets
        .iter()
        .filter(|s| text.contains(s.as_str()))
        .map(String::as_str)
        .collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// A database file's plain bytes, decrypted with the folder's key.
fn plain_db(db: &Db, file: &Path) -> Vec<u8> {
    let plain = scratch("plain").with_extension("db");
    fs::create_dir_all(plain.parent().unwrap()).unwrap();
    fs::write(&plain, b"").unwrap();
    let conn = db.open_copy(file).unwrap();
    conn.execute(
        "ATTACH DATABASE ?1 AS plain KEY ''",
        [plain.to_str().unwrap()],
    )
    .unwrap();
    conn.query_row("SELECT sqlcipher_export('plain')", [], |_| Ok(()))
        .unwrap();
    conn.execute("DETACH DATABASE plain", []).unwrap();
    let bytes = fs::read(&plain).unwrap();
    fs::remove_file(&plain).unwrap();
    bytes
}

fn walk(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, into);
        } else {
            into.push(path);
        }
    }
}

#[test]
fn invented_keys_handed_in_reach_no_prompt_card_export_or_tool_result() {
    let root = world("credentials");
    let (secrets, bodies) = credentials();
    let running = start_with(
        &root,
        vec![
            server::ingest_routes::routes::<ingest::Unwired>(),
            server::screens::routes::<ingest::Unwired>(),
            server::intake_routes::routes(ContextItems::Absent),
            server::commitments_routes::routes(),
        ],
        vec![],
    );
    let file = running.info().clone();

    // Maya's messages come in through the agent door.
    let door = server::mcp::Door::new(&root, None).unwrap();
    let records: Vec<Value> = bodies
        .iter()
        .enumerate()
        .map(|(i, body)| {
            json!({
                "type": "message", "native_id": format!("m{i}"),
                "source_ts": format!("2026-11-28T09:0{i}:00Z"), "thread_id": "kites",
                "sender_id": MAYA, "recipients": {"to": [ME], "cc": []}, "body_text": body,
            })
        })
        .collect();
    let handed = tool(
        &door,
        "ingest_records",
        json!({"source": "chat", "account_id": ME, "records": records}),
    );
    let mut results = vec![handed.to_string()];

    // Prompts: memory extraction sends the records to the model. It runs at the server's
    // time, so the card and context read the belief it stores.
    let db = Db::open(&root).unwrap();
    let model = Keeper::default();
    let gw = gateway(&root, model.clone());
    let done = remember::remember(&db, Some(&gw), t("2026-12-01T09:00:00Z")).unwrap();
    assert!(done.extracted >= 1, "{done:?}");
    let prompts: Vec<String> = model
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.prompt.clone())
        .collect();
    assert!(
        prompts
            .iter()
            .any(|p| p.contains("Kite") && p.contains(MARKER)),
        "the records reached the model, masked: {prompts:?}"
    );
    for prompt in &prompts {
        assert_eq!(leaked(prompt, &secrets), Vec::<&str>::new(), "{prompt}");
    }

    // Cards and citations: Maya's card shows her messages and the belief that cites them.
    let (code, card) = get(&file, "/view/entity/maya");
    assert_eq!(code, 200, "{card}");
    assert!(
        card.contains("Kite") && card.contains(MARKER),
        "the card quotes her messages, masked: {card}"
    );
    assert_eq!(leaked(&card, &secrets), Vec::<&str>::new(), "{card}");

    // Tool results: what the agent door gives back. Context quotes the belief's citations.
    let context = tool(&door, "get_context", json!({"entity": "maya"})).to_string();
    assert!(
        context.contains("Kite") && context.contains(MARKER),
        "context quotes her messages, masked: {context}"
    );
    results.push(context);
    for name in ["list_action_items", "list_forecasts"] {
        results.push(tool(&door, name, json!({})).to_string());
    }
    for result in &results {
        assert_eq!(leaked(result, &secrets), Vec::<&str>::new(), "{result}");
    }

    // Exports: the Ledger's, and the archive of the whole folder.
    for path in ["/export/ledger.json", "/export/ledger.csv"] {
        let (code, body) = get(&file, path);
        assert_eq!(code, 200, "{path}: {body}");
        assert_eq!(leaked(&body, &secrets), Vec::<&str>::new(), "{path}");
    }
    let archive = root.with_extension("rhx");
    let _ = fs::remove_file(&archive);
    privacy::exports::export(&db, &archive, t("2026-12-01T11:00:00Z")).unwrap();
    let key = store::key::find(&root).unwrap().unwrap();
    let mut masked_in_archive = false;
    for (name, bytes) in privacy::exports::open(&archive, &key).unwrap() {
        let bytes = if name.ends_with(".db") {
            let copy = scratch("export-db").with_extension("db");
            fs::create_dir_all(copy.parent().unwrap()).unwrap();
            fs::write(&copy, &bytes).unwrap();
            let plain = plain_db(&db, &copy);
            fs::remove_file(&copy).unwrap();
            masked_in_archive |= contains(&plain, MARKER.as_bytes());
            plain
        } else {
            bytes
        };
        for s in &secrets {
            assert!(
                !contains(&bytes, s.as_bytes()),
                "the export's {name} holds {s}"
            );
        }
    }
    assert!(masked_in_archive, "the export holds the masked records");

    // Sentence 3: Sources counts the six records that had a credential masked.
    let (code, sources) = get(&file, "/view/sources");
    assert_eq!(code, 200, "{sources}");
    let view: Value = serde_json::from_str(&sources).unwrap();
    let schema: Value =
        serde_json::from_str(include_str!("../../../web/schema/sources.schema.json")).unwrap();
    jsonschema::validate(&schema, &view).unwrap();
    let row = view["panels"]["sources"]["data"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "chat")
        .unwrap_or_else(|| panic!("no chat row: {view}"));
    assert_eq!(row["records"], "6", "{row}");
    assert_eq!(row["recordsNote"], "6 with a credential masked", "{row}");
    assert_eq!(leaked(&sources, &secrets), Vec::<&str>::new());

    // Sentence 2: in the folder, only the raw items in blobs/ keep the originals.
    drop(gw);
    drop(running);
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut kept = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&root).unwrap().display().to_string();
        let bytes = if path.extension().is_some_and(|x| x == "db") {
            plain_db(&db, &path)
        } else if rel.starts_with("blobs/") {
            let name = path.file_name().unwrap().to_str().unwrap();
            store::read_blob(&root, name).unwrap().unwrap_or_default()
        } else {
            fs::read(&path).unwrap()
        };
        for s in &secrets {
            if contains(&bytes, s.as_bytes()) {
                assert!(rel.starts_with("blobs/"), "{rel} holds {s}");
                kept.push(s.as_str());
            }
        }
    }
    kept.sort_unstable();
    kept.dedup();
    let mut all: Vec<&str> = secrets.iter().map(String::as_str).collect();
    all.sort_unstable();
    assert_eq!(kept, all, "every raw item keeps its original");
}
