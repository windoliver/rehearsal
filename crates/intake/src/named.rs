//! A thing a notice names that World does not hold yet (issue #233), such as the change a
//! code host asks you to review. A pack's mail layout reads the notice into an event, and
//! the event names the thing by an id of its own, the one it gets if you add it: so the
//! notices stored before you do are about it too. Each such thing is one draft, however
//! few its notices, and it is yours to add or ignore.
//!
//! This holds for a kind known by one identifier, such as a change by its id on the code
//! host. A name, a handle or an address does not say what it names, so a kind known by
//! one of those is not drafted from here.
use crate::{Draft, Intake, Interview, Mode, interview::slug};
use kernel::ledger::digest;
use kernel::nouns::{Event, EventType, Value};
use kernel::schema::{KindDef, Schema};
use privacy::handle;
use std::collections::{BTreeMap, BTreeSet};

/// The field of an event that keeps what its notice called the thing.
pub const NAMED: &str = "named";

/// The id of the thing with this name, before World holds it and after.
pub fn id(name: &str) -> String {
    format!("{}-{}", slug(name), &digest(&handle(name))[..8])
}

/// The one identifier a kind is known by.
pub(crate) fn identifier(kind: &KindDef) -> Option<&str> {
    match kind.keys.as_slice() {
        [key] if !["name", "handle", "email"].contains(&key.as_str()) => Some(key),
        _ => None,
    }
}

/// The kind an event is about, when it is known by one identifier.
pub fn kind_of<'s>(schema: &'s Schema, event: &EventType) -> Option<&'s KindDef> {
    schema
        .kinds
        .values()
        .find(|k| k.events.contains_key(event) && identifier(k).is_some())
}

impl Intake<'_> {
    /// One draft for each thing the events in `records` name that `known` does not hold.
    pub(crate) fn named(&self, records: &[Event], known: &BTreeSet<String>) -> Vec<Draft> {
        let mut found: BTreeMap<(&str, String), (Vec<&Event>, BTreeSet<String>)> = BTreeMap::new();
        for e in records {
            if let Some(name) = e.fields.get(NAMED).and_then(Value::as_text)
                && let Some(kind) = kind_of(&self.schema, &e.kind)
                && !known.contains(&handle(name))
            {
                let (events, sources) =
                    found.entry((kind.kind.as_str(), handle(name))).or_default();
                events.push(e);
                sources.extend(crate::sources(e));
            }
        }
        found
            .into_iter()
            .filter_map(|((kind, key), (events, sources))| {
                let latest = events.last()?;
                let name = latest.fields.get(NAMED).and_then(Value::as_text)?;
                let says = latest.kind.as_str().rsplit('/').next()?.replace('_', " ");
                let n = events.len();
                Some(Draft {
                    id: digest(&("named", kind, &key)),
                    input: Interview {
                        mode: Mode::Record,
                        name: name.to_owned(),
                        sentence: format!(
                            "{n} {}, the latest: {says}",
                            if n == 1 { "notice" } else { "notices" }
                        ),
                        kind: kind.to_owned(),
                        answers: vec![],
                        identifiers: vec![],
                        from: name.to_owned(),
                        to: String::new(),
                    },
                    count: n,
                    unclassified: false,
                    held_back: false,
                    sources: sources.into_iter().collect(),
                })
            })
            .collect()
    }
}
