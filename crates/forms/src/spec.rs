//! What each form declares, and the check every behaviour definition passes before it
//! builds: the form, its version and its grounding; each parameter known and of the right
//! type; every attribute it reads listed in the definition's `reads`; every event it can
//! emit listed in `emits`; and nothing in `settable` that this form does not let a choice
//! set.

use std::collections::{BTreeMap, BTreeSet};

use kernel::engine::{Declared, Rng, View};
use kernel::nouns::{Event, EventType, Input, Span, Time, Value};
use kernel::questions::time_unit;
use kernel::schema::{BehaviourDef, Grounding, Target};

use crate::decimal::Dec;

/// What a form does with one behaviour definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// Attributes of the behaviour's own kind that it reads.
    pub reads: BTreeSet<String>,
    /// Event types it can emit.
    pub emits: BTreeSet<EventType>,
    /// Inputs a choice may set on it.
    pub settable: BTreeSet<Input>,
}

/// The type of one parameter.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    /// A number: given as a number, as the name of an attribute of the behaviour's kind,
    /// or as `trigger.<field>`, a field of the event it reacts to. An amount written as a
    /// plain decimal string, such as `"-1234.50"`, is the number it writes, kept exact.
    Operand,
    /// A currency: a three-letter code such as `USD`, or read like an operand from an
    /// attribute or a field of the trigger.
    Currency,
    /// A length of time in the form's `unit`, given as an operand.
    Time,
    /// One word from a closed list.
    Word(&'static [&'static str]),
    /// An event type it emits.
    Event,
    /// The name of a field on the event it emits.
    Field,
    /// Words for the reader. No run uses them.
    Label,
    /// Yes or no.
    Flag,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Param {
    pub name: &'static str,
    pub kind: Kind,
    pub required: bool,
    /// A choice may set it.
    pub settable: bool,
}

impl Param {
    pub const fn new(name: &'static str, kind: Kind) -> Param {
        Param {
            name,
            kind,
            required: false,
            settable: false,
        }
    }
    pub const fn required(self) -> Param {
        Param {
            required: true,
            ..self
        }
    }
    pub const fn settable(self) -> Param {
        Param {
            settable: true,
            ..self
        }
    }
}

/// What a form governs: an event type, or a variable of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Governs {
    Event,
    Variable,
}

pub(crate) const UNITS: &[&str] = &["seconds", "minutes", "hours", "days", "weeks", "months"];

/// A month, for the forms: a twelfth of a 365-day year, 30 days and 10 hours. Statements
/// come monthly; their dates move with the calendar, and this length does not.
pub(crate) const MONTH_SECONDS: i64 = 365 * 86_400 / 12;

/// One form: its name and version, the grounding a behaviour using it has, what it
/// governs, and its parameters.
#[derive(Debug)]
pub struct Spec {
    pub form: &'static str,
    pub version: &'static str,
    pub grounding: Grounding,
    pub(crate) governs: Governs,
    pub(crate) params: &'static [Param],
    /// Parameters named `<prefix><attribute>`, one number per attribute read.
    pub(crate) per_attribute: Option<&'static str>,
    /// It reads the variable it governs.
    pub(crate) reads_governed: bool,
}

impl Spec {
    /// The inputs this form lets a choice set.
    pub fn settable(&self) -> impl Iterator<Item = &'static str> {
        self.params.iter().filter(|p| p.settable).map(|p| p.name)
    }

    /// Check a definition, with the parameters a run uses, against this form.
    pub fn check(
        &self,
        def: &BehaviourDef,
        params: &BTreeMap<String, Value>,
    ) -> Result<Declaration, String> {
        let form = self.form;
        if def.form != form {
            return Err(format!("it names form `{}`, not `{form}`", def.form));
        }
        if def.form_version != self.version {
            return Err(format!(
                "form `{form}` version {} is not available; this is version {}",
                def.form_version, self.version
            ));
        }
        if def.grounding != self.grounding {
            return Err(format!(
                "a behaviour on the {form} form is grounded as {:?}, not {:?}",
                self.grounding, def.grounding
            ));
        }
        let governed = match (&def.governs, self.governs) {
            (Target::Event(_), Governs::Event) | (Target::Variable(_), Governs::Variable) => {
                &def.governs
            }
            _ => {
                return Err(format!(
                    "the {form} form governs {}",
                    match self.governs {
                        Governs::Event => "an event type",
                        Governs::Variable => "a variable",
                    }
                ));
            }
        };

        let mut reads = BTreeSet::new();
        let mut emits = BTreeSet::new();
        if let Target::Event(e) = governed {
            emits.insert(e.clone());
        }
        if let (true, Target::Variable(v)) = (self.reads_governed, governed) {
            reads.insert(v.clone());
        }
        let mut time_given = None;
        for (name, value) in params {
            if let Some(attr) = self.per_attribute.and_then(|p| name.strip_prefix(p)) {
                own_attribute(attr)?;
                if value.as_number().is_none() {
                    return Err(format!("`{name}` is a number"));
                }
                reads.insert(attr.to_owned());
                continue;
            }
            let Some(param) = self.params.iter().find(|p| p.name == name) else {
                return Err(format!("`{name}` is not a parameter of the {form} form"));
            };
            match (param.kind, value) {
                (Kind::Operand | Kind::Time, _) => {
                    let operand = Operand::parse(name, value)?;
                    if matches!(param.kind, Kind::Time) {
                        time_given.get_or_insert(name);
                        if operand.constant().is_some_and(|n| n < 0.0) {
                            return Err(format!("`{name}` is a length of time, not below 0"));
                        }
                    }
                    if let Operand::Attribute(attr) = operand {
                        reads.insert(attr);
                    }
                }
                (Kind::Currency, _) => {
                    if let Currency::Read(Operand::Attribute(attr)) = Currency::parse(name, value)?
                    {
                        reads.insert(attr);
                    }
                }
                (Kind::Word(words), Value::Text(w)) if words.contains(&w.as_str()) => {}
                (Kind::Word(words), _) => {
                    return Err(format!("`{name}` is one of {}", words.join(", ")));
                }
                (Kind::Event, Value::Text(e)) => {
                    emits.insert(EventType::new(e.as_str()));
                }
                (Kind::Field, Value::Text(_)) | (Kind::Flag, Value::Bool(_)) => {}
                (Kind::Event | Kind::Field, _) => return Err(format!("`{name}` is a name")),
                (Kind::Flag, _) => return Err(format!("`{name}` is true or false")),
                (Kind::Label, Value::Text(words)) if !words.trim().is_empty() => {}
                (Kind::Label, _) => return Err(format!("`{name}` is a short name in words")),
            }
        }
        if let Some(missing) = self
            .params
            .iter()
            .find(|p| p.required && !params.contains_key(p.name))
        {
            return Err(format!("the {form} form needs `{}`", missing.name));
        }
        if let Some(name) = time_given
            && !params.contains_key("unit")
        {
            return Err(format!("`{name}` is a length of time; give its `unit`"));
        }

        for input in &def.settable {
            if !self
                .params
                .iter()
                .any(|p| p.settable && p.name == input.as_str())
            {
                return Err(format!("a choice may not set `{input}` on the {form} form"));
            }
        }
        if let Some(attr) = reads.iter().find(|a| !def.reads.contains(a)) {
            return Err(format!("it reads `{attr}`, which is not in its `reads`"));
        }
        if let Some(event) = emits.iter().find(|e| !def.emits.contains(e)) {
            return Err(format!("it emits {event}, which is not in its `emits`"));
        }
        Ok(Declaration {
            reads,
            emits,
            settable: def.settable.iter().cloned().collect(),
        })
    }
}

fn own_attribute(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains(['/', '.']) {
        return Err(format!(
            "`{name}` is not an attribute of the behaviour's own kind; forms read only those"
        ));
    }
    Ok(())
}

/// A number a form reads when it reacts.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Operand {
    Number(f64),
    /// A constant written as a decimal string, read exactly.
    Amount(Dec),
    Attribute(String),
    Field(String),
}

impl Operand {
    pub fn parse(name: &str, value: &Value) -> Result<Operand, String> {
        match value {
            Value::Number(n) if n.is_finite() => Ok(Operand::Number(*n)),
            Value::Text(t) if Dec::parse(t).is_some() => {
                Ok(Operand::Amount(Dec::parse(t).expect("parsed")))
            }
            Value::Text(t) => match t.strip_prefix("trigger.") {
                Some(field) if !field.is_empty() => Ok(Operand::Field(field.to_owned())),
                _ => own_attribute(t).map(|()| Operand::Attribute(t.clone())),
            },
            _ => Err(format!(
                "`{name}` is a number, an attribute, or trigger.<field>"
            )),
        }
    }

    /// Its value when it is written as a number or an amount, not read when it reacts.
    pub fn constant(&self) -> Option<f64> {
        match self {
            Operand::Number(n) => Some(*n),
            Operand::Amount(d) => Some(d.to_f64()),
            _ => None,
        }
    }

    /// What it holds now: `None` when the attribute is unknown or the trigger lacks the
    /// field.
    fn value(&self, view: &View, trigger: &Event) -> Option<Value> {
        match self {
            Operand::Number(n) => Some(Value::Number(*n)),
            Operand::Amount(d) => Some(Value::Text(d.to_string())),
            Operand::Attribute(a) => view.attributes.get(a)?.value.clone(),
            Operand::Field(f) => trigger.fields.get(f).cloned(),
        }
    }

    /// Its value now as a number: `None` when the attribute is unknown, the trigger lacks
    /// the field, or what it holds is neither a number nor an amount.
    pub fn get(&self, view: &View, trigger: &Event) -> Option<f64> {
        match self.value(view, trigger)? {
            Value::Number(n) => Some(n),
            Value::Text(t) => Dec::parse(&t).map(|d| d.to_f64()),
            _ => None,
        }
        .filter(|v| v.is_finite())
    }

    /// Its value now as an exact amount, for the forms that write money.
    pub fn amount(&self, view: &View, trigger: &Event) -> Option<Dec> {
        Dec::of(&self.value(view, trigger)?)
    }
}

/// The currency of an amount a form writes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Currency {
    Code(String),
    Read(Operand),
}

impl Currency {
    pub fn parse(name: &str, value: &Value) -> Result<Currency, String> {
        let bad = || {
            format!("`{name}` is a three-letter code such as USD, an attribute, or trigger.<field>")
        };
        match value {
            Value::Text(t) if kernel::decimal::valid_unit(t) => Ok(Currency::Code(t.clone())),
            Value::Text(_) => Operand::parse(name, value)
                .map(Currency::Read)
                .map_err(|_| bad()),
            _ => Err(bad()),
        }
    }

    /// The code now: `None` when it is unknown or not a three-letter code.
    pub fn get(&self, view: &View, trigger: &Event) -> Option<String> {
        match self {
            Currency::Code(c) => Some(c.clone()),
            Currency::Read(o) => match o.value(view, trigger)? {
                Value::Text(t) if kernel::decimal::valid_unit(&t) => Some(t),
                _ => None,
            },
        }
    }
}

/// The checked parameters of one definition, read by name.
pub(crate) struct Args<'a>(pub &'a BTreeMap<String, Value>);

impl Args<'_> {
    pub fn operand(&self, name: &str) -> Option<Operand> {
        self.0
            .get(name)
            .map(|v| Operand::parse(name, v).expect("checked"))
    }
    pub fn currency(&self, name: &str) -> Option<Currency> {
        self.0
            .get(name)
            .map(|v| Currency::parse(name, v).expect("checked"))
    }
    pub fn text(&self, name: &str) -> Option<String> {
        self.0.get(name).and_then(Value::as_text).map(str::to_owned)
    }
    pub fn flag(&self, name: &str) -> bool {
        matches!(self.0.get(name), Some(Value::Bool(true)))
    }
    /// Seconds in the form's unit, if one is given.
    pub fn unit_seconds(&self) -> f64 {
        match self.text("unit").as_deref() {
            Some("months") => MONTH_SECONDS as f64,
            u => u.and_then(time_unit).unwrap_or(1) as f64,
        }
    }
}

/// `amount` units of time after `at`, to the second.
pub(crate) fn after(at: Time, amount: f64, unit_seconds: f64) -> Time {
    at.plus(Span((amount * unit_seconds).round() as i64))
}

/// A behaviour built from a form: what its definition declared, and what it does.
pub(crate) struct Built<F> {
    pub declared: Declared,
    pub form: F,
}

pub(crate) trait React {
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event>;
}

impl<F: React> kernel::api::Behaviour for Built<F> {
    fn governs(&self) -> &Target {
        &self.declared.governs
    }
    fn grounding(&self) -> Grounding {
        self.declared.grounding
    }
    fn settable(&self) -> &[Input] {
        &self.declared.settable
    }
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        self.form.react(view, trigger, rng)
    }
}

/// The event type a behaviour governs, once checked.
pub(crate) fn governed_event(def: &BehaviourDef) -> EventType {
    match &def.governs {
        Target::Event(e) => e.clone(),
        Target::Variable(_) => unreachable!("checked: the form governs an event type"),
    }
}

/// One event of `kind` for the behaviour's entity.
pub(crate) fn emit(
    kind: &EventType,
    at: Time,
    view: &View,
    fields: BTreeMap<String, Value>,
) -> Event {
    Event::draft(kind.as_str(), at, vec![view.entity.clone()], fields)
}
