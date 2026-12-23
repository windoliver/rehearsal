//! The runner: a run set as a job in the job table, played one seed at a time.
//!
//! A seed is a run: a variant of the world, a choice, and a run number. The run number
//! picks the random stream, so the same run number in each choice and each variant draws
//! the same numbers (common random numbers), and a sensitivity run differs from its base
//! run only by the input it flips.
//!
//! The voices in a run speak through one [`Channel`] per job, opened on the thread that
//! plays it. Each voice prompt holds the entity's card, built from memory and cut to the
//! records that reach that entity, and the text of the events in its view, which the
//! kernel limits to what reaches it (Done when 4).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use forms::voice::{self, Card, Channel, Fault, Spoken, VOICE};
use gateway::{Content, Gateway, Tier};
use kernel::api::{Cut, LogId, Observer, Row, Store};
use kernel::engine::{self, Forms, Run, World};
use kernel::ledger::{Forecast, Origin};
use kernel::nouns::{EntityId, Event, EventId, Time};
use kernel::questions::{AnswerShape, Distribution, Reading};
use memory::Memory;
use memory::persona::Situation;
use schedule::{JobTable, Lease, SeedState};
use scoring::ledger::{Ledger, is_live};
use scoring::own::{Answers, Own};
use store::Db;

use super::plan::{Plan, Variant};
use super::shown::{self, Anchor, Answer, Inputs, Records, SeedNow, Shown};
use super::tables::{self, Kept, SeedOf};
use super::{Ask, Error, LEAD_WITHIN};
use crate::triggers;

/// Tokens of card a voice prompt may carry.
const CARD_BUDGET: usize = 1_500;

/// What playing one seed came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Played {
    Done,
    /// The run failed: a call failed twice, was refused, or named an action outside its
    /// set, or the run could not be built. `again`: the seed has a try left and is back
    /// in the queue.
    Failed {
        why: String,
        again: bool,
    },
    /// A call was refused for budget; the job is paused.
    NeedsBudget(String),
}

/// What one step of a job did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Played(u32, Played),
    /// Seeds were added: more runs, or the sensitivity runs.
    Grew(u32),
    /// Every seed has ended and the result is kept.
    Settled,
    Paused(String),
    /// Nothing is queued, and a seed is still running elsewhere.
    Waiting,
}

/// A run played again from the cache.
#[derive(Clone, Debug, PartialEq)]
pub struct Replayed {
    pub run: Run,
    pub spoken: Spoken,
}

/// What every run of a job reads, built once.
struct Prepared {
    plan: Plan,
    history: Vec<Event>,
    worlds: BTreeMap<Variant, World>,
    /// For a choice whose runs play someone's own record, a reviewer's (#131) or a
    /// candidate's (#134): the world it plays, by variant and choice.
    owned: BTreeMap<(Variant, usize), World>,
    forms: Forms,
    channel: Option<Arc<Channel>>,
}

pub struct Runner<'a> {
    db: &'a Db,
    world: &'a World,
    gateway: Option<Arc<Gateway>>,
    replay: bool,
    prepared: Mutex<BTreeMap<String, Arc<Prepared>>>,
    drop_failed: bool,
    #[cfg(feature = "first-wording")]
    table_flaws: Vec<schedule::FirstWording>,
}

impl<'a> Runner<'a> {
    /// A runner over a data folder and the world its packs make. With no model, a voice
    /// behaviour cannot be built, and a run that needs one fails, visibly.
    pub fn new(db: &'a Db, world: &'a World) -> Result<Runner<'a>, Error> {
        tables::make(db)?;
        Ok(Runner {
            db,
            world,
            gateway: None,
            replay: false,
            prepared: Mutex::new(BTreeMap::new()),
            drop_failed: false,
            #[cfg(feature = "first-wording")]
            table_flaws: Vec::new(),
        })
    }

    /// Voices speak through this gateway.
    pub fn with_model(mut self, gateway: Arc<Gateway>) -> Runner<'a> {
        self.gateway = Some(gateway);
        self
    }

    /// Read every reply from the cache: no call reaches a model.
    pub fn replaying(mut self) -> Runner<'a> {
        self.replay = true;
        self
    }

    /// The runner with the rules as first worded, one switch per flaw.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(mut self, flaws: &[super::FirstWording]) -> Runner<'a> {
        use super::FirstWording;
        self.drop_failed = flaws.contains(&FirstWording::DropFailed);
        if flaws.contains(&FirstWording::NoResume) {
            self.table_flaws.push(schedule::FirstWording::NoResume);
        }
        self
    }

    fn table(&self) -> JobTable<'a> {
        #[cfg(feature = "first-wording")]
        if !self.table_flaws.is_empty() {
            return JobTable::as_first_worded(self.db, &self.table_flaws);
        }
        JobTable::new(self.db)
    }

    /// The model each tier names on the endpoint voices use, for the set-up key.
    fn models(&self, tiers: &[Tier]) -> Vec<String> {
        let Some(g) = &self.gateway else {
            return Vec::new();
        };
        let settings = g.settings();
        let Some(e) = settings.endpoints.get(&settings.personal) else {
            return Vec::new();
        };
        tiers
            .iter()
            .filter_map(|t| e.models.get(t).cloned())
            .collect()
    }

    /// Plan `ask` and make its job, with the first runs of each choice queued.
    pub fn create(&self, job: &str, ask: &Ask, now: Time) -> Result<Plan, Error> {
        let tiers = if ask.wider {
            forms::voice::WIDER_TIERS
        } else {
            forms::voice::NORMAL_TIERS
        };
        let models = self.models(tiers);
        let model = (!models.is_empty()).then(|| models.join(" + "));
        let estimate = if self
            .world
            .entities
            .get(&ask.subject)
            .is_some_and(|e| e.stated.contains_key("estimate"))
        {
            tables::estimate(self.db, ask.subject.as_str(), Time::LATEST)?
        } else {
            None
        };
        let answers = self.their_answers(ask, now)?;
        let plan = Plan::with_estimate(self.world, ask, model, now, estimate.as_ref(), answers)?;
        self.create_planned(job, plan, now)
    }

    /// What the subject's own answers to you show, from what was read before the as-of
    /// time. Candidates are each played at their own record instead.
    fn their_answers(&self, ask: &Ask, now: Time) -> Result<Option<Answers>, Error> {
        if !ask.candidates.is_empty() || !Answers::apply_to(self.world, &ask.subject) {
            return Ok(None);
        }
        let (events, marks) = triggers::observed_with_marks(self.db, now)?;
        let of = &ask.subject;
        Ok(Answers::count(
            self.world,
            of,
            &events,
            Some(&marks),
            ask.as_of,
        ))
    }

    /// The plan of run set `base` played under a future (issue 258): its own frame, seed,
    /// inputs and run counts. Refused, with the reason, when the future does not fit.
    pub fn plan_under(&self, base: &str, future: &crate::futures::Future) -> Result<Plan, Error> {
        tables::plan(self.db, base)?.under(self.world, future)
    }

    /// Make a job of a plan, with the first runs of each choice queued.
    pub fn create_planned(&self, job: &str, plan: Plan, now: Time) -> Result<Plan, Error> {
        let first: Vec<SeedOf> = batch(&plan, Variant::Base, 0, 0, plan.ask.runs.first);
        tables::create(self.db, job, &plan, now)?;
        let subject = format!("simulate:{}", plan.ask.subject);
        let input = serde_json::to_value(&plan.ask)?;
        self.table()
            .create(job, first.len() as u32, Some(&subject), Some(&input), now)?;
        tables::map_seeds(self.db, job, &first)?;
        Ok(plan)
    }

    pub fn plan(&self, job: &str) -> Result<Plan, Error> {
        tables::plan(self.db, job)
    }

    /// The run sets not done, oldest first, with their state.
    pub fn open(&self) -> Result<Vec<(String, String)>, Error> {
        tables::open(self.db)
    }

    /// List queued jobs before reading their world. A new subject can be
    /// imported while a scheduler is loading the installed packs.
    pub fn open_jobs(db: &Db) -> Result<Vec<(String, String)>, Error> {
        tables::make(db)?;
        tables::open(db)
    }

    /// Take seed `seed` of `job` if it is queued.
    pub fn take(&self, job: &str, seed: u32) -> Result<Option<Lease>, Error> {
        Ok(self.table().start(job, seed)?)
    }

    /// At start: every run in flight when the server stopped goes back in the queue.
    pub fn resume(&self) -> Result<u32, Error> {
        Ok(self.table().resume()?)
    }

    /// Let a job paused for budget run again. True if it was paused.
    pub fn unpause(&self, job: &str) -> Result<bool, Error> {
        tables::unpause(self.db, job)
    }

    fn prepared(&self, job: &str) -> Result<Arc<Prepared>, Error> {
        let mut cache = self.prepared.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(p) = cache.get(job) {
            return Ok(p.clone());
        }
        let plan = tables::plan(self.db, job)?;
        let p = Arc::new(self.prepare(plan)?);
        cache.insert(job.to_owned(), p.clone());
        Ok(p)
    }

    fn prepare(&self, plan: Plan) -> Result<Prepared, Error> {
        let frame = &plan.frame;
        let rows = self
            .db
            .read(
                LogId::Observed,
                &Cut {
                    recorded_at: frame.recorded_at,
                },
            )?
            .rows;
        let observed: Vec<Event> = rows
            .into_iter()
            .filter_map(|r| match r {
                Row::Event(e) => Some(e),
                _ => None,
            })
            .collect();
        let history = engine::history(&observed, frame.as_of, frame.recorded_at);
        // A change waiting on a reviewer plays that reviewer's own record (#131).
        let own = Own::fit(self.world, &plan.ask.subject, &history, None, frame.as_of);
        let mut worlds = BTreeMap::new();
        let mut owned = BTreeMap::new();
        for v in plan.variants() {
            let world = plan.world(self.world, v);
            for (i, choice) in plan.choices.iter().enumerate() {
                // A choice that asks one candidate plays that candidate's own (#134).
                let played = if plan.ask.candidates.is_empty() {
                    own.world_for(&world, &choice.change)
                } else {
                    Some(plan.world_for(self.world, v, i))
                };
                if let Some(mut w) = played {
                    plan.settle_future(&mut w);
                    owned.insert((v, i), w);
                }
            }
            worlds.insert(v, world);
        }
        let channel = match &self.gateway {
            Some(g) => Some(Arc::new(self.channel(g.clone(), &plan, &history)?)),
            None => None,
        };
        Ok(Prepared {
            plan,
            history,
            worlds,
            owned,
            forms: voice::forms(),
            channel,
        })
    }

    /// The channel voices speak through: each voiced entity's card, cut to the records
    /// that reach it, and the text of every record in the history that has one.
    fn channel(
        &self,
        gateway: Arc<Gateway>,
        plan: &Plan,
        history: &[Event],
    ) -> Result<Channel, Error> {
        let mut channel = Channel::new(gateway).sampling(plan.wordings, &plan.tiers);
        if self.replay {
            channel = channel.replaying();
        }
        let voiced: BTreeSet<&EntityId> = self
            .world
            .entities
            .values()
            .filter(|e| {
                self.world
                    .schema
                    .behaviours_of(&e.kind)
                    .any(|b| b.form == VOICE.form)
            })
            .map(|e| &e.id)
            .collect();
        if voiced.is_empty() {
            return Ok(channel);
        }
        let memory = Memory::open(self.db).map_err(|e| Error::Store(e.to_string()))?;
        let by_id: BTreeMap<&EventId, &Event> = history.iter().map(|e| (&e.id, e)).collect();
        let situation = if plan.ask.situation.trim().is_empty() {
            plan.choices
                .iter()
                .filter_map(|c| self.world.schema.choices.get(&c.template))
                .map(|c| c.about.clone())
                .collect::<Vec<_>>()
                .join("; ")
        } else {
            plan.ask.situation.clone()
        };
        for entity in voiced {
            let reaches = |record: &EventId| {
                by_id
                    .get(record)
                    .is_some_and(|e| self.world.reaches(e, entity))
            };
            let card = match memory.persona(&Situation {
                person: entity.clone(),
                text: if situation.trim().is_empty() {
                    entity.to_string()
                } else {
                    situation.clone()
                },
                frame: plan.frame.as_of,
                budget: CARD_BUDGET,
                trust: BTreeMap::new(),
            }) {
                Ok(mut persona) => {
                    // Only what reaches them: a row drawn from any record that does not
                    // reach this person is left out, and so is a line they did not see.
                    persona
                        .rows
                        .retain(|r| r.records.iter().all(|(id, _)| reaches(id)));
                    persona.words.retain(|l| reaches(&l.record));
                    Card {
                        contents: persona.contents(),
                        cites: persona
                            .drawn_from
                            .iter()
                            .filter(|e| reaches(&e.record))
                            .map(|e| e.record.clone())
                            .collect(),
                    }
                }
                Err(_) => Card::default(),
            };
            channel = channel.card(entity.clone(), card);
        }
        for e in history {
            if let Some(line) = memory
                .record_text(&e.id)
                .map_err(|e| Error::Store(e.to_string()))?
            {
                channel = channel.text(
                    e.id.clone(),
                    Content::record(line.source, line.record.as_str(), line.text),
                );
            }
        }
        Ok(channel)
    }

    /// The runs a job has kept, in seed order: what each produced.
    pub fn runs(&self, job: &str) -> Result<Vec<(u32, Run)>, Error> {
        let plan = tables::plan(self.db, job)?;
        let kept = tables::kept(self.db, job)?;
        let seeds = tables::seeds(self.db, job)?;
        Ok(seeds
            .into_iter()
            .filter_map(|of| {
                let k = kept.get(&of.seed)?;
                Some((
                    of.seed,
                    Run {
                        seed: plan.frame.seed,
                        run: of.run,
                        events: k.events.clone(),
                    },
                ))
            })
            .collect())
    }

    /// Play one run: its log, and what its voices said.
    fn run_one(&self, p: &Prepared, of: SeedOf) -> (Result<Run, String>, Spoken) {
        let world = p
            .owned
            .get(&(of.variant, of.choice))
            .unwrap_or(&p.worlds[&of.variant]);
        let choice = &p.plan.choices[of.choice];
        let play = || {
            engine::simulate_run(world, &p.forms, &p.history, &p.plan.frame, choice, of.run)
                .map_err(|e| e.to_string())
        };
        match &p.channel {
            Some(channel) => voice::within(channel, || {
                channel.begin();
                let run = play();
                (run, channel.end())
            }),
            None => (play(), Spoken::default()),
        }
    }

    /// What each question the choice opens reads in one run.
    fn answers(p: &Prepared, of: SeedOf, run: &Run) -> BTreeMap<String, Answer> {
        let log = run.log(&p.history, &p.plan.frame);
        p.plan.questions[of.choice]
            .iter()
            .filter_map(|q| {
                let observer = q.predicate_observer()?;
                let answer = match observer.read(&log) {
                    Reading::Value { value, .. } => Answer::Value(value),
                    Reading::NotYet => Answer::NotYet,
                    Reading::Void(why) => Answer::Void(format!("{why:?}")),
                };
                Some((q.template.to_string(), answer))
            })
            .collect()
    }

    /// Play the seed a lease holds, and finish it or fail it.
    pub fn play(&self, lease: Lease, now: Time) -> Result<Played, Error> {
        let (job, seed) = (lease.job().to_owned(), lease.seed());
        let p = self.prepared(&job)?;
        let of = tables::seed_of(self.db, &job, seed)?;
        let (run, spoken) = self.run_one(&p, of);
        let why = match (run, spoken.fault) {
            (_, Some(Fault::NeedsBudget(why))) => {
                tables::pause(self.db, &job, seed, &why)?;
                drop(lease);
                return Ok(Played::NeedsBudget(why));
            }
            (Err(why), _) | (Ok(_), Some(Fault::Failed(why))) => why,
            (Ok(run), None) => {
                let kept = Kept {
                    answers: Self::answers(&p, of, &run),
                    events: run.events,
                    said: spoken.said,
                };
                tables::keep(self.db, &job, seed, &kept, now)?;
                self.table().finish(lease, now)?;
                return Ok(Played::Done);
            }
        };
        tables::note_failure(self.db, &job, seed, &why)?;
        let next = self.table().fail(lease, now)?;
        Ok(Played::Failed {
            why,
            again: next == SeedState::Queued,
        })
    }

    /// Play the run of one seed again, reading every reply from the cache.
    pub fn replay(&self, job: &str, seed: u32) -> Result<Replayed, Error> {
        let p = self.prepared(job)?;
        let of = tables::seed_of(self.db, job, seed)?;
        let (run, spoken) = self.run_one(&p, of);
        let run = run.map_err(Error::Invalid)?;
        if let Some(fault) = &spoken.fault {
            return Err(Error::Invalid(format!(
                "seed {seed} does not replay: {fault:?}"
            )));
        }
        Ok(Replayed { run, spoken })
    }

    /// The job's state, or why it cannot step: settled, or paused.
    fn stops(&self, job: &str) -> Result<Option<Step>, Error> {
        Ok(match self.table().job_state(job)?.as_deref() {
            None => return Err(Error::Invalid(format!("no run set {job}"))),
            Some("done") => Some(Step::Settled),
            Some("paused") => Some(Step::Paused(
                tables::needs_budget(self.db, job)?.unwrap_or_default(),
            )),
            Some(_) => None,
        })
    }

    /// One step: play the next queued seed; with none queued, [`Runner::settle`].
    pub fn step(&self, job: &str, now: Time) -> Result<Step, Error> {
        if let Some(stop) = self.stops(job)? {
            return Ok(stop);
        }
        if let Some(lease) = self.table().next(job)? {
            let seed = lease.seed();
            return Ok(Step::Played(seed, self.play(lease, now)?));
        }
        self.settle(job, now)
    }

    /// After each completed batch, check the base comparison before adding
    /// sensitivity runs. Sensitivity streams never count as new pairs.
    /// Before then, [`Step::Waiting`].
    pub fn settle(&self, job: &str, now: Time) -> Result<Step, Error> {
        if let Some(stop) = self.stops(job)? {
            return Ok(stop);
        }
        let table = self.table();
        if table
            .seeds(job)?
            .iter()
            .any(|s| matches!(s.state, SeedState::Queued | SeedState::Running))
        {
            return Ok(Step::Waiting);
        }
        let plan = tables::plan(self.db, job)?;
        let seeds = tables::seeds(self.db, job)?;
        let next = seeds.iter().map(|s| s.seed + 1).max().unwrap_or(0);
        let base = seeds
            .iter()
            .filter(|s| s.variant == Variant::Base && s.choice == 0)
            .count() as u32;
        let variants_asked = seeds.iter().any(|s| s.variant != Variant::Base);
        if !variants_asked && base < plan.ask.runs.max {
            if !self.should_stop(job, &plan)? {
                let batch_size = if plan.choices.len() > 1 {
                    super::FIRST_RUNS - base % super::FIRST_RUNS
                } else {
                    plan.ask.runs.first
                };
                let more = batch_size.min(plan.ask.runs.max - base);
                let add = batch(&plan, Variant::Base, next, base, more);
                tables::grow(self.db, job, &add)?;
                return Ok(Step::Grew(add.len() as u32));
            }
        }
        // Under a future, the comparison's own sensitivity runs stand: none is added.
        if plan.weakest.is_some() && plan.future.is_none() && !variants_asked {
            let mut add = batch(&plan, Variant::WeakestLow, next, 0, base);
            let after = next + add.len() as u32;
            add.extend(batch(&plan, Variant::WeakestHigh, after, 0, base));
            tables::grow(self.db, job, &add)?;
            return Ok(Step::Grew(add.len() as u32));
        }
        if table.report(job, now)?.is_none() {
            return Ok(Step::Waiting);
        }
        let shown = self.result(job, now)?;
        tables::store_result(self.db, job, &shown)?;
        Ok(Step::Settled)
    }

    /// Step until the job is settled, paused or waiting on a seed held elsewhere.
    pub fn work(&self, job: &str, now: impl Fn() -> Time) -> Result<Step, Error> {
        if let Some(stop) = self.stops(job)? {
            return Ok(stop);
        }
        // A worker may predate the subject. Never spend either attempt on
        // a world that cannot run the job. A current worker can pick it up.
        let subject = self.plan(job)?.ask.subject;
        if !self.world.entities.contains_key(&subject) {
            return Err(Error::Invalid(format!(
                "simulation subject {subject} is missing from this world"
            )));
        }
        loop {
            match self.step(job, now())? {
                Step::Played(..) | Step::Grew(_) => continue,
                other => return Ok(other),
            }
        }
    }

    fn should_stop(&self, job: &str, plan: &Plan) -> Result<bool, Error> {
        let kept = tables::kept(self.db, job)?;
        let seeds = self.seeds_now(job, &kept)?;
        let failures = BTreeMap::new();
        let records = records(self.db, plan, plan.frame.recorded_at)?;
        let input = Inputs {
            job,
            state: String::new(),
            needs_budget: None,
            plan,
            seeds,
            failures: &failures,
            records: &records,
            models: Vec::new(),
            drop_failed: self.drop_failed,
        };
        if plan.choices.len() == 1 {
            return Ok(shown::lead_known_within(&input).is_some_and(|w| w <= LEAD_WITHIN));
        }
        Ok(shown::settled(&input))
    }

    fn seeds_now<'k>(
        &self,
        job: &str,
        kept: &'k BTreeMap<u32, Kept>,
    ) -> Result<Vec<SeedNow<'k>>, Error> {
        let states: BTreeMap<u32, SeedState> = self
            .table()
            .seeds(job)?
            .into_iter()
            .map(|s| (s.seed, s.state))
            .collect();
        Ok(tables::seeds(self.db, job)?
            .into_iter()
            .filter_map(|of| {
                Some(SeedNow {
                    of,
                    state: *states.get(&of.seed)?,
                    kept: kept.get(&of.seed),
                })
            })
            .collect())
    }

    /// A comparison's rounds, once its runs are done: what came back after each move, and
    /// each next move played from there on the same runs (`rounds.rs`). Nothing is kept.
    pub fn rounds(&self, job: &str) -> Result<super::Rounds, Error> {
        let state = self
            .table()
            .job_state(job)?
            .ok_or_else(|| Error::Invalid(format!("no run set {job}")))?;
        if state != "done" {
            return Err(Error::Invalid(
                "the rounds are read once the comparison's runs are done".into(),
            ));
        }
        let p = self.prepared(job)?;
        let kept = tables::kept(self.db, job)?;
        let seeds = self.seeds_now(job, &kept)?;
        let play = |i: usize, run: u64, then: &engine::FollowUp| {
            let world = p
                .owned
                .get(&(Variant::Base, i))
                .unwrap_or(&p.worlds[&Variant::Base]);
            let played = engine::simulate_run_then(
                world,
                &p.forms,
                &p.history,
                &p.plan.frame,
                &p.plan.choices[i],
                run,
                then,
            )
            .map_err(|e| e.to_string())?;
            let of = SeedOf {
                seed: 0,
                variant: Variant::Base,
                choice: i,
                run,
            };
            Ok(Self::answers(&p, of, &played))
        };
        super::rounds::rounds(job, &p.plan, &seeds, &kept, &play)
    }

    /// What the job shows now: the kept result once it is done, partial shares before.
    /// The weakest input carries the name its card had when the runs were planned.
    pub fn shown(&self, job: &str, now: Time) -> Result<Shown, Error> {
        let mut shown = self.result(job, now)?;
        if let Some(w) = &mut shown.sensitivity.weakest
            && let Some(def) = self.world.schema.behaviours.get(&w.behaviour)
        {
            let plan = tables::plan(self.db, job)?;
            let subject = plan.ask.subject.as_str();
            let stated = tables::estimate(self.db, subject, plan.frame.recorded_at)?;
            w.measure = Some(forms::assumed::measure(def, stated.as_ref()).to_owned());
        }
        Ok(shown)
    }

    fn result(&self, job: &str, now: Time) -> Result<Shown, Error> {
        let state = self
            .table()
            .job_state(job)?
            .ok_or_else(|| Error::Invalid(format!("no run set {job}")))?;
        if state == "done"
            && let Some(kept) = tables::result(self.db, job)?
        {
            return Ok(kept);
        }
        let plan = tables::plan(self.db, job)?;
        let kept = tables::kept(self.db, job)?;
        let failures = tables::failures(self.db, job)?;
        let records = records(self.db, &plan, now.min(plan.frame.recorded_at))?;
        let input = Inputs {
            job,
            needs_budget: tables::needs_budget(self.db, job)?,
            state,
            seeds: self.seeds_now(job, &kept)?,
            plan: &plan,
            failures: &failures,
            records: &records,
            models: self.models(&plan.tiers),
            drop_failed: self.drop_failed,
        };
        Ok(shown::shown(&input))
    }
}

/// `count` runs of each choice in one variant, from run `first_run`, numbered from seed
/// `from`.
fn batch(plan: &Plan, variant: Variant, from: u32, first_run: u32, count: u32) -> Vec<SeedOf> {
    let mut out = Vec::new();
    let mut seed = from;
    for choice in 0..plan.choices.len() {
        for run in first_run..first_run + count {
            out.push(SeedOf {
                seed,
                variant,
                choice,
                run: u64::from(run),
            });
            seed += 1;
        }
    }
    out
}

/// Your record for each template the choices open with named outcomes: the share of past
/// questions that ended each way, how many forecasts of it are scored, and the
/// calibration error on them. A template with no scored forecast has no anchor, and when
/// the choices are ranked on more than one, none of those has an anchor unless each does.
fn records(db: &Db, plan: &Plan, now: Time) -> Result<Records, Error> {
    let ledger = Ledger::read(db, now)?;
    let mut out = Records::new();
    for q in plan.questions.iter().flatten() {
        let AnswerShape::Outcomes(names) = &q.answer else {
            continue;
        };
        if out.contains_key(&q.template) {
            continue;
        }
        let mut scored = 0;
        let mut p = Vec::new();
        let mut y = Vec::new();
        for f in ledger
            .forecasts()
            .iter()
            .filter(|f| is_live(f) && f.question.template == q.template)
        {
            let Some(s) = ledger.current(&f.id) else {
                continue;
            };
            if ledger.score_of(&s.id).is_some() {
                scored += 1;
            }
            if let (kernel::ledger::Resolved::Value(v), Distribution::Outcomes(dist), Some(first)) =
                (&s.found, &f.distribution, names.first())
            {
                p.push(dist.get(first).copied().unwrap_or(0.0));
                y.push(v.as_text() == Some(first.as_str()));
            }
        }
        if scored == 0 {
            continue;
        }
        let even = 1.0 / names.len() as f64;
        let probe = Forecast::new(
            q.clone(),
            plan.frame.clone(),
            Distribution::Outcomes(names.iter().map(|n| (n.clone(), even)).collect()),
            Origin::Simulation,
            plan.frame.recorded_at,
        );
        let Some((_, Distribution::Outcomes(shares))) = scoring::baselines::three(&ledger, &probe)
            .into_iter()
            .next()
        else {
            continue;
        };
        out.insert(
            q.template.clone(),
            Anchor {
                template: q.template.clone(),
                shares,
                scored,
                weight: stats::shrink::weight(scored),
                calibration_error: stats::calibrate::calibration_error(&p, &y, 10).unwrap_or(0.0),
            },
        );
    }
    let ranked: BTreeSet<_> = (0..plan.choices.len()).map(|i| plan.ranked(i)).collect();
    if !ranked.iter().all(|q| out.contains_key(*q)) {
        out.retain(|q, _| !ranked.contains(q));
    }
    Ok(out)
}
