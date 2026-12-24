//! The nouns that are values rather than schema: time, ids, events, entities, relations,
//! beliefs and choices (design §03, "From first principles").

use std::collections::BTreeMap;
use std::fmt;

use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::decimal::Amount;
use crate::schema::Grounding;

macro_rules! id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(id: &str) -> Self {
                Self(id.to_owned())
            }
        }
    };
}

id!(
    /// A kind, named `pack/kind`.
    KindId
);
id!(
    /// An event type, named `pack/event`.
    EventType
);
id!(
    /// A relation type, named `pack/relation`.
    RelationTypeId
);
id!(
    /// A behaviour, named `pack/behaviour-vN`.
    BehaviourId
);
id!(
    /// A question template, named `pack/question-vN`.
    QuestionTemplateId
);
id!(
    /// A choice template, named `pack/choice`.
    ChoiceTemplateId
);
id!(
    /// One identified thing.
    EntityId
);
id!(
    /// One event in one log.
    EventId
);
id!(
    /// One source of observed events.
    SourceId
);
id!(
    /// A belief; its versions share the id.
    BeliefId
);
id!(
    /// A forecast in the ledger.
    ForecastId
);
id!(
    /// An input of a behaviour that a choice may set.
    Input
);

/// The pack part of a namespaced id (`pack/name`), when the id is well formed.
pub fn namespace_of(id: &str) -> Option<&str> {
    let (pack, name) = id.split_once('/')?;
    let ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    };
    (ok(pack) && ok(name)).then_some(pack)
}

// ---------------------------------------------------------------------------
// Time

/// A point in time, in whole seconds since 1970-01-01T00:00:00Z. Written as
/// `YYYY-MM-DDTHH:MM:SSZ`. Used for both clocks: when something was true, and when the
/// app learned it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(pub i64);

/// A length of time in whole seconds. Written as a count and a unit: `90s`, `30m`,
/// `6h`, `7d`, `2w`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span(pub i64);

impl Time {
    /// 0001-01-01T00:00:00Z
    pub const EARLIEST: Time = Time(-62_135_596_800);
    /// 9999-12-31T23:59:59Z
    pub const LATEST: Time = Time(253_402_300_799);

    pub fn plus(self, span: Span) -> Time {
        Time(self.0.saturating_add(span.0))
    }

    pub fn since(self, earlier: Time) -> Span {
        Span(self.0 - earlier.0)
    }

    pub fn parse(text: &str) -> Result<Time, String> {
        let bad = || format!("`{text}` is not a time written as YYYY-MM-DDTHH:MM:SSZ");
        let b = text.as_bytes();
        if b.len() != 20
            || b[4] != b'-'
            || b[7] != b'-'
            || b[10] != b'T'
            || b[13] != b':'
            || b[16] != b':'
            || b[19] != b'Z'
        {
            return Err(bad());
        }
        let num = |from: usize, to: usize| -> Result<i64, String> {
            let part = &text[from..to];
            if part.bytes().all(|c| c.is_ascii_digit()) {
                part.parse().map_err(|_| bad())
            } else {
                Err(bad())
            }
        };
        let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
        let (h, mi, s) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
        if !(1..=12).contains(&mo) || h > 23 || mi > 59 || s > 59 || d < 1 {
            return Err(bad());
        }
        let days = days_from_civil(y, mo, d);
        if civil_from_days(days) != (y, mo, d) {
            return Err(bad());
        }
        let time = Time(days * 86_400 + h * 3_600 + mi * 60 + s);
        if time < Time::EARLIEST {
            return Err(bad());
        }
        Ok(time)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let days = self.0.div_euclid(86_400);
        let secs = self.0.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        write!(
            f,
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
            secs / 3_600,
            secs % 3_600 / 60,
            secs % 60
        )
    }
}

// Days since 1970-01-01 for a date in the proleptic Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Time::parse(&text).map_err(serde::de::Error::custom)
    }
}

const UNITS: [(char, i64); 5] = [
    ('w', 604_800),
    ('d', 86_400),
    ('h', 3_600),
    ('m', 60),
    ('s', 1),
];

impl Span {
    pub fn parse(text: &str) -> Result<Span, String> {
        let bad = || format!("`{text}` is not a length of time such as 30m, 6h or 7d");
        let unit = text.chars().last().ok_or_else(bad)?;
        let count: i64 = text[..text.len() - unit.len_utf8()]
            .parse()
            .map_err(|_| bad())?;
        let size = UNITS.iter().find(|(u, _)| *u == unit).ok_or_else(bad)?.1;
        if count < 0 {
            return Err(bad());
        }
        Ok(Span(count * size))
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (unit, size) = UNITS
            .iter()
            .find(|(_, size)| self.0 % size == 0 && self.0 != 0)
            .copied()
            .unwrap_or(('s', 1));
        write!(f, "{}{unit}", self.0 / size)
    }
}

impl Serialize for Span {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Span {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Span::parse(&text).map_err(serde::de::Error::custom)
    }
}

// ---------------------------------------------------------------------------
// Values

/// A value an event field, an attribute, a parameter or an answer can hold.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Number(f64),
    Text(String),
    Decimal(Box<Amount>),
}

/// By hand, since each read of a log comes here for every field. Derived, it tries one
/// variant after the other, and each that does not fit writes the whole text into its
/// error.
impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Value;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("true, false, a number, text or an exact amount")
            }
            fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
                Ok(Value::Bool(b))
            }
            fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
                Ok(Value::Number(n as f64))
            }
            fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
                Ok(Value::Number(n as f64))
            }
            fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
                Ok(Value::Number(n))
            }
            fn visit_str<E>(self, t: &str) -> Result<Value, E> {
                Ok(Value::Text(t.to_owned()))
            }
            fn visit_string<E>(self, t: String) -> Result<Value, E> {
                Ok(Value::Text(t))
            }
            fn visit_map<A: MapAccess<'de>>(self, m: A) -> Result<Value, A::Error> {
                let amount = Amount::deserialize(MapAccessDeserializer::new(m))?;
                Ok(Value::Decimal(Box::new(amount)))
            }
        }
        d.deserialize_any(Any)
    }
}

impl Value {
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// Numbers must be finite: NaN and infinity cannot be replayed or scored.
    pub fn is_finite(&self) -> bool {
        !matches!(self, Value::Number(n) if !n.is_finite())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Number(n) => write!(f, "{n}"),
            Value::Text(t) => f.write_str(t),
            Value::Decimal(d) => write!(f, "{d}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Event

/// Something that happened to named entities at a time. Immutable. One type, kept in
/// three logs that are never mixed: observed, proposed and simulated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub id: EventId,
    #[serde(rename = "type")]
    pub kind: EventType,
    /// When it happened (the world's clock).
    pub at: Time,
    /// When the app learned of it (the record clock).
    pub recorded_at: Time,
    /// The entities it happened to.
    pub entities: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, Value>,
    /// The identity of a record whatever route it came by; two arrivals with one key are
    /// one record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_key: Option<String>,
    /// The earlier version this one replaces (an edit at the source).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<EventId>,
    /// A tombstone: the item was deleted at the source.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// A content-free marker: the content was erased.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erased: bool,
}

impl Event {
    /// An event as a behaviour or a choice proposes it. The engine or the store gives it
    /// its id and its recorded time.
    pub fn draft(
        kind: impl Into<String>,
        at: Time,
        entities: Vec<EntityId>,
        fields: BTreeMap<String, Value>,
    ) -> Event {
        Event {
            id: EventId::new(""),
            kind: EventType::new(kind),
            at,
            recorded_at: Time::EARLIEST,
            entities,
            fields,
            content_key: None,
            supersedes: None,
            deleted: false,
            erased: false,
        }
    }

    pub fn touches(&self, entity: &EntityId) -> bool {
        self.entities.contains(entity)
    }

    pub fn number(&self, field: &str) -> Option<f64> {
        self.fields.get(field).and_then(Value::as_number)
    }
}

// ---------------------------------------------------------------------------
// Entity and relation

/// One identified thing of a kind. Its state is computed from events; what is stated
/// about it here is grounded as assumed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub id: EntityId,
    pub kind: KindId,
    /// The keys that identify it across sources, named by its kind's `keys`.
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
    /// Attribute values you stated. No observer reads them; they are assumptions.
    #[serde(default)]
    pub stated: BTreeMap<String, Value>,
}

/// A typed, dated link from one entity to another. Its type says which events travel
/// from `to` to `from`, and what `from` may read of `to`. Nothing else crosses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Relation {
    #[serde(rename = "type")]
    pub kind: RelationTypeId,
    pub from: EntityId,
    pub to: EntityId,
    pub since: Time,
    #[serde(default)]
    pub until: Option<Time>,
}

impl Relation {
    pub fn holds_at(&self, at: Time) -> bool {
        self.since <= at && self.until.is_none_or(|until| at < until)
    }
}

// ---------------------------------------------------------------------------
// Belief

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefState {
    Candidate,
    Active,
    Closed,
}

/// A versioned estimate: a parameter of a behaviour, or a value no record states. Each
/// version has a spread, its evidence and its grounding, and two clocks: when it holds in
/// the world (`valid_from`, `valid_until`) and when the app knew it (`recorded_at`; a
/// version is superseded when the next one is recorded).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Belief {
    pub id: BeliefId,
    pub version: u32,
    pub about: EntityId,
    /// What it estimates: `behaviour-id:input` for a parameter, or an attribute name.
    pub of: String,
    pub estimate: Value,
    #[serde(default)]
    pub spread: Option<f64>,
    pub confidence: f64,
    pub grounding: Grounding,
    pub state: BeliefState,
    /// The records this version takes a step on. A record moves a belief once.
    #[serde(default)]
    pub evidence: Vec<EventId>,
    pub valid_from: Time,
    #[serde(default)]
    pub valid_until: Option<Time>,
    pub recorded_at: Time,
    /// Set on a version that undoes another: the version it rolls back.
    #[serde(default)]
    pub rolls_back: Option<u32>,
}

// ---------------------------------------------------------------------------
// Choice

/// Events to inject, or inputs of a behaviour to set. "Do nothing" is a choice too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Nothing,
    Inject(Vec<Inject>),
    Set(Vec<Setting>),
}

/// An event a choice puts on the clock, `after` the frame's as-of time, for the subject.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inject {
    pub event: EventType,
    #[serde(default)]
    pub after: Span,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
}

/// An input of a behaviour a choice sets, named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub behaviour: BehaviourId,
    pub input: Input,
    pub value: Value,
}

/// A typed change you could make to one entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub template: ChoiceTemplateId,
    pub subject: EntityId,
    pub change: Change,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip_and_bad_ones_are_refused() {
        for text in [
            "1970-01-01T00:00:00Z",
            "2026-03-02T08:05:00Z",
            "2024-02-29T23:59:59Z",
            "0001-01-01T00:00:00Z",
        ] {
            assert_eq!(Time::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(Time::parse("1970-01-02T00:00:01Z").unwrap(), Time(86_401));
        for text in [
            "2026-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-03-02 08:05:00Z",
            "2026-03-02T24:00:00Z",
        ] {
            assert!(Time::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn spans_round_trip() {
        assert_eq!(Span::parse("6h").unwrap(), Span(21_600));
        assert_eq!(Span(604_800).to_string(), "1w");
        assert_eq!(Span(90).to_string(), "90s");
        assert!(Span::parse("6 hours").is_err());
    }
}
