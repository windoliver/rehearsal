//! Opt-in per data folder. A model name and a port allow title recall only.
//! Records and the substantially more expensive fidelity evaluation each
//! require their own explicit opt-in. Nothing here launches a model server.
mod history;
pub mod setup;

use crate::remember::Door;
use advisor::rehearse::{self, Voice};
use evals::persona::{Ask, Persona};
use gateway::{Content, EndpointSettings, Gateway, Price, Registry, Request, Settings, Tier};
use kernel::nouns::{EntityId, Time};
use learn::fidelity::{self, Inputs, Setup};
use memory::{Memory, persona::Situation};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use store::Db;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    port: std::num::NonZeroU16,
    model: String,
    #[serde(default)]
    allow_records: bool,
    #[serde(default)]
    evaluate_voice: bool,
}

impl Config {
    fn read(db: &Db) -> Result<Option<Self>, String> {
        let path = db.root().join("local-model.json");
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("Cannot read local-model.json".into()),
        };
        let config: Self = serde_json::from_slice(&bytes)
            .map_err(|_| "Check the model name and local port in local-model.json")?;
        config.checked().map(Some)
    }

    /// The rules a configuration meets, whether written by hand or from Sources.
    fn checked(self) -> Result<Self, String> {
        if self.model.trim().is_empty()
            || self.model.len() > 200
            || (self.evaluate_voice && !self.allow_records)
        {
            return Err("Specify a local model. Voice evaluation requires record access.".into());
        }
        Ok(self)
    }

    fn settings(&self) -> Settings {
        let endpoint = EndpointSettings {
            dialect: gateway::Dialect::Local,
            url: format!("http://127.0.0.1:{}", self.port),
            key_env: None,
            approved_for_work: self.allow_records,
            models: [Tier::Small, Tier::Mid, Tier::Strong]
                .map(|t| (t, self.model.clone()))
                .into(),
            prices: [(
                self.model.clone(),
                Price {
                    input: 0.,
                    output: 0.,
                },
            )]
            .into(),
            batch_percent: None,
            batch_poll_ms: 1000,
            timeout_secs: 60,
        };
        Settings {
            personal: "local".into(),
            work: self.allow_records.then(|| "local".into()),
            endpoints: [("local".into(), endpoint)].into(),
            sources: Default::default(),
            budget: 0.,
            check_every: None,
        }
    }

    fn connect(&self, db: &Db, rubrics: &[judge::Rubric]) -> Result<Gateway, String> {
        let mut registry = Registry::default();
        for p in [
            intake::methods::recall_prompt(),
            intake::naming_prompt(),
            intake::things::drafting_prompt(),
            memory::extraction_prompt(),
            advisor::situations::asks::prompt(),
        ] {
            let name = p.name.clone();
            let version = p.version;
            registry
                .add(p)
                .and_then(|_| registry.pin(&name, version))
                .map_err(|e| e.to_string())?;
        }
        rehearse::register(&mut registry).map_err(|e| e.to_string())?;
        judge::rubric::register(&mut registry, rubrics).map_err(|e| e.to_string())?;
        let store = Db::open(db.root()).map_err(|_| "Cannot open the local model cache")?;
        Gateway::open(Arc::new(store), self.settings(), registry).map_err(|e| e.to_string())
    }
}

/// The two doors are deliberately separate. Naming a book never opts
/// a folder into processing its mail, files or transcripts.
pub struct Local;
pub struct Records;
impl Door for Local {
    fn gateway(db: &Db) -> Result<Option<Gateway>, String> {
        Config::read(db)?
            .map(|cfg| cfg.connect(db, &[]))
            .transpose()
    }
}
impl Door for Records {
    fn gateway(db: &Db) -> Result<Option<Gateway>, String> {
        Config::read(db)
            .ok()
            .flatten()
            .filter(|c| c.allow_records)
            .map(|cfg| cfg.connect(db, &[]))
            .transpose()
    }
}

struct Model<'a> {
    db: &'a Db,
    gateway: Gateway,
    setup: Setup,
    rubric: judge::Rubric,
}
impl<'a> Model<'a> {
    fn open(db: &'a Db) -> Option<Self> {
        let config = Config::read(db)
            .ok()
            .flatten()
            .filter(|c| c.evaluate_voice)?;
        let rubric = judge::rubric::load(&db.root().join("packs/people"))
            .ok()?
            .into_iter()
            .find(|r| r.rubric == "people/stance")?;
        let gateway = config.connect(db, std::slice::from_ref(&rubric)).ok()?;
        let setup = Setup {
            prompts: kernel::ledger::digest(&(
                "local-paired-v1",
                config.port,
                rehearse::prompt().instructions,
                rubric.prompt().instructions,
            )),
            model: config.model,
        };
        Some(Self {
            db,
            gateway,
            setup,
            rubric,
        })
    }
    fn snapshot(&self, person: &EntityId, frame: Time) -> Result<Option<fidelity::Card>, String> {
        let situation = Situation {
            person: person.clone(),
            frame: Time(frame.0.saturating_sub(1)),
            text: "Earlier direct messages and requests".into(),
            budget: 1200,
            trust: Default::default(),
        };
        let memory = Memory::open(self.db).map_err(|_| "Memory unavailable")?;
        let p = memory
            .persona(&situation)
            .map_err(|_| "Cannot reconstruct the earlier card")?;
        if p.words.is_empty() && p.rows.is_empty() {
            return Ok(None);
        }
        Ok(Some(fidelity::Card::from_persona(
            p,
            self.gateway.settings(),
        )))
    }
}

impl rehearse::Wire for Local {
    fn voice(db: &Db) -> Option<Box<dyn Voice + '_>> {
        Some(Box::new(Model::open(db)?))
    }
    /// A first draft reads a record, so it needs the records opt-in.
    fn writer(db: &Db) -> Option<Gateway> {
        Records::gateway(db).ok().flatten()
    }
}

impl fidelity::job::Wire for Local {
    fn inputs(db: &Db) -> Option<Box<dyn Inputs + '_>> {
        Some(Box::new(Model::open(db)?))
    }
}

impl Voice for Model<'_> {
    fn setup(&self) -> Option<Setup> {
        Some(self.setup.clone())
    }
    fn gateway(&self) -> &Gateway {
        &self.gateway
    }
    fn card(&self, p: &EntityId, t: Time) -> Result<Option<rehearse::Card>, String> {
        Ok(self.snapshot(p, t)?.map(|c| rehearse::Card {
            text: c.text,
            label: c.label,
        }))
    }
}

// Use the exact prompt and reply format used for practice after a pass.
// The evaluator never sends the real reply, its timing or the judge's label.
impl Persona for Model<'_> {
    fn stances(&self, asks: &[Ask]) -> Result<Vec<Option<u8>>, String> {
        let requests: Vec<_> = asks
            .iter()
            .map(|a| {
                Request::new(rehearse::PROMPT, a.seed)
                    .with(Content::derived(a.card, a.label))
                    .with(Content::record(a.source.clone(), a.id, a.text))
            })
            .collect();
        self.gateway
            .batch::<rehearse::Reply>(&requests)
            .into_iter()
            .map(
                |answer| match answer.map_err(|_| "Local evaluation failed")?.outcome {
                    gateway::Outcome::Value(r)
                        if (1..=5).contains(&r.stance) && !r.says.trim().is_empty() =>
                    {
                        Ok(Some(r.stance))
                    }
                    _ => Ok(None),
                },
            )
            .collect()
    }
}
impl Inputs for Model<'_> {
    fn setup(&self) -> Option<Setup> {
        Some(self.setup.clone())
    }
    fn persona(&self) -> &dyn Persona {
        self
    }
    fn seed(&self) -> u64 {
        17
    }
    fn delay_buckets(&self) -> Vec<String> {
        vec!["hour".into(), "day".into(), "later".into()]
    }
    fn card(&self, p: &EntityId, t: Time) -> Result<Option<fidelity::Card>, String> {
        self.snapshot(p, t)
    }
    fn dates(&self, now: Time) -> Result<Vec<fidelity::Dates>, String> {
        Ok(history::pairs(self.db, now)?
            .into_iter()
            .map(|pair| pair.dates)
            .collect())
    }
    fn cases(&self, now: Time) -> Result<Vec<fidelity::Case>, String> {
        history::cases(self, now)
    }
}
