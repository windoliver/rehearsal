//! Shared by the advisor's tests: the people pack's invented world, data folders, and a
//! model that answers in this process through the gateway's port. No test reaches a
//! paid or live endpoint: the only endpoint is [`Model`], and its url is under
//! `.invalid`, which never resolves. Every name and text here is invented.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use advisor::runs::{Ask, Runs};
use gateway::{Dialect, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier};
use kernel::api::{Call, LogId, ModelError, ModelPort, Reply, Row, Store};
use kernel::engine::World;
use kernel::nouns::{BehaviourId, ChoiceTemplateId, EntityId, Event, EventType, Time, Value};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use kernel::schema::{Grounding, Target};
use store::Db;

pub fn t(text: &str) -> Time {
    Time::parse(text).unwrap()
}

/// After every fixture record: the frame's cut.
pub fn now() -> Time {
    t("2026-03-20T09:00:00Z")
}

/// The frame's as-of time: after the fortnight the fixtures cover.
pub fn as_of() -> Time {
    t("2026-03-16T09:00:00Z")
}

pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("advisor")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A new data folder holding the people pack's observed log.
pub fn folder(name: &str) -> Arc<Db> {
    let db = Arc::new(Db::create(&scratch(name)).expect("a new data folder"));
    let (_, events) = people();
    observe(&db, &events);
    db
}

/// Append events to the observed log, each at the time the app learned of it.
pub fn observe(db: &Db, events: &[Event]) {
    let mut by_time: BTreeMap<Time, Vec<Row>> = BTreeMap::new();
    for e in events {
        by_time
            .entry(e.recorded_at)
            .or_default()
            .push(Row::Event(e.clone()));
    }
    for (at, rows) in by_time {
        db.append(LogId::Observed, at, &rows, None).unwrap();
    }
}

fn pack_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
}

/// The people pack's invented world and observed log.
pub fn people() -> (World, Vec<Event>) {
    let pack = load_pack(&pack_dir(), &[]).expect("the people pack loads");
    let fixtures = load_fixtures(&pack).expect("its fixtures load");
    (fixtures.world, fixtures.events)
}

pub const VOICE_REPLY: &str = "people/reply_voice-v1";

/// The people world with a person's reply voiced: the assumed reply behaviour stands
/// down, and a voice behaviour answers a message or a question, two hours later if at
/// all.
pub fn voiced() -> World {
    let (mut world, _) = people();
    let assumed = BehaviourId::new("people/reply_assumed-v1");
    let mut def = world.schema.behaviours[&assumed].clone();
    world.schema.behaviours.get_mut(&assumed).unwrap().active = false;
    def.behaviour = BehaviourId::new(VOICE_REPLY);
    def.about = "what a person says to a message or a question, and whether they reply".into();
    def.governs = Target::Event(EventType::new("people/replied"));
    def.form = "voice".into();
    def.form_version = "1".into();
    def.grounding = Grounding::Voice;
    def.settable = Vec::new();
    def.assumed = None;
    def.params = BTreeMap::from([
        ("delay".to_owned(), Value::Number(2.0)),
        ("unit".to_owned(), Value::Text("hours".into())),
    ]);
    world.schema.behaviours.insert(def.behaviour.clone(), def);
    world
}

pub fn choice(name: &str) -> ChoiceTemplateId {
    ChoiceTemplateId::new(format!("people/{name}"))
}

/// An ask about Maya with these choices, at the default run counts.
pub fn ask(choices: &[&str]) -> Ask {
    Ask {
        subject: EntityId::new("maya"),
        choices: choices.iter().map(|c| choice(c)).collect(),
        situation: "the storage cutover date".into(),
        lead: None,
        weights: BTreeMap::new(),
        as_of: as_of(),
        horizon: None,
        wider: false,
        seed: 7,
        runs: Runs::default(),
        candidates: Vec::new(),
    }
}

/// What the model says to one call.
pub type Answerer = dyn Fn(&Call) -> Result<String, String> + Send + Sync;

/// A model in this process: it answers each call with a function of the call, keeps
/// every call, and fails every call while `failing` is on.
pub struct Model {
    pub calls: Mutex<Vec<Call>>,
    pub failing: AtomicBool,
    answer: Box<Answerer>,
}

impl Model {
    pub fn new(
        answer: impl Fn(&Call) -> Result<String, String> + Send + Sync + 'static,
    ) -> Arc<Model> {
        Arc::new(Model {
            calls: Mutex::new(Vec::new()),
            failing: AtomicBool::new(false),
            answer: Box::new(answer),
        })
    }

    /// Replies when the call's seed says so; otherwise stays silent.
    pub fn replying() -> Arc<Model> {
        Model::new(|c| Ok(reply_by_seed(c)))
    }

    pub fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

/// A reply in three of four calls, by the call's seed.
pub fn reply_by_seed(c: &Call) -> String {
    if c.seed.is_multiple_of(4) {
        say("", "nothing")
    } else {
        say(
            "Thanks, I will look at it this afternoon.",
            "people/replied",
        )
    }
}

pub fn say(says: &str, does: &str) -> String {
    serde_json::json!({"says": says, "does": does}).to_string()
}

struct Shared(Arc<Model>);

impl ModelPort for Shared {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.0.calls.lock().unwrap().push(call.clone());
        if self.0.failing.load(Ordering::SeqCst) {
            return Err(ModelError("the stub model is down".into()));
        }
        (self.0.answer)(call)
            .map(|text| Reply {
                text,
                finish_reason: "stop".into(),
            })
            .map_err(ModelError)
    }
}

/// A gateway on `db` whose one endpoint is `model`, with a small and a mid model, each
/// costing `price` dollars per million tokens, and `budget` dollars to spend.
pub fn gateway(db: &Arc<Db>, model: &Arc<Model>, budget: f64, price: f64) -> Arc<Gateway> {
    let models: BTreeMap<Tier, String> = [
        (Tier::Small, "small-model"),
        (Tier::Mid, "mid-model"),
        (Tier::Strong, "strong-model"),
    ]
    .into_iter()
    .map(|(t, m)| (t, m.to_owned()))
    .collect();
    let prices = models
        .values()
        .map(|m| {
            (
                m.clone(),
                Price {
                    input: price,
                    output: price,
                },
            )
        })
        .collect();
    let main = EndpointSettings {
        dialect: Dialect::Local,
        url: "http://model.invalid".into(),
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
        budget,
        check_every: None,
    };
    let mut registry = Registry::default();
    forms::voice::register(&mut registry).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn gateway::Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(Shared(model.clone()))) as Arc<dyn gateway::Endpoint>,
    )]
    .into();
    Arc::new(Gateway::with_endpoints(db.clone(), settings, registry, endpoints).unwrap())
}

/// A free gateway with plenty of budget.
pub fn free(db: &Arc<Db>, model: &Arc<Model>) -> Arc<Gateway> {
    gateway(db, model, 100.0, 0.0)
}
