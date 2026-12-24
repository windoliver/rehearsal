//! Which entities a record is about. A pack says so in two ways, and both are data: its
//! events name the entities they happened to, and its kinds declare the keys that
//! identify one. A display name is never compared. Nothing here knows which pack a kind or a key came from.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use advisor::delivery::meetings;
use advisor::situations::APP_READING;
use intake::Intake;
use intake::identifiers;
use kernel::nouns::{Event, Value};
use kernel::schema::records::{EVENT, MESSAGE};
use sources::files::by_program;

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
    /// This message is about the entity: a confirmed identifier says so, or a calendar or a
    /// mail program wrote it in their name, or to them in yours.
    Subject,
    /// The record names them some other way.
    Named,
}

impl Part<'_> {
    /// Evidence about the entity. Being copied on a message alone says nothing
    /// about the recipient. An identified thread does give evidence about its subject.
    pub(super) fn evidence(&self, e: &Event) -> bool {
        *self != Part::Named || e.kind.as_str() != MESSAGE
    }
}

pub(super) type Parties<'a, 'e> = BTreeMap<&'a str, Part<'e>>;

type Owners<'a> = HashMap<String, Option<&'a str>>;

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
    /// A record key can only match its own field, never a correspondent.
    records: identifiers::Index<'a>,
    /// Who any key's value belongs to.
    any: Owners<'a>,
    /// Who a value belongs to when a record holds it in a field named like the key.
    named: BTreeMap<&'a str, Owners<'a>>,
}

impl<'a> Join<'a> {
    pub(super) fn new(i: &'a Intake) -> Join<'a> {
        let mut join = Join {
            ids: BTreeMap::new(),
            records: i.record_index(),
            any: Owners::new(),
            named: BTreeMap::new(),
        };
        for (id, p) in &i.profiles {
            let root = i.merged.get(id).unwrap_or(id).as_str();
            join.ids.insert(id, root);
            // Two entities can have one name, so a name identifies neither, as when World
            // looks for the same thing twice.
            let identifies = |(key, _): &(&String, &String)| {
                !key.contains("name") && !identifiers::supported(key)
            };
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
        // A meeting that was called off brings nobody together.
        if e.kind.as_str() == EVENT && meetings::called_off(e) {
            return found;
        }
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
            let written = |field| text(e, field).unwrap_or_default();
            let part = if by_program(written("subject"), written("body_text")) {
                Part::Subject
            } else if yours {
                Part::Sent
            } else {
                Part::Received
            };
            found.insert(id, part);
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
        for id in self.records.named(e) {
            let part = if e.kind.as_str() == MESSAGE {
                Part::Subject
            } else {
                Part::Named
            };
            found.entry(id).or_insert(part);
        }
        for id in named {
            found.entry(id).or_insert(Part::Named);
        }
        found
    }
}

/// Whether the app made this event by itself: it read a record, or the clock.
pub(super) fn by_the_app(e: &Event) -> bool {
    text(e, "source") == Some(APP_READING)
}

/// The record this event was read off, when the app made the event from one. It says
/// something about that record, and is not another one.
pub(super) fn read_off(e: &Event) -> Option<&str> {
    text(e, "record")
}
