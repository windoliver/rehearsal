//! The assumed form: a stated range. You give a low, a best guess, a high, and how sure
//! you are that the truth is inside. Ranges people call 80% sure held 68% of the time
//! (Speirs-Bridge 2010), so the range is stored wider than given: the stated share is
//! scaled by [`HOLDS`] before it sets the spread (§04 "From assumed to scored").

use std::collections::BTreeMap;

use kernel::api::Behaviour;
use kernel::engine::{Declared, Rng, View};
use kernel::nouns::{Event, EventType, Value};
use kernel::schema::{AssumedRange, BehaviourDef, Grounding};
use statrs::distribution::{ContinuousCDF, Normal};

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
