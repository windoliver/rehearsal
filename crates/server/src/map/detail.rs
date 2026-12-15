//! One entity of the map: what is linked to it, its newest records, and what its kind
//! declares about it. A kind's attributes, events and `about` text are data in its pack,
//! so a new kind shows them with no change here.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use intake::Intake;
use intake::packs::map::Tuning;
use kernel::nouns::{Event, EventType, Time, Value};
use kernel::questions::read_attribute;
use kernel::schema::records::{DOCUMENT, EVENT, MESSAGE, is_record_type, record_types};
use serde::Serialize;

use super::join::Part;
use super::records::{self, Places};
use super::{CAPS, Known, Model, Node, plain, rank, seen_together, when};
use crate::Shared;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entity {
    /// Its node, as the map has it.
    pub node: Node,
    /// Why it ranks where it does, in counts.
    pub why: String,
    pub details: Details,
    /// Those waiting for you first, then those seen together, then the links you confirmed.
    pub links: Vec<Linked>,
    /// Its newest records.
    pub recent: Vec<Recent>,
    /// The subjects of its records, most used first.
    pub topics: Vec<Topic>,
    /// The threads, files and links its records name.
    pub places: Places,
    /// A reply a person can keep as an observation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation: Option<Observation>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Details {
    /// What its kind is.
    pub about: String,
    /// Those its pack says lead, those its kind's behaviours read, then the rest by name.
    pub attributes: Vec<Attribute>,
    /// What happened to it, most often first, then what its kind declares and no record
    /// shows yet.
    pub events: Vec<Happened>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Attribute {
    pub name: String,
    pub about: String,
    pub unit: Option<String>,
    pub value: Option<String>,
    /// `observed` in records, `stated` by you, or `unknown`.
    pub known: &'static str,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Happened {
    pub kind: String,
    pub name: String,
    pub about: String,
    pub count: usize,
    /// The day of the last one. Empty if there is none.
    pub last: String,
}

/// A link of one entity, from its side.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Linked {
    /// The other end.
    pub id: String,
    pub name: String,
    pub kind: String,
    /// What kind of link it is.
    pub relation: String,
    pub label: String,
    /// What a link of this kind means.
    pub about: String,
    pub incoming: bool,
    pub known: Known,
    pub direction: Option<String>,
    pub strength: Option<String>,
    pub since: String,
    pub records: usize,
    /// The filters in the address keep it.
    pub drawn: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recent {
    pub at: String,
    pub source: String,
    pub direction: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Topic {
    pub name: String,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Observation {
    /// When you sent the message it answered.
    pub sent: Time,
    pub then: String,
}

pub(super) fn text<'a>(e: &'a Event, field: &str) -> &'a str {
    e.fields
        .get(field)
        .and_then(Value::as_text)
        .unwrap_or_default()
}

pub(super) fn excerpt(raw: &str, n: usize) -> String {
    let mut chars = raw.trim().chars();
    let mut s: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s
}

fn sentence(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The subject of a record that has one.
pub(super) fn subject(e: &Event) -> String {
    let field = if e.kind.as_str() == MESSAGE {
        "subject"
    } else {
        "title"
    };
    let raw = text(e, field).trim();
    let bare = raw
        .strip_prefix("Re: ")
        .or_else(|| raw.strip_prefix("RE: "));
    let title = excerpt(bare.unwrap_or(raw), 100);
    if title == "pasted text" {
        String::new()
    } else {
        title
    }
}

/// A field every record has. It says how the record arrived.
pub(super) fn enveloped(name: &str) -> bool {
    record_types().values().all(|d| d.fields.contains_key(name))
}

/// What a record without a text of its own says: the fields its type declares, with
/// their units.
fn facts(i: &Intake<'_>, e: &Event) -> String {
    let Some(def) = i
        .schema
        .event_types
        .get(&e.kind)
        .or_else(|| record_types().get(&e.kind))
    else {
        return String::new();
    };
    def.fields
        .iter()
        .filter(|(name, _)| !enveloped(name))
        .filter_map(|(name, field)| {
            let value = e.fields.get(name).map(ToString::to_string)?;
            let words = plain(name);
            match field.unit.as_deref() {
                _ if value.is_empty() => None,
                Some(unit) if unit == words => Some(format!("{value} {unit}")),
                Some(unit) => Some(format!("{words} {value} {unit}")),
                None => Some(format!("{words} {value}")),
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

// A proposed observation can be accepted without transcribing the messages.
// Require a direct reply in the same thread and source. No quoted text
// becomes a belief, and this duration never changes the reply model.
fn response(sent: &Event, reply: &Event) -> Option<Observation> {
    let direct = |e: &Event| privacy::others(e).len() == 1;
    if sent.kind.as_str() != MESSAGE
        || reply.kind.as_str() != MESSAGE
        || !direct(sent)
        || !direct(reply)
        || sent.fields.get("is_from_self") != Some(&Value::Bool(true))
        || reply.fields.get("is_from_self") != Some(&Value::Bool(false))
        || privacy::author(sent)? != privacy::others(reply)[0]
        || privacy::author(reply)? != privacy::others(sent)[0]
        || text(sent, "thread_id").is_empty()
        || text(sent, "thread_id") != text(reply, "thread_id")
        || intake::sources(sent).is_disjoint(&intake::sources(reply))
    {
        return None;
    }
    let seconds = reply.at.0.checked_sub(sent.at.0)?;
    if seconds <= 0 {
        return None;
    }
    let delay = if seconds < 60 {
        "less than a minute".to_owned()
    } else {
        let (n, unit) = if seconds % 3600 == 0 {
            (seconds / 3600, "hour")
        } else {
            (seconds / 60, "minute")
        };
        format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
    };
    Some(Observation {
        sent: sent.at,
        then: format!("Replied {delay} later in the same thread"),
    })
}

impl<'a> Model<'a> {
    /// One entity's part of the model.
    pub fn entity(&self, s: &Shared, i: &Intake<'_>, id: &str) -> Result<Entity> {
        let node = self.map.nodes.iter().find(|n| n.id == id);
        let node = node.context("No such entity")?.clone();
        let mut newest: Vec<(&Event, &Part, Recent)> = vec![];
        let mut happened: BTreeMap<&EventType, (usize, String)> = BTreeMap::new();
        let mut mine: Vec<Event> = vec![];
        for (e, parties) in self.records.iter().zip(&self.parties) {
            let Some(part) = parties.get(id) else {
                continue;
            };
            if !is_record_type(&e.kind) {
                let (count, last) = happened.entry(&e.kind).or_default();
                *count += 1;
                *last = when(e).max(std::mem::take(last));
                // The attributes below read the events that name this entity. One that
                // names it by a key, or by an id since merged into it, names it too.
                let mut e = e.clone();
                if !e.entities.iter().any(|x| x.as_str() == id) {
                    e.entities.push(id.into());
                }
                mine.push(e);
            }
            if self.source_of(e).is_some() || !part.evidence(e) {
                continue;
            }
            for item in recent(i, e, part, subject(e)) {
                let at = newest.partition_point(|(prior, ..)| prior.at >= e.at);
                newest.insert(at, (e, part, item));
                newest.truncate(CAPS.records);
            }
        }
        let observation = match &newest[..] {
            [(latest, Part::Received, _), (before, Part::Sent, _), ..] => response(before, latest),
            _ => None,
        };
        let mut topics = self.topics_of(id);
        topics.truncate(CAPS.topics);
        let (signals, place) = &self.standing[id];
        Ok(Entity {
            why: rank::why(signals, *place, self.map.nodes.len()),
            details: details(i, &self.tuning, &node, &happened, &mine, s.now()),
            links: self.links_of(i, id),
            places: records::places(&self.records_of(id, None)),
            node,
            recent: newest.into_iter().map(|(_, _, item)| item).collect(),
            topics,
            observation,
        })
    }

    /// The subjects of its exchanges, most used first.
    pub(super) fn topics_of(&self, id: &str) -> Vec<Topic> {
        let mut topics: BTreeMap<String, usize> = BTreeMap::new();
        for (e, part) in self.records_of(id, None) {
            let title = subject(e);
            if part.evidence(e) && !title.is_empty() {
                *topics.entry(title).or_default() += 1;
            }
        }
        let mut topics: Vec<Topic> = topics
            .into_iter()
            .map(|(name, count)| Topic { name, count })
            .collect();
        topics.sort_by_key(|t| std::cmp::Reverse(t.count));
        topics
    }

    pub(super) fn links_of(&self, i: &Intake<'_>, id: &str) -> Vec<Linked> {
        let end = |other: &str| {
            let p = &i.profiles[other];
            (
                p.name.clone(),
                super::kind_name(p.entity.kind.as_str()).to_owned(),
            )
        };
        let mut out: Vec<Linked> = self
            .map
            .links
            .iter()
            .filter(|l| l.from == id || l.to == id)
            .map(|l| {
                let incoming = l.known != Known::Observed && l.to == id;
                let other = if l.to == id { &l.from } else { &l.to };
                let (name, kind) = end(other);
                Linked {
                    id: other.clone(),
                    name,
                    kind,
                    relation: l.kind.clone(),
                    label: l.label.clone(),
                    about: l.about.clone(),
                    incoming,
                    known: l.known,
                    direction: l.direction.clone(),
                    strength: l.strength.clone(),
                    since: l.since.clone(),
                    records: l.records,
                    drawn: l.drawn,
                }
            })
            .collect();
        // The whole map leaves some pairs out. Here there is one side, so each of them has
        // room.
        for (a, b) in self.unlisted.iter().filter(|(a, b)| *a == id || *b == id) {
            let other = if *a == id { b } else { a };
            let (name, kind) = end(other);
            let pair = &self.pairs[&(*a, *b)];
            out.push(Linked {
                id: (*other).to_owned(),
                name,
                kind,
                relation: super::SEEN.into(),
                label: seen_together(pair.records),
                about: super::SEEN_ABOUT.into(),
                incoming: false,
                known: Known::Observed,
                direction: None,
                strength: None,
                since: pair.since.to_string(),
                records: pair.records,
                drawn: self
                    .filter
                    .keeps([a, b], Known::Observed, super::SEEN, None),
            });
        }
        // Links you stated keep the order you made them in. Of those only seen, the ones to
        // what matters most lead, because the screen draws the first few.
        out.sort_by_key(|l| match l.known {
            Known::Assumed => (0, 0),
            Known::Observed => (1, self.standing[&l.id].1),
            Known::Confirmed => (2, 0),
        });
        out
    }
}

/// The lines a record adds to the newest ones: one, or the last turns they speak in it.
pub(super) fn recent(i: &Intake<'_>, e: &Event, part: &Part<'_>, title: String) -> Vec<Recent> {
    let kind = e.kind.as_str();
    let direction = match part {
        Part::Spoke(_) => "Transcript",
        Part::Sent => "Sent",
        Part::Received => "Received",
        Part::Invited => "Meeting",
        Part::Subject => "Message",
        Part::Named if kind == MESSAGE => "Message",
        Part::Named if kind == EVENT => "Meeting",
        Part::Named if kind == DOCUMENT => "Document",
        Part::Named if is_record_type(&e.kind) => "Transaction",
        Part::Named => "Event",
    };
    let own = [text(e, "body_text")];
    let lines: &[&str] = match part {
        Part::Spoke(turns) => turns,
        _ => &own,
    };
    let title = if title.is_empty() && !is_record_type(&e.kind) {
        sentence(&plain(kind))
    } else {
        title
    };
    lines
        .iter()
        .rev()
        .take(CAPS.records)
        .map(|line| Recent {
            at: when(e),
            source: intake::sources(e).into_iter().next().unwrap_or_default(),
            direction: direction.into(),
            title: title.clone(),
            body: if line.is_empty() && *part == Part::Named {
                excerpt(&facts(i, e), 230)
            } else {
                excerpt(line, 230)
            },
        })
        .collect()
}

fn details(
    i: &Intake<'_>,
    tuning: &Tuning,
    node: &Node,
    happened: &BTreeMap<&EventType, (usize, String)>,
    mine: &[Event],
    now: Time,
) -> Details {
    let entity = &i.profiles[&node.id].entity;
    let Some(kind) = i.schema.kinds.get(&entity.kind) else {
        return Details {
            about: String::new(),
            attributes: vec![],
            events: vec![],
        };
    };
    let read: BTreeSet<&str> = i
        .schema
        .behaviours_of(&entity.kind)
        .flat_map(|b| b.reads.iter().map(String::as_str))
        .collect();
    let mut attributes: Vec<Attribute> = kind
        .attributes
        .iter()
        .map(|(name, a)| {
            let seen = a
                .observer
                .as_ref()
                .and_then(|p| read_attribute(p, &entity.id, mine, now));
            // A value a record gives stands over one you stated, as in a forecast.
            let stated = entity.stated.get(name).filter(|_| a.observer.is_none());
            let known = match (&seen, stated) {
                (Some(_), _) => "observed",
                (None, Some(_)) => "stated",
                (None, None) => "unknown",
            };
            Attribute {
                name: name.clone(),
                about: a.about.clone(),
                unit: a.unit.clone(),
                value: seen.as_ref().or(stated).map(ToString::to_string),
                known,
            }
        })
        .collect();
    let lead = tuning.lead(&entity.kind);
    attributes.sort_by_key(|a| {
        let place = lead.iter().position(|name| *name == a.name);
        (place.unwrap_or(lead.len()), !read.contains(a.name.as_str()))
    });
    let mut events: Vec<Happened> = kind
        .events
        .keys()
        .chain(happened.keys().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|id| {
            let (count, last) = happened.get(id).cloned().unwrap_or_default();
            let def = i.schema.event_types.get(id);
            Happened {
                kind: id.to_string(),
                name: plain(id.as_str()),
                about: def.map(|d| d.about.clone()).unwrap_or_default(),
                count,
                last,
            }
        })
        .collect();
    events.sort_by_key(|e| std::cmp::Reverse(e.count));
    Details {
        about: kind.about.clone(),
        attributes,
        events,
    }
}
