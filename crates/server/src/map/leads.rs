//! What in the records is worth a look (the Discover list of issue 170). Each lead is a
//! count over stored data, with the records behind it. No model is called, and nothing is
//! confirmed, linked or merged.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::Result;
use intake::Intake;
use kernel::nouns::{Event, Time, Value};
use serde::{Deserialize, Serialize};

use super::ask::Named;
use super::{CAPS, Known, Model, day, quiet_before, when};
use crate::Shared;
use crate::intake_routes::access;

/// Records that make a pair, or a subject, worth a look.
const TOGETHER: usize = 3;
const RECURS: usize = 3;
/// Links and open items that rest on an entity, and the days its last statement may be old.
const RESTS: usize = 3;
const STALE_AFTER: i64 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Two entities keep turning up on the same records, and you confirmed no link.
    MissingLink,
    /// A name or a subject keeps turning up, and no entity has it.
    NotInWorld,
    /// Much rests on an entity you have said nothing about lately.
    MuchDepends,
}

/// A lead as an answer gives it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Lead {
    pub lead: Kind,
    pub entities: Vec<Named>,
    /// What is not in World yet, in the words of the records.
    pub name: Option<String>,
    pub count: usize,
    pub why: String,
    /// When the newest statement about it was made, if what it needs is a newer one.
    pub said: Option<Time>,
    /// The newest records behind it.
    pub records: Vec<Behind>,
}

/// A record behind a lead. Its text stays in the store.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Behind {
    pub id: String,
    pub at: String,
    /// The type of the record.
    pub kind: String,
    pub source: String,
}

pub(super) struct Found {
    pub kind: Kind,
    pub ends: Vec<String>,
    pub name: Option<String>,
    pub count: usize,
    pub why: String,
    pub said: Option<Time>,
    pub records: Vec<Behind>,
    /// A record behind it may not leave this machine.
    pub local: bool,
}

pub(super) fn behind(mut records: Vec<&Event>) -> Vec<Behind> {
    records.sort_by_key(|e| std::cmp::Reverse(e.at));
    let row = |e: &Event| Behind {
        id: e.id.to_string(),
        at: when(e),
        kind: e.kind.to_string(),
        source: intake::sources(e).into_iter().next().unwrap_or_default(),
    };
    records.into_iter().take(CAPS.records).map(row).collect()
}

/// What a record may name someone by: a speaker, who it was with, or a short field.
fn names(e: &Event) -> BTreeSet<String> {
    let fields = e.fields.values().filter_map(Value::as_text);
    let speakers = intake::transcript::speakers(e);
    fields
        .filter(|text| text.len() <= 320)
        .map(str::to_owned)
        .chain(intake::correspondent(e))
        .chain(speakers.into_iter().map(|speaker| speaker.key))
        .map(|name| privacy::handle(&name))
        .collect()
}

impl Model<'_> {
    /// Only original records count. A machine's messages are no evidence of a tie.
    pub(super) fn lead_records(&self, s: &Shared) -> Result<Vec<usize>> {
        let automated = commitments::records::automated(s.db())?;
        Ok((0..self.records.len())
            .filter(|n| {
                let e = &self.records[*n];
                self.source_of(e).is_none() && !automated.is(e)
            })
            .collect())
    }

    pub(super) fn leads(&self, s: &Shared, i: &Intake<'_>) -> Result<Vec<Found>> {
        let own = self.lead_records(s)?;
        let mut out = self.missing_links(&own);
        out.extend(self.not_in_world(s, i, &own)?);
        out.extend(self.much_depends(s)?);
        Ok(out)
    }

    fn missing_links(&self, own: &[usize]) -> Vec<Found> {
        let mut pairs: BTreeMap<(&str, &str), Vec<&Event>> = BTreeMap::new();
        for n in own {
            let ids: Vec<&str> = self.names(*n).collect();
            if ids.len() > CAPS.crowd {
                continue;
            }
            for (at, a) in ids.iter().enumerate() {
                for b in &ids[at + 1..] {
                    let shared = pairs.entry((a, b)).or_default();
                    shared.push(&self.records[*n]);
                }
            }
        }
        for l in &self.map.links {
            if l.known == Known::Confirmed {
                pairs.remove(&(l.from.as_str(), l.to.as_str()));
                pairs.remove(&(l.to.as_str(), l.from.as_str()));
            }
        }
        pairs
            .into_iter()
            .filter(|(_, shared)| shared.len() >= TOGETHER)
            .map(|((a, b), shared)| Found {
                kind: Kind::MissingLink,
                ends: vec![a.to_owned(), b.to_owned()],
                name: None,
                count: shared.len(),
                why: format!("On {} records together, with no link.", shared.len()),
                said: None,
                records: behind(shared),
                local: false,
            })
            .collect()
    }

    fn not_in_world(&self, s: &Shared, i: &Intake<'_>, own: &[usize]) -> Result<Vec<Found>> {
        let stay = access::Stay::read(s)?;
        let mut out = vec![];
        let mut add = |name: String, count: usize, why: String, records: Vec<&Event>| {
            out.push(Found {
                kind: Kind::NotInWorld,
                ends: vec![],
                name: Some(name),
                count,
                why,
                said: None,
                local: records.is_empty() || stay.here(&records),
                records: behind(records),
            });
        };
        let mut named: HashMap<String, Vec<&Event>> = HashMap::new();
        for n in own {
            for name in names(&self.records[*n]) {
                named.entry(name).or_default().push(&self.records[*n]);
            }
        }
        // The names World already offers to add.
        for draft in i.current_counts()? {
            let records = named.get(&privacy::handle(&draft.input.from));
            let records = records.cloned().unwrap_or_default();
            let why = format!("{}. No entity has this name.", draft.input.sentence);
            add(draft.input.name, draft.count, why, records);
        }
        let known: Vec<String> = i.profiles.values().map(|p| p.name.to_lowercase()).collect();
        let mut subjects: BTreeMap<String, (String, Vec<&Event>)> = BTreeMap::new();
        for n in own {
            let e = &self.records[*n];
            let subject = super::detail::subject(e);
            if !subject.is_empty() {
                let same = subjects.entry(subject.to_lowercase());
                same.or_insert_with(|| (subject, vec![])).1.push(e);
            }
        }
        for (words, (subject, records)) in subjects {
            let held = |name: &String| words.contains(name.as_str()) || name.contains(&words);
            if records.len() >= RECURS && !known.iter().any(held) {
                let n = records.len();
                let why = format!("The subject of {n} records. No entity matches it.");
                add(subject, n, why, records);
            }
        }
        Ok(out)
    }

    fn much_depends(&self, s: &Shared) -> Result<Vec<Found>> {
        let mut said: BTreeMap<String, Time> = BTreeMap::new();
        for b in super::open_beliefs(s, s.now())? {
            let last = said.entry(b.about.to_string()).or_insert(b.valid_from);
            *last = (*last).max(b.valid_from);
        }
        let cutoff = quiet_before(s.now(), STALE_AFTER);
        let mut out = vec![];
        for (id, (signals, _)) in &self.standing {
            let open = signals.decisions + signals.promises + signals.forecasts;
            let count = signals.pointing + open;
            let said = said.get(id).copied();
            if count < RESTS || said.is_some_and(|t| day(t) > cutoff) {
                continue;
            }
            let none = if said.is_none() {
                " It has no statement."
            } else {
                ""
            };
            out.push(Found {
                kind: Kind::MuchDepends,
                ends: vec![id.clone()],
                name: None,
                count,
                why: format!("{count} links and open items rest on it.{none}"),
                said,
                records: vec![],
                local: false,
            });
        }
        Ok(out)
    }

    /// The subjects of each entity's records.
    pub(super) fn subjects(&self) -> BTreeMap<&str, BTreeSet<String>> {
        let mut out: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for (e, parties) in self.records.iter().zip(&self.parties) {
            let subject = super::detail::subject(e);
            if subject.is_empty() || self.source_of(e).is_some() {
                continue;
            }
            for (id, part) in parties {
                if part.exchange(e) {
                    out.entry(id).or_default().insert(subject.clone());
                }
            }
        }
        out
    }
}
