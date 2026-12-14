//! A reviewer's own record in force (#131, sentence 4): a forecast or a run about a change
//! waiting on someone plays the timing that person has shown, not the pack's pooled one.
//!
//! The kernel builds every behaviour from its pack-wide parameters. For a fitted timing
//! behaviour whose request names a party besides the subject (a change, and the reviewer
//! it waits on), [`Own::fit`] reads that party's earlier requests of the same type from
//! the history: the wait from each to the first event the behaviour governs on the same
//! subject, censored where reading stops or where an event that voids those questions
//! came first (a change merged without a review). It fits them over the window of the
//! questions that read that event, and pulls the result towards the pack's figures:
//!
//! - the chance of a reply inside the window is `(n × own + w × pack) ÷ (n + w)`, with `n`
//!   the requests whose outcome inside the window is known and `w` = [`PRIOR_WEIGHT`];
//! - the delays are the party's own once [`ENOUGH`] of their replies fall inside the
//!   window, and the pack's before that.
//!
//! A behaviour none of whose triggers names anyone but the subject (a project's date,
//! say) is left as the pack has it. So is one with a parameter that is not a number.
//!
//! A run plays the fit by changing the behaviour's parameters in a copy of the world. A
//! choice that puts in a fresh request of its own (asking someone else) names no one, so
//! [`Own::world_for`] leaves the pack's pooled fit in force for that run. A choice that
//! puts in another of the behaviour's triggers, such as a nudge to the same reviewer,
//! keeps the party's own.

use std::collections::{BTreeMap, BTreeSet};

use kernel::engine::World;
use kernel::nouns::{BehaviourId, Change, EntityId, Event, EventType, KindId, Time, Value};
use kernel::schema::{BehaviourDef, Grounding, Target};
use stats::survival::{Timing, Wait};

/// How many outcomes the pack's figures count for when they are pulled together with a
/// party's own.
pub const PRIOR_WEIGHT: f64 = 3.0;

/// How many replies inside the window a party's own delays need before they replace the
/// pack's.
pub const ENOUGH: usize = 3;

/// The delays a timing fit holds, one per share of the replies inside the window.
const KNOTS: [&str; 7] = ["q0", "q10", "q25", "q50", "q75", "q90", "q100"];

/// The fits found for one subject.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    pub fits: Vec<Fit>,
}

/// One behaviour played with a party's own record.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub behaviour: BehaviourId,
    /// Whose record it is: everyone the latest request names besides the subject.
    pub party: Vec<EntityId>,
    /// The behaviour's triggers that are requests to someone: those that name a party
    /// in the history.
    pub requests: BTreeSet<EventType>,
    /// The behaviour's parameters with the party's figures in.
    pub params: BTreeMap<String, Value>,
    /// The requests whose outcome inside the window is known.
    pub outcomes: usize,
    /// Those answered inside the window.
    pub replies: usize,
}

impl Own {
    /// The fits for `subject` as of `as_of`, from the records in `history` dated before
    /// it. `last` is a request the forecast plays at `as_of` itself (the record that
    /// opened it), which is not yet stored; when it is a request, it is the latest.
    pub fn fit(
        world: &World,
        subject: &EntityId,
        history: &[Event],
        last: Option<&Event>,
        as_of: Time,
    ) -> Own {
        let Some(kind) = world.entities.get(subject).map(|e| &e.kind) else {
            return Own::default();
        };
        let fits = world
            .schema
            .behaviours_of(kind)
            .filter(|d| d.form == "timing" && d.grounding == Grounding::Fitted)
            .filter_map(|def| fit_one(world, kind, def, subject, history, last, as_of))
            .collect();
        Own { fits }
    }

    /// The world with every fit in force; none when there is no fit.
    pub fn world(&self, base: &World) -> Option<World> {
        self.played(base, |_| true)
    }

    /// The world a run of one choice plays: every fit in force, except for a behaviour
    /// the choice puts a request of its own to, since that request names no one.
    pub fn world_for(&self, base: &World, change: &Change) -> Option<World> {
        let fresh: BTreeSet<&EventType> = match change {
            Change::Inject(injects) => injects.iter().map(|i| &i.event).collect(),
            _ => BTreeSet::new(),
        };
        self.played(base, |f| !f.requests.iter().any(|t| fresh.contains(t)))
    }

    fn played(&self, base: &World, keep: impl Fn(&Fit) -> bool) -> Option<World> {
        let fits: Vec<&Fit> = self
            .fits
            .iter()
            .filter(|f| keep(f) && base.schema.behaviours.contains_key(&f.behaviour))
            .collect();
        if fits.is_empty() {
            return None;
        }
        let mut world = base.clone();
        for f in fits {
            if let Some(def) = world.schema.behaviours.get_mut(&f.behaviour) {
                def.params = f.params.clone();
            }
        }
        Some(world)
    }
}

fn fit_one(
    world: &World,
    kind: &KindId,
    def: &BehaviourDef,
    subject: &EntityId,
    history: &[Event],
    last: Option<&Event>,
    as_of: Time,
) -> Option<Fit> {
    let Target::Event(governed) = &def.governs else {
        return None;
    };
    let live = |e: &Event| !e.deleted && !e.erased && e.at <= as_of;
    let of_kind = |id: &EntityId| world.entities.get(id).is_some_and(|e| e.kind == *kind);
    // A request: a trigger that names an entity of the kind and someone besides.
    let request = |e: &Event| {
        def.on.contains(&e.kind)
            && live(e)
            && e.entities.iter().any(of_kind)
            && e.entities.iter().any(|id| !of_kind(id))
    };
    let starts = |e: &Event| request(e) && e.touches(subject);
    let start = last
        .filter(|e| starts(e))
        .or_else(|| history.iter().filter(|e| starts(e)).max_by_key(|e| e.at))?;
    let party: Vec<EntityId> = start
        .entities
        .iter()
        .filter(|id| !of_kind(id))
        .cloned()
        .collect();
    let types: BTreeSet<EventType> = history
        .iter()
        .chain(last)
        .filter(|e| request(e))
        .map(|e| e.kind.clone())
        .collect();
    let unit = unit_seconds(def)?;
    let (horizon, voids) = window(world, kind, governed)?;
    let window = horizon as f64 / unit;
    let pack_reply = def.params.get("reply")?.as_number()?;
    let pack_knots = KNOTS.map(|k| def.params.get(k).and_then(Value::as_number));
    if pack_knots.iter().any(Option::is_none) {
        return None;
    }

    // The party's requests: of the same type, naming every one of them.
    let mut seen = BTreeSet::new();
    let requests: Vec<&Event> = history
        .iter()
        .chain(last)
        .filter(|e| e.kind == start.kind && live(e) && party.iter().all(|p| e.touches(p)))
        .filter(|e| seen.insert(e.id.clone()))
        .collect();
    let waits: Vec<Wait> = requests
        .iter()
        .filter_map(|r| {
            let targets: Vec<&EntityId> = r.entities.iter().filter(|id| of_kind(id)).collect();
            if targets.is_empty() {
                return None;
            }
            let after = |e: &&Event| live(e) && e.at > r.at && targets.iter().any(|t| e.touches(t));
            // The first answer on one of its subjects, by the party or by no one named.
            let answered = history
                .iter()
                .filter(after)
                .filter(|e| e.kind == *governed)
                .filter(|e| {
                    e.entities
                        .iter()
                        .all(|id| targets.contains(&id) || party.contains(id))
                })
                .map(|e| e.at)
                .min();
            let voided = history
                .iter()
                .filter(after)
                .filter(|e| voids.contains(&&e.kind))
                .map(|e| e.at)
                .min();
            let span = |at: Time| at.since(r.at).0 as f64 / unit;
            Some(match (answered, voided) {
                (Some(a), v) if v.is_none_or(|v| a <= v) => Wait {
                    duration: span(a),
                    observed: true,
                },
                (_, Some(v)) => Wait {
                    duration: span(v),
                    observed: false,
                },
                _ => Wait {
                    duration: span(as_of),
                    observed: false,
                },
            })
        })
        .collect();
    let replies = waits
        .iter()
        .filter(|w| w.observed && w.duration <= window)
        .count();
    let outcomes = waits
        .iter()
        .filter(|w| (w.observed && w.duration <= window) || w.duration >= window)
        .count();
    if outcomes == 0 {
        return None;
    }
    let own = Timing::fit(&waits, window).ok();
    let own_reply = own.as_ref().map_or(0.0, |t| t.reply);
    let n = outcomes as f64;
    let reply = (n * own_reply + PRIOR_WEIGHT * pack_reply) / (n + PRIOR_WEIGHT);
    let knots = match &own {
        Some(t) if replies >= ENOUGH => t.knots,
        _ => pack_knots.map(|k| k.unwrap_or(0.0)),
    };

    let mut params = def.params.clone();
    params.insert("reply".into(), Value::Number(reply));
    for (k, v) in KNOTS.iter().zip(knots) {
        params.insert((*k).to_owned(), Value::Number(v));
    }
    Some(Fit {
        behaviour: def.behaviour.clone(),
        party,
        requests: types,
        params,
        outcomes,
        replies,
    })
}

/// The longest horizon among the questions about `kind` that read `event`, in seconds,
/// and the event types that void any of them.
fn window<'w>(
    world: &'w World,
    kind: &KindId,
    event: &EventType,
) -> Option<(i64, Vec<&'w EventType>)> {
    let questions: Vec<_> = world
        .schema
        .questions
        .values()
        .filter(|q| q.about == *kind)
        .filter(|q| {
            q.settle
                .as_ref()
                .is_some_and(|p| p.reads().contains(&event))
        })
        .collect();
    let horizon = questions.iter().map(|q| q.horizon.0).max()?;
    let voids = questions
        .iter()
        .flat_map(|q| q.void_if.iter().map(|v| &v.event))
        .collect();
    Some((horizon, voids))
}

/// Seconds in the behaviour's unit, as the forms read it.
fn unit_seconds(def: &BehaviourDef) -> Option<f64> {
    let seconds = match def.params.get("unit")?.as_text()? {
        "seconds" => 1,
        "minutes" => 60,
        "hours" => 3_600,
        "days" => 86_400,
        "weeks" => 604_800,
        "months" => 365 * 86_400 / 12,
        _ => return None,
    };
    Some(seconds as f64)
}
