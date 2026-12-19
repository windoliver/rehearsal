//! The engine: one clock with a horizon, an event queue, routing of events along
//! relations, frames, and seeded runs on a named, pinned generator (§03, §05 "How the
//! engine plays one run").

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng as _, SeedableRng};
use serde::{Deserialize, Serialize};

use crate::api::{Behaviour, KernelError};
use crate::ledger::SetupKey;
use crate::nouns::{
    BehaviourId, Belief, BeliefState, Change, Choice, Entity, EntityId, Event, EventId, Input,
    KindId, Relation, Time, Value,
};
use crate::questions::{Log, read_attribute};
use crate::schema::{BehaviourDef, Grounding, Schema, Target};

// ---------------------------------------------------------------------------
// Frame and generator

/// The exact set-up of a run or a forecast: as-of time, recorded-at time (the cut),
/// horizon, seed and set-up key. Same frame, same log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub as_of: Time,
    pub recorded_at: Time,
    pub horizon: Time,
    pub seed: u64,
    pub setup: SetupKey,
}

/// The seeded random source a behaviour draws from. ChaCha8, named here and pinned in
/// `Cargo.toml`, because replay depends on every draw. Each run of a frame has its own
/// stream of the frame's seed.
pub struct Rng(ChaCha8Rng);

impl Rng {
    pub fn new(seed: u64, stream: u64) -> Rng {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        rng.set_stream(stream);
        Rng(rng)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0.next_u64()
    }

    /// A draw in [0, 1), with 53 bits.
    pub fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// True with probability `p`.
    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    /// A draw in [low, high).
    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }
}

// ---------------------------------------------------------------------------
// Clock and queue

/// One simulated time base with a horizon. It only moves forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub now: Time,
    pub horizon: Time,
}

impl Clock {
    pub fn new(start: Time, horizon: Time) -> Clock {
        Clock {
            now: start,
            horizon,
        }
    }

    /// Move to `at`, if it is inside the horizon.
    pub fn advance(&mut self, at: Time) -> bool {
        if at > self.horizon {
            return false;
        }
        self.now = self.now.max(at);
        true
    }
}

/// Events waiting to happen, earliest first. Ties at one time are broken by a draw from
/// the run's seed, then by the order they were queued.
#[derive(Default)]
pub struct Queue {
    heap: BinaryHeap<Reverse<(Time, u64, u64)>>,
    waiting: BTreeMap<u64, Event>,
    next: u64,
}

impl Queue {
    pub fn push(&mut self, event: Event, rng: &mut Rng) {
        let seq = self.next;
        self.next += 1;
        self.heap.push(Reverse((event.at, rng.next_u64(), seq)));
        self.waiting.insert(seq, event);
    }

    pub fn pop(&mut self) -> Option<Event> {
        let Reverse((_, _, seq)) = self.heap.pop()?;
        self.waiting.remove(&seq)
    }

    /// When the next event happens, if any is waiting.
    pub fn next_at(&self) -> Option<Time> {
        self.heap.peek().map(|Reverse((at, _, _))| *at)
    }
}

// ---------------------------------------------------------------------------
// Forms

/// Builds a behaviour from its definition and its parameters (with any a choice set).
pub type FormMaker =
    fn(&BehaviourDef, &BTreeMap<String, Value>) -> Result<Box<dyn Behaviour>, String>;

/// The forms the caller can run, by name. The kernel holds none: shipped forms live in a
/// library crate, and a pack's code forms run in a sandbox the library provides.
#[derive(Clone, Default)]
pub struct Forms {
    makers: BTreeMap<String, FormMaker>,
}

impl Forms {
    pub fn new() -> Forms {
        Forms::default()
    }

    pub fn add(&mut self, form: &str, maker: FormMaker) {
        self.makers.insert(form.to_owned(), maker);
    }

    /// Build a behaviour, and check it runs as its definition declares.
    pub fn build(
        &self,
        def: &BehaviourDef,
        params: &BTreeMap<String, Value>,
    ) -> Result<Box<dyn Behaviour>, String> {
        let maker = self
            .makers
            .get(&def.form)
            .ok_or_else(|| format!("{}: form `{}` is not available", def.behaviour, def.form))?;
        let built = maker(def, params).map_err(|e| format!("{}: {e}", def.behaviour))?;
        if *built.governs() != def.governs
            || built.grounding() != def.grounding
            || built.settable() != def.settable.as_slice()
        {
            return Err(format!(
                "{}: the form does not run as the behaviour declares",
                def.behaviour
            ));
        }
        Ok(built)
    }
}

/// What a behaviour declares, for forms to hold and return.
#[derive(Clone, Debug, PartialEq)]
pub struct Declared {
    pub governs: Target,
    pub grounding: Grounding,
    pub settable: Vec<Input>,
}

impl Declared {
    pub fn from_def(def: &BehaviourDef) -> Declared {
        Declared {
            governs: def.governs.clone(),
            grounding: def.grounding,
            settable: def.settable.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// World and view

/// The schema, and the entities and relations it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub schema: Schema,
    pub entities: BTreeMap<EntityId, Entity>,
    pub relations: Vec<Relation>,
}

impl World {
    /// The entities an event reaches: those it names, and those with a relation to one of
    /// them, holding at its time, whose type carries it. In name order.
    pub fn route(&self, event: &Event) -> Vec<EntityId> {
        self.entities
            .keys()
            .filter(|id| self.reaches(event, id))
            .cloned()
            .collect()
    }

    /// Whether an entity could know of an event.
    pub fn reaches(&self, event: &Event, entity: &EntityId) -> bool {
        event.touches(entity)
            || self.relations.iter().any(|r| {
                r.from == *entity
                    && event.touches(&r.to)
                    && r.holds_at(event.at)
                    && self
                        .schema
                        .relation_types
                        .get(&r.kind)
                        .is_some_and(|t| t.carries.contains(&event.kind))
            })
    }

    fn attribute(&self, entity: &Entity, name: &str, events: &[Event], as_of: Time) -> Attr {
        let observer = self
            .schema
            .kinds
            .get(&entity.kind)
            .and_then(|k| k.attributes.get(name))
            .and_then(|a| a.observer.as_ref());
        match observer {
            Some(p) => Attr {
                value: read_attribute(p, &entity.id, events, as_of),
                grounding: Grounding::Observed,
            },
            None => Attr {
                value: entity.stated.get(name).cloned(),
                grounding: Grounding::Assumed,
            },
        }
    }
}

/// An attribute's value as one entity sees it. `None` is unknown, which is a legal value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attr {
    pub value: Option<Value>,
    pub grounding: Grounding,
}

/// State at a time, limited to what one entity could know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub entity: EntityId,
    pub kind: KindId,
    pub as_of: Time,
    /// Events it could know of: those naming it, and those a relation carries to it.
    pub events: Vec<Event>,
    /// Its own attributes.
    pub attributes: BTreeMap<String, Attr>,
    /// What it may read of the entities it has relations to.
    pub related: BTreeMap<EntityId, BTreeMap<String, Attr>>,
    /// Beliefs about it that hold at the as-of time.
    pub beliefs: Vec<Belief>,
}

impl View {
    pub fn number(&self, attribute: &str) -> Option<f64> {
        self.attributes.get(attribute)?.value.as_ref()?.as_number()
    }
}

/// The view of one entity from events already cut to what it may see in time: every event
/// in `events` is taken as known by `as_of`.
pub fn view_of(
    world: &World,
    entity: &EntityId,
    as_of: Time,
    events: &[Event],
    beliefs: &[Belief],
) -> Result<View, KernelError> {
    let ent = world
        .entities
        .get(entity)
        .ok_or_else(|| KernelError::Invalid(format!("entity {entity} is not in the world")))?;
    let kind =
        world.schema.kinds.get(&ent.kind).ok_or_else(|| {
            KernelError::Invalid(format!("kind {} is not in the schema", ent.kind))
        })?;
    let visible: Vec<Event> = events
        .iter()
        .filter(|e| world.reaches(e, entity))
        .cloned()
        .collect();
    let attributes = kind
        .attributes
        .keys()
        .map(|name| (name.clone(), world.attribute(ent, name, events, as_of)))
        .collect();
    let mut related: BTreeMap<EntityId, BTreeMap<String, Attr>> = BTreeMap::new();
    for r in world
        .relations
        .iter()
        .filter(|r| r.from == *entity && r.holds_at(as_of))
    {
        let (Some(def), Some(other)) = (
            world.schema.relation_types.get(&r.kind),
            world.entities.get(&r.to),
        ) else {
            continue;
        };
        let seen = related.entry(r.to.clone()).or_default();
        for name in &def.reads {
            seen.insert(name.clone(), world.attribute(other, name, events, as_of));
        }
    }
    // The latest version of each belief about it, if it holds at the as-of time.
    let mut latest: BTreeMap<&str, &Belief> = BTreeMap::new();
    for b in beliefs.iter().filter(|b| b.about == *entity) {
        if latest
            .get(b.id.as_str())
            .is_none_or(|have| have.version < b.version)
        {
            latest.insert(b.id.as_str(), b);
        }
    }
    let beliefs = latest
        .into_values()
        .filter(|b| {
            b.state != BeliefState::Closed
                && b.valid_from < as_of
                && b.valid_until.is_none_or(|u| as_of < u)
        })
        .cloned()
        .collect();
    Ok(View {
        entity: entity.clone(),
        kind: ent.kind.clone(),
        as_of,
        events: visible,
        attributes,
        related,
        beliefs,
    })
}

/// The history a view or a run reads: events dated before `as_of` and stored by the cut,
/// with replaced versions and deleted items left out, in time order.
pub fn history<'a>(
    events: impl IntoIterator<Item = &'a Event>,
    as_of: Time,
    cut: Time,
) -> Vec<Event> {
    let known: Vec<&Event> = events
        .into_iter()
        .filter(|e| e.at < as_of && e.recorded_at <= cut)
        .collect();
    collapse(known)
}

/// Leave out versions another known event replaces, and items whose latest version is a
/// tombstone.
pub(crate) fn collapse(known: Vec<&Event>) -> Vec<Event> {
    let replaced: std::collections::BTreeSet<&EventId> =
        known.iter().filter_map(|e| e.supersedes.as_ref()).collect();
    let mut out: Vec<Event> = known
        .into_iter()
        .filter(|e| !replaced.contains(&e.id) && !e.deleted)
        .cloned()
        .collect();
    out.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    out
}

// ---------------------------------------------------------------------------
// Runs

/// One seeded play-through of a choice: the events it produced, in the order they
/// happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub seed: u64,
    pub run: u64,
    pub events: Vec<Event>,
}

impl Run {
    /// The log a question reads after this run: the history it started from and what it
    /// produced, read to the horizon.
    pub fn log(&self, history: &[Event], frame: &Frame) -> Log {
        let mut events: Vec<Event> = history.iter().chain(&self.events).cloned().collect();
        events.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        Log {
            events,
            read_to: frame.horizon,
            now: frame.horizon,
        }
    }
}

/// A second move in one run: what a choice injects, put on the clock when the run
/// reaches `at`. Before then the run is the one without it, draw for draw, so the same
/// run with and without it can be compared. A follow-up that sets an input is refused:
/// the behaviours are built before the run starts.
#[derive(Clone, Debug, PartialEq)]
pub struct FollowUp {
    pub at: Time,
    pub choice: Choice,
}

/// Play one seeded run of a choice from a frame: run `run` of the frame's seed. The run
/// starts from what the history (in time order) left under way for behaviours that
/// resume, then from what the choice injects.
pub fn simulate_run(
    world: &World,
    forms: &Forms,
    history: &[Event],
    frame: &Frame,
    choice: &Choice,
    run: u64,
) -> Result<Run, KernelError> {
    play(world, forms, history, frame, choice, run, None)
}

/// Play one seeded run of a choice, as [`simulate_run`] does, with a follow-up put on the
/// clock at its time.
pub fn simulate_run_then(
    world: &World,
    forms: &Forms,
    history: &[Event],
    frame: &Frame,
    choice: &Choice,
    run: u64,
    then: &FollowUp,
) -> Result<Run, KernelError> {
    let err = KernelError::Engine;
    if !world.entities.contains_key(&then.choice.subject) {
        return Err(err(format!(
            "the follow-up's subject {} is not in the world",
            then.choice.subject
        )));
    }
    if matches!(then.choice.change, Change::Set(_)) {
        return Err(err(format!(
            "the follow-up {} sets an input, which only a first move can do",
            then.choice.template
        )));
    }
    if then.at < frame.as_of {
        return Err(err("the follow-up is before the run starts".into()));
    }
    if then.at > frame.horizon {
        return Err(err("the follow-up is after the horizon".into()));
    }
    play(world, forms, history, frame, choice, run, Some(then))
}

/// Put what `choice` injects on the clock, `after` each inject's span from `from`.
fn inject(queue: &mut Queue, choice: &Choice, from: Time, frame: &Frame, rng: &mut Rng) {
    if let Change::Inject(injects) = &choice.change {
        for inject in injects {
            let mut e = Event::draft(
                inject.event.as_str(),
                from.plus(inject.after),
                vec![choice.subject.clone()],
                inject.fields.clone(),
            );
            e.recorded_at = frame.recorded_at;
            queue.push(e, rng);
        }
    }
}

fn play(
    world: &World,
    forms: &Forms,
    history: &[Event],
    frame: &Frame,
    choice: &Choice,
    run: u64,
    mut then: Option<&FollowUp>,
) -> Result<Run, KernelError> {
    let err = KernelError::Engine;
    if !world.entities.contains_key(&choice.subject) {
        return Err(err(format!(
            "the choice's subject {} is not in the world",
            choice.subject
        )));
    }
    if frame.horizon < frame.as_of {
        return Err(err("the frame's horizon is before its as-of time".into()));
    }
    let mut rng = Rng::new(frame.seed, run);

    // Behaviours, built once per entity, with what the choice sets.
    let mut acting: BTreeMap<(EntityId, BehaviourId), Box<dyn Behaviour>> = BTreeMap::new();
    for ent in world.entities.values() {
        for def in world.schema.behaviours_of(&ent.kind) {
            let mut params = def.params.clone();
            if let Change::Set(settings) = &choice.change
                && ent.id == choice.subject
            {
                for s in settings.iter().filter(|s| s.behaviour == def.behaviour) {
                    if !def.settable.contains(&s.input) {
                        return Err(err(format!(
                            "{} does not let a choice set `{}`",
                            def.behaviour, s.input
                        )));
                    }
                    params.insert(s.input.to_string(), s.value.clone());
                }
            }
            acting.insert(
                (ent.id.clone(), def.behaviour.clone()),
                forms.build(def, &params).map_err(err)?,
            );
        }
    }

    let mut clock = Clock::new(frame.as_of, frame.horizon);
    let mut queue = Queue::default();
    for ent in world.entities.values() {
        for def in world.schema.behaviours_of(&ent.kind).filter(|d| d.resumes) {
            let behaviour = acting[&(ent.id.clone(), def.behaviour.clone())].as_ref();
            for next in resume(world, def, behaviour, &ent.id, history, frame, &mut rng)? {
                queue.push(next, &mut rng);
            }
        }
    }
    inject(&mut queue, choice, frame.as_of, frame, &mut rng);

    let mut log: Vec<Event> = history.to_vec();
    let mut produced: Vec<Event> = Vec::new();
    loop {
        // The follow-up goes on the clock once everything before its time has happened,
        // so the draws before then are the run's own.
        if let Some(f) = then
            && queue.next_at().is_none_or(|at| at >= f.at)
        {
            then = None;
            inject(&mut queue, &f.choice, f.at, frame, &mut rng);
        }
        let Some(mut event) = queue.pop() else {
            break;
        };
        if !clock.advance(event.at) {
            continue;
        }
        event.id = EventId::new(format!("run{run}-{}", produced.len()));
        event.recorded_at = frame.recorded_at;
        for entity in world.route(&event) {
            let kind = &world.entities[&entity].kind;
            for def in world
                .schema
                .behaviours_of(kind)
                .filter(|d| d.on.contains(&event.kind))
            {
                let view = view_of(world, &entity, event.at, &log, &[])?;
                let behaviour = &acting[&(entity.clone(), def.behaviour.clone())];
                for next in behaviour.react(&view, &event, &mut rng) {
                    check_output(world, def, &event, &next).map_err(err)?;
                    queue.push(next, &mut rng);
                }
            }
        }
        log.push(event.clone());
        produced.push(event);
    }
    Ok(Run {
        seed: frame.seed,
        run,
        events: produced,
    })
}

/// How many times a behaviour that resumes is drawn for a place at or after the as-of
/// time.
const RESUME_DRAWS: usize = 1000;

/// What a behaviour that resumes left under way for one entity: its latest trigger in the
/// history, played again if nothing it emits has followed, on the view the entity had
/// then. A draw that puts an event before the as-of time did not happen, so it is drawn
/// again; the first draw that does not is kept. If none of `RESUME_DRAWS` does, nothing
/// is carried.
fn resume(
    world: &World,
    def: &BehaviourDef,
    behaviour: &dyn Behaviour,
    entity: &EntityId,
    history: &[Event],
    frame: &Frame,
    rng: &mut Rng,
) -> Result<Vec<Event>, KernelError> {
    let seen = |e: &Event| world.reaches(e, entity);
    let Some(i) = history
        .iter()
        .rposition(|e| def.on.contains(&e.kind) && seen(e))
    else {
        return Ok(Vec::new());
    };
    if history[i + 1..]
        .iter()
        .any(|e| def.emits.contains(&e.kind) && seen(e))
    {
        return Ok(Vec::new());
    }
    let trigger = &history[i];
    let view = view_of(world, entity, trigger.at, &history[..i], &[])?;
    for _ in 0..RESUME_DRAWS {
        let drawn = behaviour.react(&view, trigger, rng);
        if drawn.iter().all(|e| e.at >= frame.as_of) {
            for e in &drawn {
                check_output(world, def, trigger, e).map_err(KernelError::Engine)?;
            }
            return Ok(drawn);
        }
    }
    Ok(Vec::new())
}

/// What a behaviour emits stays inside what it declared.
fn check_output(
    world: &World,
    def: &BehaviourDef,
    trigger: &Event,
    out: &Event,
) -> Result<(), String> {
    let at = &def.behaviour;
    if !def.emits.contains(&out.kind) {
        return Err(format!(
            "{at} emitted {}, which it does not declare",
            out.kind
        ));
    }
    if out.at < trigger.at {
        return Err(format!(
            "{at} emitted an event before the one it reacted to"
        ));
    }
    if out.entities.is_empty() || out.entities.iter().any(|e| !world.entities.contains_key(e)) {
        return Err(format!(
            "{at} emitted an event for an entity not in the world"
        ));
    }
    let fields = world.schema.event_types.get(&out.kind).map(|t| &t.fields);
    for (name, value) in &out.fields {
        if !fields.is_some_and(|f| f.contains_key(name)) || !value.is_finite() {
            return Err(format!(
                "{at} emitted field `{name}` on {}, which is not declared or not finite",
                out.kind
            ));
        }
    }
    Ok(())
}

/// Play `runs` seeded runs of a choice, on up to `threads` threads. Runs are independent
/// and come back in run order, so the result does not depend on the thread count.
pub fn run_set(
    world: &World,
    forms: &Forms,
    history: &[Event],
    frame: &Frame,
    choice: &Choice,
    runs: u64,
    threads: usize,
) -> Result<Vec<Run>, KernelError> {
    let threads = threads.max(1) as u64;
    let mut slots: Vec<Option<Result<Run, KernelError>>> = (0..runs).map(|_| None).collect();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|t| {
                scope.spawn(move || {
                    (0..runs)
                        .filter(|r| r % threads == t)
                        .map(|r| (r, simulate_run(world, forms, history, frame, choice, r)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for worker in workers {
            for (r, result) in worker.join().expect("a run thread panicked") {
                slots[r as usize] = Some(result);
            }
        }
    });
    slots
        .into_iter()
        .map(|s| s.expect("every run is played"))
        .collect()
}

/// The bytes a set of runs is compared on, and stored as a fixture.
pub fn log_bytes(runs: &[Run]) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(runs).expect("runs serialize");
    bytes.push(b'\n');
    bytes
}
