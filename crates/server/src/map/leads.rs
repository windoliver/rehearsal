//! What in the records is worth a look (the Discover list of issue 170). Each lead is a
//! count over stored data, with the records behind it. No model is called, and nothing is
//! confirmed, linked or merged.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::Result;
use intake::{Draft, Intake};
use kernel::ledger::digest;
use kernel::nouns::{BeliefState, Event};
use serde::{Deserialize, Serialize};

use super::ask::Named;
use super::{CAPS, Known, Model, day, quiet_before};
use crate::Shared;
use crate::intake_routes::{access, card};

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
    /// The newest records behind it.
    pub records: Vec<Behind>,
}

/// A record behind a lead. Its title stays on this machine.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Behind {
    pub id: String,
    pub at: String,
    /// The type of the record.
    pub kind: String,
    pub source: String,
    /// A title is text from a record. Only World receives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// The full evidence and review actions stay on this machine. The map query
/// returns just the Lead, with its usual cap on records and no record text.
#[derive(Serialize)]
pub(crate) struct Discovery {
    pub id: String,
    #[serde(flatten)]
    pub row: Lead,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    dependencies: Vec<String>,
    #[serde(skip)]
    pub local: bool,
    #[serde(skip)]
    pub sources: BTreeSet<String>,
}

pub(super) fn behind(records: Vec<&Event>) -> Vec<Behind> {
    evidence(records, false)
}

fn evidence(mut records: Vec<&Event>, local: bool) -> Vec<Behind> {
    records.sort_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
    if !local {
        records.truncate(CAPS.records);
    }
    records
        .into_iter()
        .map(|e| Behind {
            id: e.id.to_string(),
            at: day(e.at),
            kind: e.kind.to_string(),
            source: intake::sources(e).into_iter().next().unwrap_or_default(),
            title: local.then(|| {
                if e.kind.as_str() == advisor::situations::DESCRIBED_EVENT {
                    super::detail::excerpt(super::detail::text(e, "words"), 100)
                } else {
                    super::detail::subject(e)
                }
            }),
        })
        .collect()
}

impl Discovery {
    fn new(
        kind: Kind,
        ends: Vec<Named>,
        name: Option<String>,
        count: usize,
        why: String,
        records: Vec<&Event>,
    ) -> Self {
        // Changing a count, a label or the order of the records cannot undo Ignore.
        let ids: Vec<_> = ends.iter().map(|e| &e.id).collect();
        let key = name.as_deref().map(privacy::handle);
        let id = format!("discover-{}", digest(&(kind, ids, key)));
        Self {
            id,
            row: Lead {
                lead: kind,
                entities: ends,
                name,
                count,
                why,
                records: evidence(records, true),
            },
            dependencies: vec![],
            local: false,
            sources: BTreeSet::new(),
        }
    }

    pub(super) fn answer(self) -> Lead {
        let mut row = self.row;
        row.records.truncate(CAPS.records);
        for r in &mut row.records {
            r.title = None;
        }
        row
    }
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

    pub(crate) fn leads(
        &self,
        s: &Shared,
        i: &Intake<'_>,
        drafts: &[Draft],
    ) -> Result<Vec<Discovery>> {
        let own = self.lead_records(s)?;
        let nodes: HashMap<_, _> = self.map.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let by_id: HashMap<_, _> = own
            .iter()
            .map(|&n| {
                let e = &self.records[n];
                (e.id.as_str(), e)
            })
            .collect();
        let named = |id: &str| Named::from(nodes[id]);
        let mut out = self.missing_links(&own, named);
        out.extend(self.not_in_world(i, &own, drafts, &by_id));
        out.extend(self.much_depends(s, i, &own, named)?);
        let ignored = i.ignored_leads()?;
        out.retain(|l| !ignored.contains(&l.id, l.row.name.as_deref()));
        // An open item's source may have no direct mention of the entity.
        // Check every record before reducing the answer to its newest few.
        let stay = access::Stay::read(s)?;
        for l in &mut out {
            let records = l.row.records.iter().map(|r| by_id[r.id.as_str()]);
            l.sources = stay.sources(records);
            l.local = !l.row.records.is_empty() && stay.here(&l.sources);
        }
        let score = |l: &Lead| {
            l.entities
                .iter()
                .map(|e| nodes[e.id.as_str()].score)
                .max()
                .unwrap_or(0)
        };
        out.sort_by(|a, b| {
            let (a, b) = (&a.row, &b.row);
            (score(b), b.count)
                .cmp(&(score(a), a.count))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| {
                    a.entities
                        .iter()
                        .map(|e| &e.id)
                        .cmp(b.entities.iter().map(|e| &e.id))
                })
        });
        Ok(out)
    }

    fn missing_links(&self, own: &[usize], named: impl Fn(&str) -> Named) -> Vec<Discovery> {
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
            .map(|((a, b), shared)| {
                Discovery::new(
                    Kind::MissingLink,
                    vec![named(a), named(b)],
                    None,
                    shared.len(),
                    format!(
                        "On {} records together, with no confirmed link.",
                        shared.len()
                    ),
                    shared,
                )
            })
            .collect()
    }

    fn not_in_world(
        &self,
        i: &Intake<'_>,
        own: &[usize],
        drafts: &[Draft],
        by_id: &HashMap<&str, &Event>,
    ) -> Vec<Discovery> {
        let mut out = vec![];
        let mut add = |name: String, why: String, records: Vec<&Event>, draft: Option<&Draft>| {
            let mut found = Discovery::new(
                Kind::NotInWorld,
                vec![],
                Some(name),
                records.len(),
                why,
                records,
            );
            if let Some(d) = draft {
                found.id.clone_from(&d.id);
            }
            out.push(found);
        };
        // Use the exact records intake counted. A handle in an unrelated field
        // (or in a message body) is not another occurrence.
        let mut known: BTreeSet<_> = i
            .profiles
            .values()
            .flat_map(|p| p.entity.keys.values().chain([&p.name]))
            .map(|name| privacy::handle(name))
            .collect();
        for d in drafts {
            let records: Vec<_> = d
                .records
                .iter()
                .filter_map(|id| by_id.get(id.as_str()).copied())
                .collect();
            // Multiple turns of a speaker in a single transcript remain an intake
            // proposal, not a recurring name across records.
            if records.len() < 2 {
                continue;
            }
            known.insert(privacy::handle(&d.input.from));
            add(
                d.input.from.clone(),
                format!(
                    "A name in {} records. No entity has this name.",
                    records.len()
                ),
                records,
                Some(d),
            );
        }
        let mut subjects: BTreeMap<String, (String, Vec<&Event>)> = BTreeMap::new();
        for &n in own {
            let e = &self.records[n];
            let mut seen = BTreeSet::new();
            let names = std::iter::once(super::detail::subject(e)).chain(super::records::files(e));
            for name in names {
                let key = privacy::handle(&name);
                if key.is_empty() || known.contains(&key) || !seen.insert(key.clone()) {
                    continue;
                }
                subjects
                    .entry(key)
                    .or_insert_with(|| (name, vec![]))
                    .1
                    .push(e);
            }
        }
        for (subject, records) in subjects.into_values() {
            if records.len() >= RECURS {
                let why = format!(
                    "A subject or file in {} records. No entity matches it.",
                    records.len()
                );
                add(subject, why, records, None);
            }
        }
        out
    }

    fn much_depends(
        &self,
        s: &Shared,
        i: &Intake<'_>,
        own: &[usize],
        named: impl Fn(&str) -> Named,
    ) -> Result<Vec<Discovery>> {
        let now = s.now();
        let cutoff = quiet_before(now, STALE_AFTER);
        let memory = memory::Memory::open(s.db())?;
        let mut out = vec![];
        for (id, (signals, _)) in &self.standing {
            let open = signals.decisions + signals.promises + signals.forecasts;
            let count = signals.pointing + open;
            if count < RESTS {
                continue;
            }
            // The same dates as the card, including an edited estimate or a new
            // observation. Changing a link alone never refreshes a statement.
            let p = &i.profiles[id];
            let beliefs = memory.beliefs(&p.entity.id, now)?;
            let last = beliefs
                .iter()
                .filter(|b| b.belief.state != BeliefState::Closed)
                .map(|b| day(b.last_seen.unwrap_or(b.belief.valid_from)))
                .chain(card::stated_on(s, p)?.into_values())
                .max();
            if last.as_ref().is_some_and(|last| *last > cutoff) {
                continue;
            }
            let last = last.map_or("It has no statement.".to_owned(), |last| {
                format!("Its last statement was on {last}, at least {STALE_AFTER} days ago.")
            });
            let links: Vec<_> = self
                .map
                .links
                .iter()
                .filter(|l| l.known == Known::Confirmed && l.depends && l.to == *id)
                .collect();
            let ends: BTreeSet<_> = links.iter().map(|l| l.from.as_str()).collect();
            let items = self.open_records.get(id.as_str());
            let records = own
                .iter()
                .copied()
                .filter_map(|n| {
                    let e = &self.records[n];
                    let parties = &self.parties[n];
                    let shared = parties.contains_key(id.as_str())
                        && parties.keys().any(|k| ends.contains(k));
                    (shared || items.is_some_and(|ids| ids.contains(e.id.as_str()))).then_some(e)
                })
                .collect();
            let why = format!("{count} links and open items rest on it. {last}");
            let mut found = Discovery::new(
                Kind::MuchDepends,
                vec![named(id)],
                None,
                count,
                why,
                records,
            );
            found.dependencies = links
                .iter()
                .map(|l| {
                    format!(
                        "{} · {} · since {}",
                        named(&l.from).name,
                        l.label,
                        &l.since[..10]
                    )
                })
                .collect();
            for (n, one, many) in [
                (signals.decisions, "decision", "decisions"),
                (
                    signals.promises,
                    "request or promise",
                    "requests or promises",
                ),
                (signals.forecasts, "forecast", "forecasts"),
            ] {
                if n > 0 {
                    let what = if n == 1 { one } else { many };
                    found.dependencies.push(format!("{n} open {what}"));
                }
            }
            out.push(found);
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
