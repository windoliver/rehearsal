//! Which entities a record is about. A pack says so in two ways, and both are data: its
//! events name the entities they happened to, and its kinds declare the keys that
//! identify one. A display name is never compared. Nothing here knows which pack a kind or a key came from.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use intake::Intake;
use kernel::nouns::{Event, Value};
use kernel::schema::records::{EVENT, MESSAGE};

/// The part an entity has in a record.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part<'e> {
    /// You sent it to them, and to no one else.
    Sent,
    /// They sent it.
    Received,
    /// It is a calendar event they are on.
    Invited,
    /// They speak in it, with these turns.
    Spoke(Vec<&'e str>),
    /// The record names them some other way.
    Named,
}

impl Part<'_> {
    /// An exchange with them. Being copied on a message is not one: its words are
    /// someone else's, to someone else.
    pub(super) fn exchange(&self, e: &Event) -> bool {
        *self != Part::Named || e.kind.as_str() != MESSAGE
    }
}

pub(super) type Parties<'a, 'e> = BTreeMap<&'a str, Part<'e>>;

type Owners<'a> = HashMap<String, Option<&'a str>>;
type ScopedId<'a> = (&'a str, &'a str, &'a str, &'a str);

/// Confirmed thread and channel bindings shared by the map and weekly note.
/// Two roots claiming the same identifier cannot establish a match.
#[derive(Default)]
pub(crate) struct Bindings<'a>(HashMap<ScopedId<'a>, Option<&'a str>>);

impl<'a> Bindings<'a> {
    pub(crate) fn add(
        &mut self,
        id: &'a str,
        entries: &'a [intake::world_import::ConfirmedIdentifier],
    ) {
        for entry in entries {
            let k = &entry.key;
            let owner = self
                .0
                .entry((&k.source, &k.account_id, &k.field, &k.value))
                .or_insert(Some(id));
            if *owner != Some(id) {
                *owner = None;
            }
        }
    }

    pub(crate) fn matched(&self, e: &Event) -> BTreeSet<&'a str> {
        let mut ids = BTreeSet::new();
        if !self.0.is_empty()
            && e.kind.as_str() == MESSAGE
            && let Some(via) = text(e, "seen_via")
            && let Ok(lines) = serde_json::from_str::<Vec<ingest::Line>>(via)
        {
            for line in lines {
                for field in ["thread_id", "channel_id"] {
                    if let Some(value) = text(e, field)
                        && let Some(Some(id)) =
                            self.0.get(&(&line.source, &line.account_id, field, value))
                    {
                        ids.insert(*id);
                    }
                }
            }
        }
        ids
    }
}

/// An identifier two entities claim identifies neither.
fn claim<'a>(owners: &mut Owners<'a>, value: &str, entity: &'a str) {
    let key = privacy::handle(value);
    if key.is_empty() {
        return;
    }
    let owner = owners.entry(key).or_insert(Some(entity));
    if *owner != Some(entity) {
        *owner = None;
    }
}

fn text<'e>(e: &'e Event, field: &str) -> Option<&'e str> {
    e.fields.get(field).and_then(Value::as_text)
}

/// Every identifier of every entity. Merged entities are the one they were merged into.
pub(super) struct Join<'a> {
    ids: BTreeMap<&'a str, &'a str>,
    /// Who any key's value belongs to.
    any: Owners<'a>,
    /// Who a value belongs to when a record holds it in a field named like the key.
    named: BTreeMap<&'a str, Owners<'a>>,
    /// Scoped record ids never participate in handle or display-name matching.
    scoped: Bindings<'a>,
}

impl<'a> Join<'a> {
    pub(super) fn new(i: &'a Intake) -> Join<'a> {
        let mut join = Join {
            ids: BTreeMap::new(),
            any: Owners::new(),
            named: BTreeMap::new(),
            scoped: Bindings::default(),
        };
        for (id, p) in &i.profiles {
            let root = i.merged.get(id).unwrap_or(id).as_str();
            join.ids.insert(id, root);
            join.scoped.add(root, &p.identifiers);
            // Two entities can have one name, so a name identifies neither, as when World
            // looks for the same thing twice.
            let identifies = |(key, _): &(&String, &String)| !key.contains("name");
            for (key, value) in p.entity.keys.iter().filter(identifies) {
                claim(&mut join.any, value, root);
                claim(join.named.entry(key).or_default(), value, root);
            }
        }
        join
    }

    /// The entity with this id, or the one it was merged into.
    pub(super) fn entity(&self, id: &str) -> Option<&'a str> {
        self.ids.get(id).copied()
    }

    /// The entity this identifier belongs to, if it belongs to one only.
    pub(super) fn owner(&self, handle: &str) -> Option<&'a str> {
        self.any.get(&privacy::handle(handle)).copied().flatten()
    }

    pub(super) fn parties<'e>(&self, e: &'e Event) -> Parties<'a, 'e> {
        let mut found = Parties::new();
        let yours = e.fields.get("is_from_self") == Some(&Value::Bool(true));
        let spoke: Parties = intake::transcript::speakers(e)
            .into_iter()
            .filter_map(|s| Some((self.owner(&s.key)?, Part::Spoke(s.turns))))
            .collect();
        if !spoke.is_empty() {
            found.extend(spoke);
        } else if e.kind.as_str() == EVENT {
            let host = privacy::author(e).filter(|_| !yours);
            for who in privacy::others(e).iter().chain(&host) {
                if let Some(id) = self.owner(who) {
                    found.insert(id, Part::Invited);
                }
            }
        } else if let Some(id) = intake::correspondent(e).and_then(|h| self.owner(&h)) {
            found.insert(id, if yours { Part::Sent } else { Part::Received });
        }
        for id in self.scoped.matched(e) {
            found.entry(id).or_insert(Part::Named);
        }
        // Whatever the record's type: the entities a pack's event names, the other ends
        // of the record, and any field named like a key of some kind.
        let events = e
            .entities
            .iter()
            .filter_map(|id| self.entity(id.as_str()).or_else(|| self.owner(id.as_str())));
        let ends = privacy::others(e)
            .into_iter()
            .chain(privacy::channel(e))
            .chain(text(e, "counterparty").map(str::to_owned));
        let fields = self.named.iter().filter_map(|(key, owners)| {
            let value = text(e, key)?;
            owners.get(&privacy::handle(value)).copied().flatten()
        });
        let named: BTreeSet<&str> = events
            .chain(ends.filter_map(|h| self.owner(&h)))
            .chain(fields)
            .collect();
        for id in named {
            found.entry(id).or_insert(Part::Named);
        }
        found
    }
}

/// The record this event was read off, when the app made the event from one. It says
/// something about that record, and is not another one.
pub(super) fn read_off(e: &Event) -> Option<&str> {
    text(e, "record")
}
