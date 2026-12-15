//! Shared by rehearsal's tests (package 4.3) in the advisor, the server and the command:
//! the people pack's invented world with three more invented people, Ann, Cal and Dee;
//! the fidelity test of package 3.5 run on them first, from its own fixture; and persona
//! replies stored for every rehearsal turn, which the gateway reaches through a model port
//! that only looks them up. No test calls a model. Every name and text here is invented.
//!
//! A test file that includes it also includes the fidelity gate's test support as
//! `fidelity_support`.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use advisor::rehearse::{self, Card, Voice};
use gateway::{Endpoint, Gateway, Label, Port, Registry};
use kernel::api::{Call, ModelError, ModelPort, Reply};
use kernel::engine::World;
use kernel::nouns::{
    Entity, EntityId, EventId, ForecastId, KindId, Relation, RelationTypeId, SourceId, Span, Time,
};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use learn::fidelity::{Fidelity, Setup};
use memory::{Claim, Episode, Line, Memory, Outcome};
use store::Db;

use crate::fidelity_support::{self as fid, Fixture, Who, ann, cal, dee};

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("rehearse")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// The people pack, in the repository.
pub fn pack_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
}

/// Ann passes the fidelity test, Cal fails it, and Dee has 299 replies: not tested.
pub fn everyone() -> [Who; 3] {
    [ann(340), cal(340), dee(299)]
}

/// The people pack's world, with Ann, Cal and Dee in it. Ann reports to Maya.
pub fn world() -> World {
    let pack = load_pack(&pack_dir(), &[]).expect("the people pack loads");
    let mut world = load_fixtures(&pack).expect("its fixtures load").world;
    for name in ["ann", "cal", "dee"] {
        world.entities.insert(
            EntityId::new(name),
            Entity {
                id: EntityId::new(name),
                kind: KindId::new("people/person"),
                keys: BTreeMap::from([("handle".to_owned(), name.to_owned())]),
                stated: BTreeMap::new(),
            },
        );
    }
    world.relations.push(Relation {
        kind: RelationTypeId::new("people/reports_to"),
        from: EntityId::new("ann"),
        to: EntityId::new("maya"),
        since: fid::start(),
        until: None,
    });
    world
}

/// The folder every test starts from, made once: the fidelity test run at [`fid::t0`]
/// under prompt set A. Ann passed, Cal failed, and Dee is not tested.
fn template() -> &'static Path {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let db = Db::create(&scratch("rehearse-template")).expect("a new data folder");
        Fidelity::open(&db)
            .unwrap()
            .tick(&fixture("A"), fid::t0())
            .unwrap();
        db.root().to_path_buf()
    })
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// A copy of the template folder, for one test.
pub fn folder(name: &str) -> Arc<Db> {
    let dir = scratch(name);
    copy_dir(template(), &dir);
    Arc::new(Db::open(&dir).expect("the copied data folder opens"))
}

/// A copy of the template folder laid out for a server: the people pack in `packs/`, its
/// kinds and the world's people in the store, and `settings.toml` as given.
pub fn served(name: &str, settings: &str) -> PathBuf {
    prepare_server(folder(name).root().to_path_buf(), settings)
}

/// Build an isolated replay at a chosen clock, including the fidelity check.
pub fn served_at(name: &str, settings: &str, at: Time) -> PathBuf {
    let db = Db::create(&scratch(name)).unwrap();
    Fidelity::open(&db)
        .unwrap()
        .tick(&fixture("A"), at)
        .unwrap();
    prepare_server(db.root().to_path_buf(), settings)
}

fn prepare_server(root: PathBuf, settings: &str) -> PathBuf {
    copy_dir(&pack_dir(), &root.join("packs/people"));
    let db = Db::open(&root).unwrap();
    let pack = load_pack(&pack_dir(), &[]).expect("the people pack loads");
    for kind in pack.schema.kinds.values() {
        db.put_kind(kind, fid::start()).unwrap();
    }
    for e in world().entities.values() {
        db.put_entity(e, fid::start()).unwrap();
    }
    fs::write(root.join("settings.toml"), settings).unwrap();
    root
}

/// Settings under which every source may reach the stored replies' endpoint: no one is
/// local-only.
pub const HOSTED: &str = "[endpoints]\ndefault = \"main\"\nwork = \"main\"\n";

/// The app's default endpoints: every source stays on the local model.
pub const LOCAL: &str = "[endpoints]\ndefault = \"local\"\nwork = \"local\"\n";

/// The fidelity fixture for Ann, Cal and Dee under prompt set `p`, with stored replies
/// for Ann's next hundred replies too, for when they come in.
pub fn fixture(p: &str) -> Fixture {
    Fixture::new(
        &everyone(),
        &[ann(440), cal(340), dee(299)],
        fid::prompts(p),
    )
}

// ---------------------------------------------------------------------------
// Stored persona replies

/// The persona replies stored for rehearsal turns. A reply is keyed by whose card the
/// prompt carries and the call's seed: its stance is the seed's, and its words name the
/// person and the seed, so a test can tell one sample from another. A call that carries
/// no card it knows fails, as a replay miss does. Every call is counted, with its seed.
#[derive(Default)]
pub struct Replies {
    pub seeds: Mutex<Vec<u64>>,
    /// What each call's prompt carried, in order.
    pub prompts: Mutex<Vec<String>>,
}

impl Replies {
    pub fn calls(&self) -> usize {
        self.seeds.lock().unwrap().len()
    }

    pub fn seeds(&self) -> Vec<u64> {
        self.seeds.lock().unwrap().clone()
    }

    /// The stored reply for a person and a seed.
    pub fn stored(person: &str, seed: u64) -> (String, u8) {
        (
            format!("Stored reply {seed:x} from {person}: send me the dates in writing."),
            1 + (seed % 5) as u8,
        )
    }
}

/// The text between `start` and `end` in `text`, after the first `start`.
fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let len = text[from..].find(end)?;
    Some(&text[from..from + len])
}

/// The model port: answers a rehearsal persona call with the stored reply.
pub struct Stored(pub Arc<Replies>);

impl ModelPort for Stored {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        let card = between(&call.prompt, "<item from=\"derived\">\n", "\n</item>")
            .ok_or_else(|| ModelError("no card in the prompt".into()))?;
        let person = card
            .split(':')
            .next()
            .filter(|p| ["ann", "cal", "dee"].contains(p))
            .ok_or_else(|| ModelError("no stored reply for this card".into()))?;
        self.0.seeds.lock().unwrap().push(call.seed);
        self.0.prompts.lock().unwrap().push(call.prompt.clone());
        let (says, stance) = Replies::stored(person, call.seed);
        Ok(Reply {
            text: serde_json::json!({"says": says, "stance": stance}).to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

/// The gateway over a data folder of its own, with the rehearsal prompt pinned and the
/// stored replies as its one endpoint.
pub fn gateway(replies: &Arc<Replies>) -> Gateway {
    let db = Arc::new(Db::create(&scratch("rehearse-gateway")).expect("a new data folder"));
    let mut registry = Registry::default();
    rehearse::register(&mut registry).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(Stored(replies.clone()))) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, fid::settings(), registry, endpoints).expect("the gateway opens")
}

/// What a rehearsal is wired to in these tests: the fidelity fixture's set-up, the
/// gateway over stored replies, and each person's card from the fixture.
pub struct Wired {
    pub fixture: Arc<Fixture>,
    pub replies: Arc<Replies>,
    pub gateway: Gateway,
}

impl Wired {
    pub fn new(fixture: Arc<Fixture>) -> Wired {
        let replies = Arc::new(Replies::default());
        Wired {
            gateway: gateway(&replies),
            replies,
            fixture,
        }
    }

    /// The model or prompt set changes.
    pub fn set(&self, setup: Setup) {
        self.fixture.set(setup);
    }
}

impl Voice for Wired {
    fn setup(&self) -> Option<Setup> {
        Some(self.fixture.current())
    }

    fn gateway(&self) -> &Gateway {
        &self.gateway
    }

    fn card(&self, person: &EntityId, _frame: Time) -> Result<Option<Card>, String> {
        Ok(self
            .fixture
            .people
            .iter()
            .find(|w| w.name == person.as_str())
            .map(|w| Card {
                text: fid::card_text(w.name, w.card),
                label: Label::default(),
            }))
    }
}

/// The wired voice by reference, as a server's wire hands it out.
impl Voice for &Wired {
    fn setup(&self) -> Option<Setup> {
        (*self).setup()
    }

    fn gateway(&self) -> &Gateway {
        (*self).gateway()
    }

    fn card(&self, person: &EntityId, frame: Time) -> Result<Option<Card>, String> {
        (*self).card(person, frame)
    }
}

/// Every key of a JSON value, at any depth, and every string in it, as one text: what a
/// test searches for a leaked prediction.
pub fn raw(v: &serde_json::Value) -> String {
    v.to_string()
}

/// The words a released reply would carry, for any seed: no payload of a closed gate
/// may hold them.
pub fn leaks(payload: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for word in [
        "Stored reply",
        "\"stance\"",
        "\"spread\"",
        "\"samples\"",
        "\"seeds\"",
        "\"shown\":{",
        "\"predictions\"",
    ] {
        if payload.contains(word) {
            found.push(word);
        }
    }
    found
}

// ---------------------------------------------------------------------------
// Stored first drafts (issue #132)

/// The draft stored for a "send them the message now" choice.
pub const SEND_DRAFT: &str =
    "Here are the launch dates you asked for: [dates]. I will confirm them in writing by [day].";
/// The draft stored for an "ask them what they think" choice.
pub const ASK_DRAFT: &str =
    "Before I set the launch dates, which week suits you better: [week one] or [week two]?";
/// What each stored draft assumed.
pub const ASSUMED: [&str; 2] = [
    "The launch dates are settled on your side.",
    "A short message is enough here.",
];

/// The model port for first drafts: answers the first-draft prompt with the draft stored
/// for the choice its prompt names, and keeps every prompt it saw. Any other prompt
/// fails, as a replay miss does.
pub struct Drafts(pub Arc<Mutex<Vec<String>>>);

impl ModelPort for Drafts {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        let draft = if call.prompt.contains("send them the message now") {
            SEND_DRAFT
        } else if call.prompt.contains("ask them what they think") {
            ASK_DRAFT
        } else {
            return Err(ModelError("no stored draft for this prompt".into()));
        };
        self.0.lock().unwrap().push(call.prompt.clone());
        Ok(Reply {
            text: serde_json::json!({"draft": draft, "assumed": ASSUMED}).to_string(),
            finish_reason: "end_turn".into(),
        })
    }
}

/// The gateway first drafts are written through in these tests: over the folder's own
/// database, so its cache and call log stay with the folder as the app's do, with the
/// rehearsal prompts pinned and the stored drafts as its one endpoint, under the fidelity
/// fixture's settings: its source `mail` is personal, any other is work, and the endpoint
/// is not approved for work data.
pub fn writer(db: &Db, seen: &Arc<Mutex<Vec<String>>>) -> Gateway {
    let mut registry = Registry::default();
    rehearse::register(&mut registry).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(Drafts(seen.clone()))) as Arc<dyn Endpoint>,
    )]
    .into();
    let db = Arc::new(Db::open(db.root()).expect("the data folder opens"));
    Gateway::with_endpoints(db, fid::settings(), registry, endpoints).expect("the gateway opens")
}

/// First-draft calls in a folder's gateway log, by outcome: `stored` reached the model,
/// `hit` was read from the cache.
pub fn first_draft_log(db: &Db, outcome: &str) -> usize {
    writer(db, &Arc::default())
        .log()
        .unwrap()
        .iter()
        .filter(|row| row.prompt.starts_with(rehearse::FIRST) && row.outcome == outcome)
        .count()
}

/// Counts by key, for a quick look at a spread.
pub fn counts(spread: &serde_json::Value) -> HashMap<u64, u64> {
    spread
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["stance"].as_u64().unwrap(), s["count"].as_u64().unwrap()))
        .collect()
}

// ---------------------------------------------------------------------------
// Ann's card in memory, for "Ask about" (Build 8).

/// Words of a message of Ann's dated after the question: no answer may read them.
pub const LATER: &str = "went straight to maya";

/// Ann's memory before `now`: one row drawn from three of her messages in three threads
/// and made active by three settled records, a candidate row, a row you stated, and a
/// message of hers that no row cites. One more message, about the same slip, is dated
/// after `now`.
pub fn remember_ann(db: &Db, now: Time) {
    let memory = Memory::open(db).unwrap();
    let ago = |d: i64| now.plus(Span(-d * 86_400));
    let line = |record: &str, at: Time, text: &str| Line {
        record: EventId::new(record),
        source: SourceId::new("mail"),
        at,
        from: "ann".to_owned(),
        text: text.to_owned(),
    };
    let store = |record: &str, thread: &str, at: Time, text: &str| {
        let episode = Episode {
            id: format!("ep-{record}"),
            thread: thread.to_owned(),
            about: vec![EntityId::new("ann")],
            lines: vec![line(record, at, text)],
            importance: 0.5,
        };
        memory
            .store_episode(&episode, at.plus(Span(3_600)))
            .unwrap();
    };
    let said = [
        (
            "ann-1",
            "th-1",
            40,
            "Which week, at the latest? Give me a range.",
        ),
        (
            "ann-2",
            "th-2",
            25,
            "A range please: the earliest and the latest day.",
        ),
        (
            "ann-3",
            "th-3",
            12,
            "Send me the range of dates before we talk.",
        ),
    ];
    for (record, thread, d, text) in said {
        store(record, thread, ago(d), text);
    }
    store(
        "ann-4",
        "th-4",
        ago(11),
        "Put the review time in writing, please.",
    );
    store(
        "ann-5",
        "th-5",
        now.plus(Span(86_400)),
        &format!("The date slipped and I {LATER}."),
    );

    let claim = |situation: &str, behaviour: &str| Claim {
        about: EntityId::new("ann"),
        situation: situation.to_owned(),
        behaviour: behaviour.to_owned(),
    };
    let proposed = ago(9);
    let slip = memory
        .propose(
            &claim("a date slips", "asks for a range of dates"),
            &said.map(|(record, ..)| EventId::new(record)),
            proposed,
        )
        .unwrap();
    for (j, (record, thread, d, _)) in said.iter().enumerate() {
        let outcome = Outcome {
            forecast: ForecastId::new(format!("fc-{record}")),
            row: format!("row-{record}"),
            record: EventId::new(*record),
            thread: (*thread).to_owned(),
            at: ago(*d),
            observed: 1.0,
            stated: 0.6,
            situation: Vec::new(),
        };
        memory
            .step(&slip, &outcome, proposed.plus(Span(j as i64 + 1)))
            .unwrap();
    }
    memory
        .propose(
            &claim("a date slips", "escalates to her manager"),
            &[EventId::new("ann-2")],
            ago(8),
        )
        .unwrap();
    memory
        .state(
            &claim("a review is moved", "wants the new time in writing"),
            ago(7),
        )
        .unwrap();
}
