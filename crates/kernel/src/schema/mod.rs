//! The schema, held as data: kinds, relation types, event types and groundings, each
//! versioned; the behaviour, question and choice definitions a pack adds; and the loader
//! that reads a pack folder or a kind file into these types and validates it (§03, §04).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::nouns::{
    BehaviourId, Change, Choice, ChoiceTemplateId, EntityId, EventType, Input, KindId,
    QuestionTemplateId, RelationTypeId, Value,
};
use crate::questions::{Predicate, QuestionTemplate};

pub mod checks;
pub mod fixtures;
mod load;
pub mod records;

pub use load::{LoadError, load_kind_file, load_pack};

/// The version of the closed list of groundings. A pack cannot add one.
pub const GROUNDINGS_VERSION: u32 = 1;

/// Where a value came from. Closed: the four behaviour classes, plus `observed` for what a
/// record states outright.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grounding {
    Observed,
    Rule,
    Fitted,
    Voice,
    Assumed,
}

/// The type of an attribute or an event field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Number,
    Text,
    Bool,
    Enum,
    Date,
}

/// One attribute of a kind. It is read by an observer, read by a behaviour, or both.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttributeDef {
    #[serde(rename = "type")]
    pub value_type: ValueType,
    /// Required for a number.
    #[serde(default)]
    pub unit: Option<String>,
    /// The allowed values of an enum.
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub observer: Option<Predicate>,
}

/// One field of an event type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDef {
    #[serde(rename = "type")]
    pub value_type: ValueType,
    #[serde(default)]
    pub unit: Option<String>,
}

/// An event type: what can happen, with typed fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventTypeDef {
    pub version: u32,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub fields: BTreeMap<String, FieldDef>,
}

/// A relation type, declared on the kind at its `from` end. Events of the types it
/// `carries` travel from the `to` entity to the `from` entity; `from` may read the listed
/// attributes of `to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationTypeDef {
    pub version: u32,
    #[serde(default)]
    pub about: String,
    pub to: KindId,
    #[serde(default)]
    pub carries: Vec<EventType>,
    #[serde(default)]
    pub reads: Vec<String>,
    /// Filled by the loader: the kind that declares it.
    #[serde(skip)]
    pub from: KindId,
}

/// A kind: a schema held as data. What identifies it, what it has, the events that can
/// happen to it and the relations it takes part in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KindDef {
    pub kind: KindId,
    pub version: u32,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub attributes: BTreeMap<String, AttributeDef>,
    #[serde(default)]
    pub events: BTreeMap<EventType, EventTypeDef>,
    #[serde(default)]
    pub relations: BTreeMap<RelationTypeId, RelationTypeDef>,
}

/// What a behaviour governs: an event type, or a variable (an attribute of its kind).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Event(EventType),
    Variable(String),
}

/// For an assumed behaviour: the range you gave for one parameter, your best guess, and
/// how sure you are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssumedRange {
    pub param: String,
    pub low: f64,
    pub best: f64,
    pub high: f64,
    pub sure: f64,
}

/// A behaviour as data: what an entity of a kind does, by which form, with which
/// grounding and parameters, and what it reads, emits and lets a choice set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BehaviourDef {
    pub behaviour: BehaviourId,
    pub kind: KindId,
    #[serde(default)]
    pub about: String,
    pub governs: Target,
    pub form: String,
    pub form_version: String,
    pub grounding: Grounding,
    /// The event types it reacts to.
    #[serde(default)]
    pub on: Vec<EventType>,
    /// Whether a run picks it up where the history left it: its latest trigger before the
    /// as-of time is played again at the start of a run, if nothing it emits has followed.
    /// A draw that puts an event before the as-of time is drawn again, since that event
    /// did not happen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumes: bool,
    /// Attributes it reads: `name` on its own kind, or `pack/kind.name` on a related kind.
    #[serde(default)]
    pub reads: Vec<String>,
    #[serde(default)]
    pub emits: Vec<EventType>,
    #[serde(default)]
    pub settable: Vec<Input>,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    #[serde(default)]
    pub assumed: Option<AssumedRange>,
    /// For a fitted behaviour: the backtest it passed.
    #[serde(default)]
    pub backtest: Option<String>,
    #[serde(default = "yes")]
    pub active: bool,
}

fn yes() -> bool {
    true
}

/// A typed choice that makes sense for a kind, and the questions it opens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceTemplate {
    pub choice: ChoiceTemplateId,
    #[serde(rename = "for")]
    pub for_kind: KindId,
    #[serde(default)]
    pub about: String,
    pub change: Change,
    #[serde(default)]
    pub opens: Vec<QuestionTemplateId>,
    /// How hard the choice is to take back once carried out, when the pack says. It is
    /// shown beside the choice and never changes the ranking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Undo>,
}

/// How hard a choice is to take back once carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Undo {
    Easy,
    Hard,
}

impl ChoiceTemplate {
    pub fn fill(&self, subject: EntityId) -> Choice {
        Choice {
            template: self.choice.clone(),
            subject,
            change: self.change.clone(),
        }
    }
}

/// Everything one or more packs declare, merged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schema {
    pub kinds: BTreeMap<KindId, KindDef>,
    pub event_types: BTreeMap<EventType, EventTypeDef>,
    pub relation_types: BTreeMap<RelationTypeId, RelationTypeDef>,
    pub behaviours: BTreeMap<BehaviourId, BehaviourDef>,
    pub questions: BTreeMap<QuestionTemplateId, QuestionTemplate>,
    pub choices: BTreeMap<ChoiceTemplateId, ChoiceTemplate>,
}

impl Schema {
    /// The base every pack's full schema starts from: the record types the kernel
    /// declares, and nothing else.
    pub fn base() -> Schema {
        Schema {
            event_types: records::record_types().clone(),
            ..Schema::default()
        }
    }

    /// Add another schema's definitions. A name defined twice is a problem. A record type
    /// is the kernel's, so a second copy of one is not a second definition; the loader
    /// refuses a pack that declares one.
    pub fn merge(&mut self, other: &Schema) -> Vec<String> {
        fn add<K: Ord + Clone + std::fmt::Display, V: Clone>(
            into: &mut BTreeMap<K, V>,
            from: &BTreeMap<K, V>,
            what: &str,
            problems: &mut Vec<String>,
        ) {
            for (k, v) in from {
                if into.insert(k.clone(), v.clone()).is_some() {
                    problems.push(format!("{what} {k} is defined twice"));
                }
            }
        }
        let mut problems = Vec::new();
        add(&mut self.kinds, &other.kinds, "kind", &mut problems);
        let event_types: BTreeMap<EventType, EventTypeDef> = other
            .event_types
            .iter()
            .filter(|(k, _)| !(records::is_record_type(k) && self.event_types.contains_key(*k)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        add(
            &mut self.event_types,
            &event_types,
            "event type",
            &mut problems,
        );
        add(
            &mut self.relation_types,
            &other.relation_types,
            "relation type",
            &mut problems,
        );
        add(
            &mut self.behaviours,
            &other.behaviours,
            "behaviour",
            &mut problems,
        );
        add(
            &mut self.questions,
            &other.questions,
            "question",
            &mut problems,
        );
        add(&mut self.choices, &other.choices, "choice", &mut problems);
        problems
    }

    /// The active behaviours of a kind, in name order.
    pub fn behaviours_of<'a>(
        &'a self,
        kind: &'a KindId,
    ) -> impl Iterator<Item = &'a BehaviourDef> + 'a {
        self.behaviours
            .values()
            .filter(move |b| b.active && b.kind == *kind)
    }
}

/// `pack.yaml`: what a pack is for and what it adds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub pack: String,
    pub version: String,
    /// The kernel versions it supports, such as `>=0.1 <0.2`.
    pub kernel: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub not_modelled: Vec<String>,
    #[serde(default)]
    pub uses: Vec<String>,
    /// When present, must name exactly what the folder holds.
    #[serde(default)]
    pub adds: Option<Adds>,
    #[serde(default)]
    pub permissions: BTreeMap<String, String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub settles_per_month: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Adds {
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub behaviours: Vec<String>,
    #[serde(default)]
    pub questions: Vec<String>,
    #[serde(default)]
    pub choices: Vec<String>,
    /// The other extension points belong to library crates; the kernel only keeps them.
    #[serde(flatten)]
    pub others: BTreeMap<String, Vec<String>>,
}

/// A loaded, validated pack.
#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    pub manifest: Manifest,
    /// The folder it was read from, or the kind file's folder.
    pub dir: std::path::PathBuf,
    /// What this pack itself defines.
    pub schema: Schema,
    /// This pack's schema merged with the packs it uses.
    pub full: Schema,
}
