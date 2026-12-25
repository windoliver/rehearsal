//! Which entities a record is about. A pack says so in two ways, and both are data: its
//! events name the entities they happened to, and its kinds declare the keys that
//! identify one. Whoever can be written to is known by an address, and never by a name. What
//! has no address, such as a piece of work, is also known by its whole name in a report or in
//! what somebody made. Nothing here knows which pack a kind or a key came from.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use advisor::delivery::meetings;
use advisor::situations::{APP_READING, doing::doing};
use intake::Intake;
use intake::identifiers;
use intake::things::holds;
use kernel::nouns::{Event, Value};
use kernel::schema::records::{DOCUMENT, EVENT, MESSAGE};
use sources::files::{by_program, words_of};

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
    /// They made it: a page, a change or a ticket.
    Made,
    /// The record names them some other way.
    Named,
    /// Its author tells there what they work on, and names it: something nobody can write to.
    Told,
}

impl Part<'_> {
    /// Evidence about the entity. Being copied on a message alone says nothing
    /// about the recipient. An identified thread does give evidence about its subject.
    pub(super) fn evidence(&self, e: &Event) -> bool {
        *self != Part::Named || e.kind.as_str() != MESSAGE
    }

    pub(super) fn wrote(&self) -> bool {
        matches!(self, Part::Received | Part::Made | Part::Spoke(_))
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
    /// What has no address, by its name as it is searched for.
    called: BTreeMap<String, Option<&'a str>>,
}

/// A name of one word is searched for as it is written, because it may be a common word: a
/// record on an "atlas" is not about Atlas. One this short says nothing.
const LETTERS: usize = 4;

fn is_phrase(name: &str) -> bool {
    name.split_whitespace().nth(1).is_some()
}

impl<'a> Join<'a> {
    pub(super) fn new(i: &'a Intake) -> Join<'a> {
        let mut join = Join {
            ids: BTreeMap::new(),
            records: i.record_index(),
            any: Owners::new(),
            named: BTreeMap::new(),
            called: BTreeMap::new(),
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
            let name = p.name.trim();
            if p.entity.keys.iter().any(|key| identifies(&key)) || name.chars().count() < LETTERS {
                continue;
            }
            let name = match is_phrase(name) {
                true => name.to_lowercase(),
                false => name.to_owned(),
            };
            let owner = join.called.entry(name).or_insert(Some(root));
            if *owner != Some(root) {
                *owner = None;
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

    /// What somebody names where they tell what they work on: in their report, or in what they
    /// made. A message that only says a name joins nothing. What a reply quotes is not said
    /// again.
    fn told(&self, e: &Event) -> Vec<&'a str> {
        let kinds = [MESSAGE, DOCUMENT];
        if self.called.is_empty() || !kinds.contains(&e.kind.as_str()) {
            return Vec::new();
        }
        let titles = ["subject", "title"].map(|field| text(e, field).unwrap_or_default());
        let words = words_of(e).unwrap_or_default();
        let said = [titles[0], titles[1], words.as_ref()].join("\n");
        let lower = said.to_lowercase();
        let named = |name: &String| holds(if is_phrase(name) { &lower } else { &said }, name);
        let found = self.called.iter().filter(|(name, _)| named(name));
        let found: Vec<&str> = found.filter_map(|(_, owner)| *owner).collect();
        let tells = match e.kind.as_str() {
            DOCUMENT => privacy::author(e).is_some(),
            _ => doing(titles[0], &words).is_some(),
        };
        if found.is_empty() || !tells {
            Vec::new()
        } else {
            found
        }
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
        } else if e.kind.as_str() == DOCUMENT
            && let Some(id) = privacy::author(e)
                .filter(|_| !yours)
                .and_then(|h| self.owner(&h))
        {
            found.insert(id, Part::Made);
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
        for id in self.told(e) {
            found.entry(id).or_insert(Part::Told);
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
