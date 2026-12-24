//! The assumed form: a stated range. You give a low, a best guess, a high, and how sure
//! you are that the truth is inside. Ranges people call 80% sure held 68% of the time
//! (Speirs-Bridge 2010), so the range is stored wider than given: the stated share is
//! scaled by [`HOLDS`] before it sets the spread (§04 "From assumed to scored").

use std::collections::BTreeMap;

use kernel::api::Behaviour;
use kernel::engine::{Declared, Rng, View};
use kernel::nouns::{Event, EventType, Time, Value};
use kernel::schema::{AssumedRange, BehaviourDef, Grounding};
use statrs::distribution::{Continuous, ContinuousCDF, Normal};

use crate::spec::{
    Args, Built, Governs, Kind, Operand, Param, React, Spec, UNITS, after, emit, governed_event,
};

/// The share of a stated range that held, per share claimed: 68.1% held of 80% claimed.
pub const HOLDS: f64 = 0.681 / 0.80;

/// A stated range as a distribution: split at the best guess, normal on each side, with
/// each side's spread set so that `sure × HOLDS` of the mass lies between low and high.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatedRange {
    pub below: f64,
    pub above: f64,
}

impl StatedRange {
    pub fn new(range: &AssumedRange) -> Result<StatedRange, String> {
        if !(range.low <= range.best && range.best <= range.high)
            || !(range.sure > 0.0 && range.sure <= 1.0)
        {
            return Err(
                "a stated range needs low <= best <= high, and a sureness above 0 and at most 1"
                    .into(),
            );
        }
        let z = Normal::standard().inverse_cdf((1.0 + range.sure * HOLDS) / 2.0);
        Ok(StatedRange {
            below: (range.best - range.low) / z,
            above: (range.high - range.best) / z,
        })
    }

    /// One draw around `centre`: the best guess, or what a choice set in its place.
    pub fn draw(&self, centre: f64, rng: &mut Rng) -> f64 {
        let u = rng.unit().max(f64::MIN_POSITIVE);
        let z = Normal::standard().inverse_cdf(u);
        centre + z * if z < 0.0 { self.below } else { self.above }
    }

    /// The share of draws around `centre` below `x`. Half the draws fall on each side.
    pub fn share_below(&self, centre: f64, x: f64) -> f64 {
        let n = Normal::standard();
        let lower = match self.below {
            s if s > 0.0 => n.cdf(((x - centre) / s).min(0.0)),
            _ if centre < x => 0.5,
            _ => 0.0,
        };
        let upper = match self.above {
            _ if x <= centre => 0.0,
            s if s > 0.0 => n.cdf((x - centre) / s) - 0.5,
            _ => 0.5,
        };
        lower + upper
    }

    /// The value a share `p` of draws around `centre` fall below: the inverse of
    /// [`share_below`](Self::share_below).
    pub fn value_at(&self, centre: f64, p: f64) -> f64 {
        let z = Normal::standard().inverse_cdf(p.clamp(f64::MIN_POSITIVE, 1.0 - f64::EPSILON));
        centre + z * if z < 0.0 { self.below } else { self.above }
    }

    /// The mean of a draw around `centre` held to 0..=1: the share of triggers a chance
    /// drawn from the range lets through, since a draw under 0 lets none and one over 1
    /// lets all.
    pub fn held_mean(&self, centre: f64) -> f64 {
        held_part(centre, self.below, f64::NEG_INFINITY, 0.0)
            + held_part(centre, self.above, 0.0, f64::INFINITY)
    }
}

/// The part of the held mean from standard normal draws `z` in `from..to`, each giving
/// `centre + spread × z` held to 0..=1.
fn held_part(centre: f64, spread: f64, from: f64, to: f64) -> f64 {
    let n = Normal::standard();
    let mass = |l: f64, u: f64| if u > l { n.cdf(u) - n.cdf(l) } else { 0.0 };
    if spread <= 0.0 {
        return centre.clamp(0.0, 1.0) * mass(from, to);
    }
    // Below `zero` the draw is held at 0, above `one` at 1, and between it is itself.
    let (zero, one) = (-centre / spread, (1.0 - centre) / spread);
    let (l, u) = (from.max(zero), to.min(one));
    let between = if u > l {
        centre * mass(l, u) + spread * (n.pdf(l) - n.pdf(u))
    } else {
        0.0
    };
    between + mass(from.max(one), to)
}

/// What a stated range gives one trigger, worked out rather than drawn (#267).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkedOut {
    /// The share of triggers its event follows at all.
    pub follows: f64,
    /// The share of those events that land in the window.
    pub inside: f64,
    /// The seconds from the trigger within which 10%, 50% and 90% of the events in the
    /// window land. None when none does.
    pub wait: Option<[f64; 3]>,
}

/// What a stated range with these parameters gives one trigger at `at`, for a question
/// whose window is `(opened, due]`, worked out from the draws [`STATED_RANGE`] makes when
/// it reacts. `None` when a number it reads is not written in the parameters (an
/// attribute or a field of the trigger), since that can differ from run to run.
pub fn worked_out(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
    at: Time,
    opened: Time,
    due: Time,
) -> Option<WorkedOut> {
    if def.form != STATED_RANGE.form || def.form_version != STATED_RANGE.version {
        return None;
    }
    let assumed = def.assumed.as_ref()?;
    let range = StatedRange::new(assumed).ok()?;
    let written = |name: &str, default: f64| match params.get(name) {
        None => Some(default),
        Some(v) => Operand::parse(name, v).ok()?.constant(),
    };
    let chance = written("chance", 1.0)?;
    let delay = written("delay", 0.0)?;
    // A value it cannot read leaves it silent.
    written("value", 0.0)?;
    let unit = Args(params).unit_seconds();
    // Seconds from the trigger to each end of the window: an event lands at the delay in
    // whole seconds, rounded half away from zero, and counts in `(open, close]`.
    let (open, close) = (opened.since(at).0, due.since(at).0);
    let fixed = |delay: f64| {
        let second = (delay * unit).round() as i64;
        f64::from(u8::from(delay >= 0.0 && open < second && second <= close))
    };
    let held = |chance: f64| chance.clamp(0.0, 1.0);
    let mut wait = [(delay * unit).round(); 3];
    let (follows, inside) = match assumed.param.as_str() {
        "chance" => (range.held_mean(chance), fixed(delay)),
        "value" => (held(chance), fixed(delay)),
        "delay" => {
            // The drawn delay is never under one second, so it lands at second 1 or later.
            let until = |second: i64| {
                if second < 1 {
                    0.0
                } else {
                    range.share_below(delay, (second as f64 + 0.5) / unit)
                }
            };
            let (from, inside) = (until(open), (until(close) - until(open)).max(0.0));
            wait = [0.1, 0.5, 0.9].map(|share| {
                let landed = range.value_at(delay, from + share * inside) * unit;
                landed.round().max(1.0)
            });
            (held(chance), inside)
        }
        _ => return None,
    };
    Some(WorkedOut {
        follows,
        inside,
        wait: (follows * inside > 0.0).then_some(wait),
    })
}

/// Stated range: the event it governs follows its trigger with probability `chance`
/// (1 unless given), after `delay` (0 unless given), carrying `value` as `field` if
/// given. The parameter its `assumed` range is for is drawn from that range each time,
/// around its current value; the others are used as they are. `measure` names that
/// parameter for the reader ([`measure`]) and changes no run.
pub static STATED_RANGE: Spec = Spec {
    form: "stated_range",
    version: "1",
    grounding: Grounding::Assumed,
    governs: Governs::Event,
    params: &[
        Param::new("chance", Kind::Operand).settable(),
        Param::new("delay", Kind::Time).settable(),
        Param::new("value", Kind::Operand).settable(),
        Param::new("field", Kind::Field),
        Param::new("unit", Kind::Word(UNITS)),
        Param::new("measure", Kind::Label),
    ],
    per_attribute: None,
    reads_governed: false,
};

/// What an assumed parameter is called when neither you nor its pack named it.
pub const UNNAMED: &str = "Stated estimate";

/// The one name a reader sees for a behaviour's assumed parameter, on every screen: the
/// description given at intake (`stated`) when the parameter reads that estimate,
/// otherwise the pack's `measure`. Never the parameter's or the behaviour's id.
pub fn measure<'a>(def: &'a BehaviourDef, stated: Option<&'a AssumedRange>) -> &'a str {
    let text = |name: &str| def.params.get(name).and_then(Value::as_text);
    let reads_estimate = def
        .assumed
        .as_ref()
        .is_some_and(|a| text(&a.param) == Some("estimate"));
    stated
        .filter(|_| reads_estimate)
        .map(|range| range.param.as_str())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| text("measure"))
        // A folder keeps the people pack it was set up with, which may have no `measure`.
        .or_else(|| {
            (def.behaviour.as_str() == "people/reply_assumed-v1").then_some("Time to reply")
        })
        .unwrap_or(UNNAMED)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Uncertain {
    Chance,
    Delay,
    Value,
}

struct Stated {
    event: EventType,
    uncertain: Uncertain,
    range: StatedRange,
    chance: Option<Operand>,
    delay: Option<Operand>,
    value: Option<(Operand, String)>,
    unit_seconds: f64,
}

pub(crate) fn stated_range(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    STATED_RANGE.check(def, params)?;
    let assumed = def
        .assumed
        .as_ref()
        .ok_or("a stated range needs its `assumed` low, best, high and sureness")?;
    let uncertain = match assumed.param.as_str() {
        "chance" => Uncertain::Chance,
        "delay" => Uncertain::Delay,
        "value" => Uncertain::Value,
        other => {
            return Err(format!(
                "the range is for `{other}`; it can be for chance, delay or value"
            ));
        }
    };
    if !params.contains_key(&assumed.param) {
        return Err(format!(
            "the range is for `{}`, which has no value",
            assumed.param
        ));
    }
    let a = Args(params);
    let value = match (a.operand("value"), a.text("field")) {
        (Some(v), Some(f)) => Some((v, f)),
        (None, None) => None,
        _ => return Err("`value` and `field` go together".into()),
    };
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: Stated {
            event: governed_event(def),
            uncertain,
            range: StatedRange::new(assumed)?,
            chance: a.operand("chance"),
            delay: a.operand("delay"),
            value,
            unit_seconds: a.unit_seconds(),
        },
    }))
}

impl React for Stated {
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        let get = |o: &Option<Operand>, default: f64| {
            o.as_ref().map_or(Some(default), |o| o.get(view, trigger))
        };
        let (Some(mut chance), Some(mut delay)) = (get(&self.chance, 1.0), get(&self.delay, 0.0))
        else {
            return Vec::new();
        };
        let mut value = match &self.value {
            Some((v, _)) => match v.get(view, trigger) {
                Some(v) => Some(v),
                None => return Vec::new(),
            },
            None => None,
        };
        // The uncertain parameter first, then whether it happens: two draws, always.
        match self.uncertain {
            Uncertain::Chance => chance = self.range.draw(chance, rng),
            // Never at the trigger's own instant: a question the same choice opens reads
            // only what comes after it, and one second is the finest step a delay has.
            Uncertain::Delay => {
                delay = self.range.draw(delay, rng).max(1.0 / self.unit_seconds);
            }
            Uncertain::Value => value = value.map(|v| self.range.draw(v, rng)),
        }
        if !rng.chance(chance) || delay < 0.0 {
            return Vec::new();
        }
        let fields = match (&self.value, value) {
            (Some((_, field)), Some(v)) => BTreeMap::from([(field.clone(), Value::Number(v))]),
            _ => BTreeMap::new(),
        };
        vec![emit(
            &self.event,
            after(trigger.at, delay, self.unit_seconds),
            view,
            fields,
        )]
    }
}
