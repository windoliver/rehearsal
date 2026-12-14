//! Issue #56: committed imports and Ledger corrections reach the memory library, through
//! one owner (`server::remember`) registered on the job registry.
//!
//! Every test runs on a real data folder: the store, ingest reading the invented mbox
//! fixtures, the scoring hooks of a sync, memory, and the gateway. The only stub is the
//! model behind the gateway, which answers from the stored extraction responses in
//! `tests/fixtures/extract/` and never reaches a network. Every name and message here is
//! invented.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use gateway::{Dialect, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier};
use ingest::{AddFile, Counts, Hooks, NoHooks};
use kernel::api::{Call, ModelError, ModelPort, Reply, Store};
use kernel::engine::Frame;
use kernel::nouns::{BeliefId, Entity, EntityId, Event, KindId, SourceId, Time};
use kernel::questions::{Distribution, Question};
use memory::{Claim, Memory};
use privacy::{Book, Marks, On, Rule};
use schedule::{Jobs, Scheduler};
use scoring::{Predictor, Scoring, Seen};
use server::remember::{self, Cite, Door};
use server::wire::{self, Model};
use sources::files::{Format, Options as FileOptions};
use store::Db;
use support::{folder, t};

const MAIL: &str = "mail";
const MAYA: &str = "maya";
const DAN: &str = "dan";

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

/// A data folder with the invented pack `fx` and two people you write to, Maya and Dan.
fn world(name: &str) -> Db {
    let db = no_one(name);
    let at = t("2026-12-01T09:00:00Z");
    for (id, email) in [(MAYA, "maya@example.org"), (DAN, "dan@example.org")] {
        person(&db, id, email, at);
    }
    db
}

/// A data folder with the invented pack `fx`, and no one modelled.
fn no_one(name: &str) -> Db {
    let root = folder(name);
    copy_dir(&fixtures().join("packs/fx"), &root.join("packs/fx"));
    let db = Db::open(&root).expect("the data folder opens");
    let at = t("2026-12-01T09:00:00Z");
    let packs = wire::packs(&root).expect("the fixture pack loads");
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    ingest::Ingest::open(&db).unwrap();
    db
}

fn person(db: &Db, id: &str, email: &str, at: Time) {
    db.put_entity(
        &Entity {
            id: EntityId::new(id),
            kind: KindId::new("fx/person"),
            keys: BTreeMap::from([("email".to_owned(), email.into())]),
            stated: BTreeMap::new(),
        },
        at,
    )
    .unwrap();
}

/// `rehearsal add <file> --me sam@example.com --source <source>`, as the server runs it.
fn add_to(
    db: &Db,
    source: &str,
    file: &str,
    hooks: &dyn Hooks,
    now: Time,
) -> ingest::Result<Counts> {
    ingest::add_file(
        db,
        &AddFile {
            path: fixtures().join("mail").join(file),
            format: Format::Mbox,
            options: FileOptions {
                me: vec!["sam@example.com".into()],
                ..FileOptions::default()
            },
            source: SourceId::new(source),
        },
        hooks,
        now,
    )
    .map(|added| added.counts)
}

fn add(db: &Db, file: &str, hooks: &dyn Hooks, now: Time) -> Counts {
    add_to(db, MAIL, file, hooks, now).expect("the file is added")
}

fn count(db: &Db, sql: &str) -> i64 {
    db.read_sql(|c| c.query_row(sql, [], |r| r.get(0))).unwrap()
}

/// Every text value in every row of the tables whose names start with one of `prefixes`.
fn table_text(db: &Db, prefixes: &[&str]) -> String {
    db.read_sql(|c| {
        let mut q =
            c.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")?;
        let names: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut out = String::new();
        for name in names
            .iter()
            .filter(|n| prefixes.iter().any(|p| n.starts_with(p)))
        {
            let mut rows = c.prepare(&format!("SELECT * FROM \"{name}\""))?;
            let n = rows.column_count();
            let mut found = rows.query([])?;
            while let Some(row) = found.next()? {
                for i in 0..n {
                    if let Ok(text) = row.get::<_, String>(i) {
                        out.push_str(&text);
                        out.push('\n');
                    }
                }
            }
        }
        Ok(out)
    })
    .unwrap()
}

// ---------------------------------------------------------------------------
// The model behind the gateway: stored extraction responses

/// Answers an extraction call with the stored response whose key is a phrase in one of
/// the call's records. Its evidence names records by a phrase of theirs; each becomes the
/// id of the record in the call that holds it. It keeps every call, and fails every call
/// while `down` is set.
#[derive(Clone, Default)]
struct Stored {
    replies: Arc<Vec<(String, serde_json::Value)>>,
    down: Arc<AtomicBool>,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl Stored {
    fn from_fixture() -> Stored {
        let text = fs::read_to_string(fixtures().join("extract/replies.json")).unwrap();
        let map: BTreeMap<String, serde_json::Value> = serde_json::from_str(&text).unwrap();
        Stored {
            replies: Arc::new(map.into_iter().collect()),
            ..Stored::default()
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }
}

/// The records of a written-out prompt: each item's record id and its text.
fn items(prompt: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = prompt;
    while let Some(at) = rest.find(" record=\"") {
        rest = &rest[at + 9..];
        let Some(end) = rest.find('"') else { break };
        let id = rest[..end].to_owned();
        let body_start = rest.find('\n').map_or(rest.len(), |i| i + 1);
        let body_end = rest.find("</item>").unwrap_or(rest.len());
        out.push((id, rest[body_start..body_end].to_owned()));
        rest = &rest[body_end..];
    }
    out
}

impl ModelPort for Stored {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.calls.lock().unwrap().push(call.clone());
        if self.down.load(Ordering::SeqCst) {
            return Err(ModelError("the endpoint is down".into()));
        }
        let items = items(&call.prompt);
        let found = self
            .replies
            .iter()
            .find(|(phrase, _)| items.iter().any(|(_, text)| text.contains(phrase.as_str())));
        let Some((_, reply)) = found else {
            return Err(ModelError("no stored response".into()));
        };
        let mut reply = reply.clone();
        for c in reply["candidates"].as_array_mut().unwrap() {
            for e in c["evidence"].as_array_mut().unwrap() {
                let phrase = e.as_str().unwrap().to_owned();
                if let Some((id, _)) = items.iter().find(|(_, text)| text.contains(&phrase)) {
                    *e = serde_json::Value::String(id.clone());
                }
            }
        }
        Ok(Reply {
            text: reply.to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

/// The gateway over one stub endpoint, approved for work, with the extraction prompt
/// registered and pinned. It has a database connection of its own, as the app's would.
fn gateway(root: &Path, model: Stored) -> Gateway {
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

fn e(id: &str) -> EntityId {
    EntityId::new(id)
}

fn lines_of(db: &Db) -> i64 {
    count(db, "SELECT count(*) FROM memory_lines")
}

// ---------------------------------------------------------------------------
// The write path

#[test]
fn a_committed_episode_reaches_memory_once_through_a_failed_call_a_restart_and_a_replay() {
    let db = world("once");
    let root = db.root().to_path_buf();
    let now = t("2026-12-07T10:30:00Z");
    assert_eq!(add(&db, "first.mbox", &NoHooks, now).added, 2);

    // The model is down: the episode is stored verbatim, and nothing is extracted.
    let model = Stored::from_fixture();
    model.set_down(true);
    let gw = gateway(&root, model.clone());
    let done = remember::remember(&db, Some(&gw), now).unwrap();
    assert_eq!(
        (done.stored, done.extracted, done.failed),
        (1, 0, 1),
        "{done:?}"
    );
    assert_eq!(count(&db, "SELECT count(*) FROM memory_episodes"), 1);
    assert_eq!(lines_of(&db), 2, "Maya's message and yours, verbatim");
    assert!(!model.calls().is_empty(), "the extraction was tried");
    let memory = Memory::open(&db).unwrap();
    assert!(memory.beliefs(&e(MAYA), Time::LATEST).unwrap().is_empty());

    // A restart: the folder opens again, the model is back, and the stored episode is
    // extracted once. Nothing is stored a second time.
    drop(gw);
    drop(db);
    let db = Db::open(&root).unwrap();
    model.set_down(false);
    let gw = gateway(&root, model.clone());
    let done = remember::remember(&db, Some(&gw), t("2026-12-07T11:00:00Z")).unwrap();
    assert_eq!(
        (done.stored, done.extracted, done.failed),
        (0, 1, 0),
        "{done:?}"
    );
    assert_eq!(
        done.dropped, 1,
        "the stored candidate with no evidence pointer"
    );
    assert_eq!(lines_of(&db), 2);
    let memory = Memory::open(&db).unwrap();
    let beliefs = memory.beliefs(&e(MAYA), Time::LATEST).unwrap();
    assert_eq!(beliefs.len(), 1, "{beliefs:?}");
    assert_eq!(
        beliefs[0].support, 1,
        "one evidence pointer, to her message"
    );

    // Every extraction call went through the gateway with no tools: none was refused.
    let log = gw.log().unwrap();
    assert!(!log.is_empty());
    for row in &log {
        assert_eq!(
            (row.prompt.as_str(), row.kind.as_str()),
            ("memory.extract@1", "extraction")
        );
        assert!(!row.outcome.starts_with("refused"), "{}", row.outcome);
    }

    // Again, with nothing new: no call, nothing stored.
    let calls = model.calls().len();
    let done = remember::remember(&db, Some(&gw), t("2026-12-07T11:30:00Z")).unwrap();
    assert_eq!((done.stored, done.extracted), (0, 0), "{done:?}");
    assert_eq!(
        model.calls().len(),
        calls,
        "an extracted episode is never sent again"
    );

    // A replay of the same file adds no record and reaches memory with nothing.
    let replay = add(&db, "first.mbox", &NoHooks, t("2026-12-07T12:00:00Z"));
    assert_eq!(replay.added, 0);
    let done = remember::remember(&db, Some(&gw), t("2026-12-07T12:00:00Z")).unwrap();
    assert_eq!((done.stored, done.extracted), (0, 0), "{done:?}");
    assert_eq!(model.calls().len(), calls);

    // The thread goes on: a new episode with only the new record. A message to someone
    // nobody models is about no one, and is not remembered.
    let later = add(&db, "later.mbox", &NoHooks, t("2026-12-10T09:30:00Z"));
    assert_eq!(later.added, 2);
    let done = remember::remember(&db, Some(&gw), t("2026-12-10T09:30:00Z")).unwrap();
    assert_eq!((done.stored, done.extracted), (1, 1), "{done:?}");
    assert_eq!(
        lines_of(&db),
        3,
        "her reply, once; the boat booking is about no one"
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM (SELECT record FROM memory_lines GROUP BY record HAVING count(*) > 1)"
        ),
        0,
        "no record is in two episodes"
    );
    assert_eq!(memory.beliefs(&e(MAYA), Time::LATEST).unwrap().len(), 2);
}

#[test]
fn a_blocked_record_and_a_refused_source_never_reach_memory_or_the_model() {
    let db = world("blocked");
    let now = t("2026-12-07T10:30:00Z");
    let book = Book::open(&db).unwrap();
    let mail = SourceId::new(MAIL);
    book.add(&mail, Marks::default(), now).unwrap();
    book.allow(&mail, &Rule::new(On::All, "")).unwrap();
    book.block(&mail, &Rule::new(On::Person, "dan@example.org"))
        .unwrap();
    let counts = add(&db, "first.mbox", &NoHooks, now);
    assert_eq!((counts.added, counts.blocked), (1, 1));

    // A work source is off until you enable it: the import is refused, nothing stored.
    let work = SourceId::new("work-mail");
    book.add(
        &work,
        Marks {
            work: true,
            sensitive: false,
        },
        now,
    )
    .unwrap();
    book.allow(&work, &Rule::new(On::All, "")).unwrap();
    let refused = add_to(&db, "work-mail", "later.mbox", &NoHooks, now);
    assert!(
        matches!(refused, Err(ingest::IngestError::Refused(_))),
        "{refused:?}"
    );

    let model = Stored::from_fixture();
    let gw = gateway(db.root(), model.clone());
    let done = remember::remember(&db, Some(&gw), now).unwrap();
    assert_eq!((done.stored, done.extracted), (1, 1), "{done:?}");
    assert_eq!(lines_of(&db), 1, "only Maya's message was committed");

    for (what, text) in [
        ("the blocked message", "Could you both"),
        ("the refused source", "Done, two small notes"),
        ("the refused source", "Is the boat free"),
    ] {
        let held = table_text(&db, &["memory_", "remember_"]);
        assert!(!held.contains(text), "{what} reached memory");
        for call in model.calls() {
            assert!(!call.prompt.contains(text), "{what} reached the model");
        }
    }
}

// ---------------------------------------------------------------------------
// Citation and settlement

/// The predictor of the citing model: 62% that Maya replies, 27% that Dan does.
struct Says;

impl Predictor for Says {
    fn predict(&self, q: &Question, _: &Frame, _: &Seen) -> Result<Option<Distribution>, String> {
        let yes = if q.subject.as_str() == MAYA {
            0.62
        } else {
            0.27
        };
        Ok(Some(Distribution::Outcomes(BTreeMap::from([
            ("yes".into(), yes),
            ("no".into(), 1.0 - yes),
        ]))))
    }
}

/// A model that says it used every belief about the subject the store holds when it
/// runs, each expecting a reply. It is careless on purpose: the door decides which of
/// those a forecast may cite.
struct Citing;

impl Model for Citing {
    fn open(
        scoring: &Scoring<'_>,
        db: &Db,
        record: &Event,
        now: Time,
    ) -> Result<Vec<Cite>, String> {
        let opened = scoring
            .open(db, record, now, &Says)
            .map_err(|e| e.to_string())?;
        let memory = Memory::open(db).map_err(|e| e.to_string())?;
        let mut cites = Vec::new();
        for o in opened {
            for b in memory
                .beliefs(&o.forecast.question.subject, now)
                .map_err(|e| e.to_string())?
            {
                cites.push(Cite {
                    forecast: o.forecast.id.clone(),
                    belief: b.belief.id.clone(),
                    expects: "yes".into(),
                    situation: Vec::new(),
                });
            }
        }
        Ok(cites)
    }
}

/// The same predictor, citing nothing.
struct Plain;

impl Model for Plain {
    fn open(
        scoring: &Scoring<'_>,
        db: &Db,
        record: &Event,
        now: Time,
    ) -> Result<Vec<Cite>, String> {
        scoring
            .open(db, record, now, &Says)
            .map(|_| Vec::new())
            .map_err(|e| e.to_string())
    }
}

fn claim(about: &str, behaviour: &str) -> Claim {
    Claim {
        about: e(about),
        situation: "Sam asks them to look at a draft section".into(),
        behaviour: behaviour.into(),
    }
}

fn confidence(memory: &Memory<'_>, id: &BeliefId) -> f64 {
    let c = memory.belief(id).unwrap().unwrap().belief.confidence;
    (c * 1000.0).round() / 1000.0
}

fn versions(memory: &Memory<'_>, id: &BeliefId) -> usize {
    memory.versions(id).unwrap().len()
}

#[test]
fn a_cited_forecast_moves_its_belief_once_a_late_correction_compensates_once_and_replays_change_neither()
 {
    let db = world("cited");
    let memory = Memory::open(&db).unwrap();
    // Two beliefs you stated before you wrote to them, and one stated after you wrote,
    // before the import: later evidence, which the forecast must not cite.
    let maya = memory
        .state(
            &claim(MAYA, "replies within the working day"),
            t("2026-12-01T09:00:00Z"),
        )
        .unwrap();
    let dan = memory
        .state(
            &claim(DAN, "replies within the working day"),
            t("2026-12-01T09:00:00Z"),
        )
        .unwrap();
    let later = memory
        .state(
            &claim(MAYA, "replies with notes in the margin"),
            t("2026-12-07T10:30:00Z"),
        )
        .unwrap();

    // You write to both at 10:00; the import at 10:45 opens a forecast for each.
    let hooks = wire::hooks::<Citing>(&db);
    add(&db, "first.mbox", &*hooks, t("2026-12-07T10:45:00Z"));
    drop(hooks);
    assert_eq!(count(&db, "SELECT count(*) FROM forecasts"), 2);
    let cited: Vec<(String, String)> = db
        .read_sql(|c| {
            let mut q =
                c.prepare("SELECT belief, expects FROM memory_citations ORDER BY belief")?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })
        .unwrap();
    let mut want = vec![
        (maya.to_string(), "yes".to_owned()),
        (dan.to_string(), "yes".to_owned()),
    ];
    want.sort();
    assert_eq!(
        cited, want,
        "the belief stated after the stimulus is not cited"
    );
    assert_eq!(versions(&memory, &later), 1);

    // Maya replies at noon; Dan does not, and a later message shows the mail was read
    // past his due time. Each belief moves once: 0.10 × (outcome − stated).
    let hooks = wire::hooks::<Citing>(&db);
    add(&db, "later.mbox", &*hooks, t("2026-12-10T09:30:00Z"));
    drop(hooks);
    assert_eq!(
        confidence(&memory, &maya),
        0.638,
        "0.60 + 0.10 × (1 − 0.62)"
    );
    assert_eq!(confidence(&memory, &dan), 0.573, "0.60 + 0.10 × (0 − 0.27)");
    assert_eq!((versions(&memory, &maya), versions(&memory, &dan)), (2, 2));

    // A replay of the file, and the scheduled settle, change neither.
    let hooks = wire::hooks::<Citing>(&db);
    let replay = add(&db, "later.mbox", &*hooks, t("2026-12-10T09:45:00Z"));
    drop(hooks);
    assert_eq!(replay.added, 0);
    let settled = remember::settle(&db, t("2026-12-10T09:50:00Z")).unwrap();
    assert_eq!(settled, memory::Settled::default());
    assert_eq!(
        (confidence(&memory, &maya), confidence(&memory, &dan)),
        (0.638, 0.573)
    );
    assert_eq!((versions(&memory, &maya), versions(&memory, &dan)), (2, 2));

    // Dan's reply from Monday 11:00 arrives late. The Ledger corrects his row, and his
    // belief's step is compensated, once.
    let hooks = wire::hooks::<Citing>(&db);
    assert_eq!(
        add(&db, "late.mbox", &*hooks, t("2026-12-10T10:00:00Z")).added,
        1
    );
    drop(hooks);
    assert_eq!(count(&db, "SELECT count(*) FROM corrections"), 1);
    assert_eq!(
        confidence(&memory, &dan),
        0.6,
        "the step of −0.027 is reversed"
    );
    assert_eq!(versions(&memory, &dan), 3);
    assert_eq!(
        confidence(&memory, &maya),
        0.638,
        "Maya's row was not corrected"
    );

    // A replay of the late file, and the scheduled settle, change neither.
    let hooks = wire::hooks::<Citing>(&db);
    assert_eq!(
        add(&db, "late.mbox", &*hooks, t("2026-12-10T10:15:00Z")).added,
        0
    );
    drop(hooks);
    remember::settle(&db, t("2026-12-10T10:30:00Z")).unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM corrections"), 1);
    assert_eq!(
        (confidence(&memory, &maya), confidence(&memory, &dan)),
        (0.638, 0.6)
    );
    assert_eq!((versions(&memory, &maya), versions(&memory, &dan)), (2, 3));
    assert_eq!(versions(&memory, &later), 1, "never cited, never moved");
}

/// A sync that settles with no fresh append to reuse (another writer linked first) runs
/// the plain settle hook. It steps cited beliefs, and compensates a correction, the same.
#[test]
fn the_plain_settle_hook_steps_cited_beliefs_and_compensates_a_correction() {
    let db = world("plain-settle");
    let memory = Memory::open(&db).unwrap();
    let at = t("2026-12-01T09:00:00Z");
    let maya = memory
        .state(&claim(MAYA, "replies within the working day"), at)
        .unwrap();
    let dan = memory
        .state(&claim(DAN, "replies within the working day"), at)
        .unwrap();
    let hooks = wire::hooks::<Citing>(&db);
    add(&db, "first.mbox", &*hooks, t("2026-12-07T10:45:00Z"));

    // The later records are stored with no hooks; the plain hook settles them.
    add(&db, "later.mbox", &NoHooks, t("2026-12-10T09:30:00Z"));
    hooks.settle(&db, t("2026-12-10T09:30:00Z")).unwrap();
    assert_eq!(
        (confidence(&memory, &maya), confidence(&memory, &dan)),
        (0.638, 0.573)
    );
    add(&db, "late.mbox", &NoHooks, t("2026-12-10T10:00:00Z"));
    hooks.settle(&db, t("2026-12-10T10:00:00Z")).unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM corrections"), 1);
    assert_eq!(
        confidence(&memory, &dan),
        0.6,
        "the step of −0.027 is reversed"
    );
}

#[test]
fn the_door_refuses_a_citation_that_names_later_evidence_or_does_not_fit_the_forecast() {
    let db = world("door");
    let memory = Memory::open(&db).unwrap();
    let before = t("2026-12-01T09:00:00Z");
    let maya = memory
        .state(&claim(MAYA, "replies within the working day"), before)
        .unwrap();
    let dan = memory
        .state(&claim(DAN, "replies within the working day"), before)
        .unwrap();
    let closed = memory
        .state(&claim(MAYA, "replies before lunch"), before)
        .unwrap();
    memory
        .contradict(&closed, t("2026-12-02T09:00:00Z"))
        .unwrap();
    let later = memory
        .state(
            &claim(MAYA, "replies with notes in the margin"),
            t("2026-12-07T10:30:00Z"),
        )
        .unwrap();

    // A forecast for Maya, opened by your message at 10:00, with no citation.
    let now = t("2026-12-07T10:45:00Z");
    add(&db, "first.mbox", &*wire::hooks::<Plain>(&db), now);
    let ledger = scoring::ledger::Ledger::read(&db, now).unwrap();
    let forecast = ledger
        .forecasts()
        .iter()
        .find(|f| f.question.subject.as_str() == MAYA)
        .expect("a forecast for Maya")
        .clone();
    let events = db
        .read(
            kernel::api::LogId::Observed,
            &kernel::api::Cut { recorded_at: now },
        )
        .unwrap()
        .rows;
    let stimulus = events
        .into_iter()
        .find_map(|r| match r {
            kernel::api::Row::Event(e) if e.at == forecast.question.opened => Some(e),
            _ => None,
        })
        .expect("your message");
    assert!(
        body_of(&stimulus).contains("Could you both"),
        "your message to both"
    );

    // The job extracts the thread after your message: a belief about Maya, from her
    // message at 09:00, written at 10:45. Its evidence is older than your message, but the
    // forecast could not have seen it.
    let gw = gateway(db.root(), Stored::from_fixture());
    let done = remember::remember(&db, Some(&gw), now).unwrap();
    assert_eq!(done.extracted, 1, "{done:?}");
    let extracted = memory
        .beliefs(&e(MAYA), now)
        .unwrap()
        .into_iter()
        .find(|v| v.claim.situation == "she shares a draft for review")
        .expect("the belief the job extracted")
        .belief;
    assert!(
        extracted.valid_from < stimulus.at && extracted.recorded_at > stimulus.at,
        "{extracted:?}"
    );
    let extracted = extracted.id;

    let cite = |belief: &BeliefId, expects: &str| Cite {
        forecast: forecast.id.clone(),
        belief: belief.clone(),
        expects: expects.into(),
        situation: Vec::new(),
    };
    let mut other = cite(&maya, "yes");
    other.forecast = kernel::nouns::ForecastId::new("no-such-forecast");
    let cites = vec![
        cite(&later, "yes"),
        cite(&extracted, "yes"),
        cite(&dan, "yes"),
        cite(&closed, "yes"),
        cite(&maya, "maybe"),
        other,
        cite(&maya, "yes"),
    ];
    let done = remember::cite(&db, &stimulus, &cites, now).unwrap();
    assert_eq!(done.recorded, 1, "{done:?}");
    let refused: Vec<&BeliefId> = done.refused.iter().map(|(c, _)| &c.belief).collect();
    assert_eq!(
        refused,
        vec![&later, &extracted, &dan, &closed, &maya, &maya],
        "{done:?}"
    );
    assert_eq!(count(&db, "SELECT count(*) FROM memory_citations"), 1);

    // A citation that names your message from another record is refused too.
    let mut elsewhere = stimulus.clone();
    elsewhere.at = t("2026-12-07T09:00:00Z");
    let done = remember::cite(&db, &elsewhere, &[cite(&maya, "yes")], now).unwrap();
    assert_eq!((done.recorded, done.refused.len()), (0, 1));
}

fn body_of(e: &Event) -> String {
    e.fields
        .get("body_text")
        .and_then(|v| v.as_text())
        .unwrap_or_default()
        .to_owned()
}

/// A thread about no one you model is not passed over for good: it reaches memory once you
/// model someone in it.
#[test]
fn a_thread_about_no_one_you_model_waits_until_you_model_someone_in_it() {
    let db = no_one("unmodelled");
    add(&db, "first.mbox", &NoHooks, t("2026-12-07T10:30:00Z"));
    let done = remember::remember(&db, None, t("2026-12-07T11:00:00Z")).unwrap();
    assert_eq!(done, remember::Remembered::default());
    assert_eq!(count(&db, "SELECT count(*) FROM remember_records"), 0);

    person(&db, MAYA, "maya@example.org", t("2026-12-08T09:00:00Z"));
    let done = remember::remember(&db, None, t("2026-12-08T09:30:00Z")).unwrap();
    assert_eq!((done.stored, done.waiting), (1, 1), "{done:?}");
    assert_eq!(count(&db, "SELECT count(*) FROM memory_lines"), 2);
}

// ---------------------------------------------------------------------------
// Erasure

#[test]
fn erasing_a_person_leaves_nothing_of_theirs_in_ingest_or_derived_tables_and_is_not_undone() {
    let db = world("erase");
    let now = t("2026-12-07T10:30:00Z");
    add(&db, "first.mbox", &NoHooks, now);
    add(&db, "later.mbox", &NoHooks, t("2026-12-10T09:30:00Z"));

    // The first episode is extracted; the second is stored and waits for the model.
    let model = Stored::from_fixture();
    let gw = gateway(db.root(), model.clone());
    let done = remember::remember(&db, Some(&gw), now).unwrap();
    assert_eq!(done.extracted, 1, "{done:?}");
    // Nothing new is extracted without a model: the later thread waits, stored.
    let done = remember::remember(&db, None, t("2026-12-10T10:00:00Z")).unwrap();
    assert_eq!(
        (done.stored, done.extracted, done.waiting),
        (1, 0, 1),
        "{done:?}"
    );
    let held = table_text(&db, &["memory_"]);
    assert!(held.contains("The draft is in the shared folder."));
    assert!(held.contains("Done, two small notes in the margin."));

    let memory = Memory::open(&db).unwrap();
    memory.erase(&e(MAYA)).unwrap();

    // Memory and this module keep nothing of hers: no words, no claim, no address.
    let derived = table_text(&db, &["memory_", "remember_"]);
    for text in [
        "The draft is in the shared folder.",
        "Done, two small notes in the margin.",
        "puts it in the shared folder",
        "maya@example.org",
    ] {
        assert!(
            !derived.contains(text),
            "{text:?} is left in memory after erasure"
        );
    }
    // Ingest's tables name routes and handles, never a record's words.
    let threading = table_text(&db, &["ingest_"]);
    for text in [
        "The draft is in the shared folder.",
        "Done, two small notes",
    ] {
        assert!(!threading.contains(text), "{text:?} is in ingest's tables");
    }

    // The next run neither stores her thread again nor sends it to the model.
    let calls = model.calls().len();
    let done = remember::remember(&db, Some(&gw), t("2026-12-10T10:30:00Z")).unwrap();
    assert_eq!((done.stored, done.extracted), (0, 0), "{done:?}");
    assert_eq!(model.calls().len(), calls);
    let derived = table_text(&db, &["memory_"]);
    assert!(!derived.contains("Done, two small notes in the margin."));
    assert_eq!(count(&db, "SELECT count(*) FROM memory_episodes"), 0);
}

// ---------------------------------------------------------------------------
// The jobs

static JOB_MODEL: OnceLock<Stored> = OnceLock::new();

/// The gateway the scheduled job is given in this test: the stub, as the app's door
/// would give a configured endpoint.
struct StubDoor;

impl Door for StubDoor {
    fn gateway(db: &Db) -> Result<Option<Gateway>, String> {
        let model = JOB_MODEL.get_or_init(Stored::from_fixture).clone();
        Ok(Some(gateway(db.root(), model)))
    }
}

#[test]
fn the_remember_and_settle_beliefs_jobs_run_on_the_scheduler_after_scoring_settles() {
    let jobs = Jobs::new(vec![
        wire::jobs::<server::wire::Scored>(),
        remember::jobs::<StubDoor>(),
    ])
    .unwrap();
    let order: Vec<&str> = jobs.iter().map(|j| j.name).collect();
    assert_eq!(order, ["settle", "remember", "settle-beliefs"]);
    assert_eq!(jobs.module_of("remember"), Some("remember"));

    let db = world("jobs");
    let now = t("2026-12-07T10:30:00Z");
    add(&db, "first.mbox", &NoHooks, now);
    let scheduler = Scheduler::new(Jobs::new(vec![remember::jobs::<StubDoor>()]).unwrap());
    scheduler.start(&db, now).unwrap();
    scheduler.run_due(&db, now).unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM memory_episodes"), 1);
    let memory = Memory::open(&db).unwrap();
    assert_eq!(memory.beliefs(&e(MAYA), Time::LATEST).unwrap().len(), 1);

    // The app's door has no gateway yet: the episode is stored and waits.
    let db = world("jobs-app");
    add(&db, "first.mbox", &NoHooks, now);
    let scheduler = Scheduler::new(Jobs::new(vec![remember::jobs::<remember::NoModel>()]).unwrap());
    scheduler.start(&db, now).unwrap();
    scheduler.run_due(&db, now).unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM memory_episodes"), 1);
    assert_eq!(count(&db, "SELECT count(*) FROM memory_claims"), 0);
}

#[test]
fn an_unknown_local_setting_keeps_unmodeled_episodes() {
    let db = world("jobs-bad-config");
    let now = t("2026-12-07T10:30:00Z");
    add(&db, "first.mbox", &NoHooks, now);
    fs::write(
        db.root().join("local-model.json"),
        r#"{"port":1,"model":"replay","typo":true}"#,
    )
    .unwrap();
    let jobs = remember::jobs::<server::local_model::Records>();
    let scheduler = Scheduler::new(Jobs::new(vec![jobs]).unwrap());
    scheduler.start(&db, now).unwrap();
    scheduler.run_due(&db, now).unwrap();
    assert_eq!(count(&db, "SELECT count(*) FROM memory_episodes"), 1);
}
