//! What in the records is worth a look (the Discover list of issues 170 and 187). Each lead is a
//! count over stored data, with the records behind it. No model is called, and nothing is
//! confirmed, linked or merged. World, the CLI and the agent tools list the same ones.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use advisor::delivery::meetings;
use advisor::situations::doing;
use anyhow::{Context, Result};
use intake::{Draft, Intake, Mode, things::holds};
use kernel::ledger::digest;
use kernel::nouns::{Event, Time, Value};
use kernel::schema::records::EVENT;
use serde::{Deserialize, Serialize};

use super::ask::Named;
use super::detail::{recent, subject, topic};
use super::join::Part;
use super::records::{Page, attached, files, is_copy, newest_first};
use super::{CAPS, Known, Model, day, quiet_before, rank, took_place, when};
use crate::Shared;
use crate::intake_routes::access;

/// Records that make a pair worth a look, and the different days that a subject comes back
/// on. A few answers to one mail are not a thing you work on.
const TOGETHER: usize = 3;
const RECURS: usize = 3;
/// Links and open items that rest on an entity, and the days its last statement may be old.
const RESTS: usize = 3;
const STALE_AFTER: i64 = 90;
/// Rows of one kind that World draws before "Show all".
const FIRST: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Two entities keep turning up on the same records, and you confirmed no link.
    MissingLink,
    /// A name, a subject or a file keeps turning up, and no entity has it.
    NotInWorld,
    /// Much rests on an entity you have said nothing about lately.
    MuchDepends,
    /// Two people write about the same thing, and nothing is between them.
    ShouldTalk,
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

/// The leads of one kind as World lists them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct List {
    pub total: usize,
    /// How many to draw before "Show all".
    pub first: usize,
    /// The most important [`CAPS`]`.results` of them.
    pub items: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// What opens its records, and what Ignore takes.
    pub id: String,
    #[serde(flatten)]
    pub lead: Lead,
}

/// The Discover list. A recurring name is a proposal World already has, so it is not here.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Discover {
    pub missing_link: List,
    pub not_in_world: List,
    pub much_depends: List,
    pub should_talk: List,
}

pub(super) struct Found<'a> {
    /// Holds no count: more of the same records do not bring back a lead you ignored.
    pub id: String,
    pub kind: Kind,
    pub ends: Vec<String>,
    pub name: Option<String>,
    pub count: usize,
    pub why: String,
    pub said: Option<Time>,
    /// Newest first.
    pub records: Vec<&'a Event>,
    /// A record behind it may not leave this machine.
    pub local: bool,
}

/// The newest records behind a lead, as an answer gives them.
pub(super) fn behind(mut records: Vec<&Event>) -> Vec<Behind> {
    records.sort_by(|a, b| newest_first(a, b));
    let row = |e: &Event| Behind {
        id: e.id.to_string(),
        at: when(e),
        kind: e.kind.to_string(),
        source: intake::sources(e).into_iter().next().unwrap_or_default(),
    };
    records.into_iter().take(CAPS.records).map(row).collect()
}

impl Found<'_> {
    pub(super) fn lead(self, named: impl Fn(&str) -> Named) -> Lead {
        Lead {
            lead: self.kind,
            entities: self.ends.iter().map(|id| named(id)).collect(),
            name: self.name,
            count: self.count,
            why: self.why,
            said: self.said,
            records: behind(self.records),
        }
    }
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

impl<'a> Model<'a> {
    /// Every lead you have not ignored, the most important first.
    pub(super) fn leads(&self, s: &Shared, i: &Intake<'_>) -> Result<Vec<Found<'a>>> {
        let own = self.lead_records(s)?;
        let proposals = i.current_counts()?.drafts;
        let mut out = self.counted(s, i, &own, &proposals)?;
        out.extend(self.recurring_names(s, proposals, &own)?);
        Ok(self.in_order(out))
    }

    /// The same leads by kind, without the names World proposes itself.
    pub fn discover(&self, s: &Shared, i: &Intake<'_>, proposals: &[Draft]) -> Result<Discover> {
        let mut kinds: [Vec<Found>; 4] = Default::default();
        for lead in self.in_order(self.counted(s, i, &self.lead_records(s)?, proposals)?) {
            kinds[lead.kind as usize].push(lead);
        }
        let named = |id: &str| {
            let p = &i.profiles[id];
            Named {
                id: id.to_owned(),
                name: p.name.clone(),
                kind: crate::intake_routes::kind_name(p.entity.kind.as_str()).to_owned(),
            }
        };
        let [missing_link, not_in_world, much_depends, should_talk] = kinds.map(|leads| List {
            total: leads.len(),
            first: FIRST,
            items: leads
                .into_iter()
                .take(CAPS.results)
                .map(|l| Row {
                    id: l.id.clone(),
                    lead: l.lead(named),
                })
                .collect(),
        });
        Ok(Discover {
            missing_link,
            not_in_world,
            much_depends,
            should_talk,
        })
    }

    pub fn is_lead(&self, s: &Shared, i: &Intake<'_>, id: &str) -> Result<bool> {
        Ok(self.leads(s, i)?.iter().any(|l| l.id == id))
    }

    /// The sources of every record behind a lead. World lists only the newest of them.
    pub(crate) fn lead_sources(
        &self,
        s: &Shared,
        i: &Intake<'_>,
        id: &str,
    ) -> Result<BTreeSet<String>> {
        let lead = self.leads(s, i)?.into_iter().find(|l| l.id == id);
        let lead = lead.context("This lead is no longer there")?;
        Ok(access::Stay::read(s)?.sources(&lead.records))
    }

    /// One page of the records behind a lead, a draft or a pending identifier, from 1.
    pub fn behind(&self, s: &Shared, i: &Intake<'_>, id: &str, page: usize) -> Result<Page> {
        let newest = |mut records: Vec<&'a Event>| {
            records.sort_by(|a, b| newest_first(a, b));
            records
        };
        let records = if let Some(lead) = self.leads(s, i)?.into_iter().find(|l| l.id == id) {
            lead.records
        } else if let Some(ids) = i.offered(self.records)?.behind(id) {
            let cited = self.records.iter();
            newest(cited.filter(|e| ids.contains(e.id.as_str())).collect())
        } else if let Some(sender) = self.wrote_once(s, i, id)? {
            sender.records
        } else {
            // Recount as at confirmation. A stale review ID must not show a different
            // account's records, even when the field and value are identical.
            let suggestion = i
                .identifier_suggestions(self.records, &i.identifier_targets()?)?
                .into_iter()
                .find(|item| item.id == id)
                .context("This lead is no longer there")?;
            newest(suggestion.records)
        };
        Page::of(&records, page, |e| {
            recent(i, e, &Part::Named, subject(e)).into_iter().next()
        })
    }

    /// A sender who wrote once, as World lists it.
    fn wrote_once(&self, s: &Shared, i: &Intake<'_>, id: &str) -> Result<Option<Found<'a>>> {
        let mut once = i.current_counts()?.once.senders;
        once.retain(|d| d.id == id);
        let found = self.recurring_names(s, once, &self.lead_records(s)?)?;
        Ok(found.into_iter().next())
    }

    /// Only original records count, and one sent again counts once. What a machine sent
    /// shows no tie between people, and no subject of yours.
    pub(super) fn lead_records(&self, s: &Shared) -> Result<Vec<usize>> {
        let automated = commitments::records::automated(s.db())?;
        Ok((0..self.records.len())
            .filter(|n| {
                let e = &self.records[*n];
                let off = e.kind.as_str() == EVENT && meetings::called_off(e);
                !self.is_reading(e) && !automated.is(e) && !self.again.contains(n) && !off
            })
            .collect())
    }

    fn in_order(&self, mut leads: Vec<Found<'a>>) -> Vec<Found<'a>> {
        let score = |id: &String| rank::score(&self.standing[id].0);
        let weight = |l: &Found| (l.ends.iter().map(score).max().unwrap_or(0), l.count);
        for lead in &mut leads {
            lead.records.sort_by(|a, b| newest_first(a, b));
        }
        leads.sort_by(|a, b| {
            weight(b)
                .cmp(&weight(a))
                .then_with(|| (&a.name, &a.ends).cmp(&(&b.name, &b.ends)))
        });
        leads
    }

    /// All but the recurring names. One you ignored is left out, and so is one that a draft
    /// of yours already covers, until you discard the draft. So is a subject or a file that
    /// has a recurring name, proposed now or ignored before: a name is offered once.
    fn counted(
        &self,
        s: &Shared,
        i: &Intake<'_>,
        own: &[usize],
        proposals: &[Draft],
    ) -> Result<Vec<Found<'a>>> {
        let drafts = i.drafts()?.into_iter().filter(|d| d.count == 0);
        let (links, things): (Vec<_>, Vec<_>) =
            drafts.map(|d| d.input).partition(|d| d.mode == Mode::Link);
        let root = |id: &String| i.merged.get(id).unwrap_or(id).clone();
        let links = links.iter().map(|d| (root(&d.from), root(&d.to))).collect();
        let things = things.iter().filter(|d| d.mode != Mode::Kind);
        let known = i.profiles.values().map(|p| &p.name);
        let offered = i.offered(self.records)?.things;
        let known = known.chain(things.map(|d| &d.name));
        let known = known.chain(offered.iter().map(|t| &t.name));
        let known = known.map(|name| name.trim().to_lowercase());
        let known: Vec<String> = known.filter(|name| !name.is_empty()).collect();
        let mut out = self.missing_links(own, &links);
        out.extend(self.not_in_world(s, own, &known)?);
        out.extend(self.much_depends(s, own)?);
        out.extend(self.should_talk(s, i, own));
        let mut covered = i.past_drafts()?;
        covered.extend(proposals.iter().map(|d| d.id.clone()));
        let named = |l: &Found| {
            l.name
                .as_ref()
                .is_some_and(|n| Intake::recurs_in(n, &covered))
        };
        out.retain(|l| !covered.contains(&l.id) && !named(l));
        Ok(out)
    }

    fn missing_links(&self, own: &[usize], drafted: &BTreeSet<(String, String)>) -> Vec<Found<'a>> {
        let mut pairs: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
        for n in own.iter().filter(|n| self.about.is_close(**n)) {
            // What a report lists was not on it, and the map says who works on that.
            let on = self.parties[*n].iter().filter(|(_, p)| **p != Part::Told);
            let ids: Vec<&str> = on.map(|(id, _)| *id).collect();
            for (at, a) in ids.iter().enumerate() {
                for b in &ids[at + 1..] {
                    pairs.entry((a, b)).or_default().push(*n);
                }
            }
        }
        let confirmed = self.map.links.iter();
        let confirmed = confirmed.filter(|l| l.known == Known::Confirmed);
        let linked = confirmed.map(|l| (&l.from, &l.to));
        for (a, b) in linked.chain(drafted.iter().map(|(a, b)| (a, b))) {
            pairs.remove(&(a.as_str(), b.as_str()));
            pairs.remove(&(b.as_str(), a.as_str()));
        }
        pairs
            .into_iter()
            .filter(|(_, shared)| shared.len() >= TOGETHER)
            .map(|((a, b), shared)| Found {
                id: digest(&("lead", Kind::MissingLink, a, b)),
                kind: Kind::MissingLink,
                ends: vec![a.to_owned(), b.to_owned()],
                name: None,
                count: shared.len(),
                why: format!("{}.", self.about.words_in(&shared)),
                said: None,
                records: shared.iter().map(|n| &self.records[*n]).collect(),
                local: false,
            })
            .collect()
    }

    /// The names World already offers to add.
    fn recurring_names(
        &self,
        s: &Shared,
        proposals: Vec<Draft>,
        own: &[usize],
    ) -> Result<Vec<Found<'a>>> {
        let stay = access::Stay::read(s)?;
        let mut named: HashMap<String, Vec<&'a Event>> = HashMap::new();
        for n in own {
            for name in names(&self.records[*n]) {
                named.entry(name).or_default().push(&self.records[*n]);
            }
        }
        let notices = self.notices();
        Ok(proposals
            .into_iter()
            .map(|draft| {
                let from = privacy::handle(&draft.input.from);
                let records = notices.get(&from).or_else(|| named.get(&from));
                let records = records.cloned().unwrap_or_default();
                Found {
                    id: draft.id,
                    kind: Kind::NotInWorld,
                    ends: vec![],
                    name: Some(draft.input.name),
                    count: draft.count,
                    why: format!("{}. Nothing in World has this name.", draft.input.sentence),
                    said: None,
                    local: records.is_empty() || stay.here(&records),
                    records,
                }
            })
            .collect())
    }

    /// The messages that name a thing World does not hold (#233), by its name: what an
    /// event read out of a notice stands on is the notice.
    fn notices(&self) -> HashMap<String, Vec<&'a Event>> {
        let key = |l: ingest::Line| (l.source, l.account_id, l.native_id);
        let mut named: HashMap<_, String> = HashMap::new();
        for e in self.records {
            if let Some(name) = e.fields.get(intake::named::NAMED).and_then(Value::as_text)
                && let Some(message) = ingest::message_line(e)
            {
                named.insert(key(message), privacy::handle(name));
            }
        }
        let mut out: HashMap<String, Vec<&'a Event>> = HashMap::new();
        for e in self.records.iter().filter(|e| e.kind.as_str() == "message") {
            if let Some(name) = ingest::first_line(e).and_then(|l| named.get(&key(l))) {
                out.entry(name.clone()).or_default().push(e);
            }
        }
        out
    }

    /// The subjects and files that recur. `known` are the names of what World has.
    fn not_in_world(&self, s: &Shared, own: &[usize], known: &[String]) -> Result<Vec<Found<'a>>> {
        #[derive(Default)]
        struct Term<'a> {
            name: String,
            file: bool,
            records: Vec<&'a Event>,
        }
        let (stay, now) = (access::Stay::read(s)?, s.now());
        // A file counts on the records it was sent with, and its copy is not one more.
        let sent = attached(self.records);
        let mut terms: BTreeMap<String, Term> = BTreeMap::new();
        for e in own.iter().map(|n| &self.records[*n]) {
            if is_copy(e, &sent) {
                continue;
            }
            let said = [(topic(e), false)].into_iter();
            // A file named like the subject is the same thing on the same record.
            let mut here: BTreeMap<String, (String, bool)> = BTreeMap::new();
            for (name, file) in said.chain(files(e).map(|name| (name, true))) {
                if !name.is_empty() {
                    let words = name.to_lowercase();
                    here.entry(words).or_insert((name, false)).1 |= file;
                }
            }
            for (words, (name, file)) in here {
                let term = terms.entry(words).or_default();
                if term.name.is_empty() {
                    term.name = name;
                }
                term.file |= file;
                term.records.push(e);
            }
        }
        let mut out = vec![];
        for (words, term) in terms {
            let has = |name: &String| holds(&words, name) || holds(name, &words);
            let n = term.records.len();
            let days = term
                .records
                .iter()
                .map(|e| took_place(e))
                .filter(|t| *t <= now);
            let days: BTreeSet<String> = days.map(day).collect();
            // A calendar's title alone says when people meet, and not what they work on. A
            // report is about the work it lists.
            let meetings = term.records.iter().all(|e| e.kind.as_str() == EVENT);
            let report = !term.file && doing::is_report(&term.name);
            if days.len() < RECURS || meetings || report || known.iter().any(has) {
                continue;
            }
            let what = if term.file {
                "A file in"
            } else {
                "The subject of"
            };
            out.push(Found {
                id: digest(&("lead", Kind::NotInWorld, &words)),
                kind: Kind::NotInWorld,
                ends: vec![],
                name: Some(term.name),
                count: n,
                why: format!("{what} {n} records. Nothing in World matches it."),
                said: None,
                local: stay.here(&term.records),
                records: term.records,
            });
        }
        Ok(out)
    }

    fn much_depends(&self, s: &Shared, own: &[usize]) -> Result<Vec<Found<'a>>> {
        let mut said: BTreeMap<String, Time> = BTreeMap::new();
        for b in super::open_beliefs(s, s.now())? {
            let last = said.entry(b.about.to_string()).or_insert(b.valid_from);
            *last = (*last).max(b.valid_from);
        }
        let cutoff = quiet_before(s.now(), STALE_AFTER);
        let mut out: BTreeMap<&str, Found> = BTreeMap::new();
        for (id, (signals, _)) in &self.standing {
            let open = signals.decisions + signals.promises + signals.forecasts;
            let count = signals.pointing + open;
            let said = said.get(id).copied();
            if count < RESTS || said.is_some_and(|t| day(t) > cutoff) {
                continue;
            }
            let none = if said.is_none() {
                " No statement added yet."
            } else {
                ""
            };
            let lead = Found {
                id: digest(&("lead", Kind::MuchDepends, id)),
                kind: Kind::MuchDepends,
                ends: vec![id.clone()],
                name: None,
                count,
                why: format!("{}{none}", rank::resting(signals).join(" ")),
                said,
                records: vec![],
                local: false,
            };
            out.insert(id, lead);
        }
        for n in own {
            for id in self.names(*n) {
                if let Some(lead) = out.get_mut(id) {
                    lead.records.push(&self.records[*n]);
                }
            }
        }
        Ok(out.into_values().collect())
    }

    fn should_talk(&self, s: &Shared, i: &Intake<'_>, own: &[usize]) -> Vec<Found<'a>> {
        let found = self.apart(s, i, own).into_iter().map(|pair| {
            let (a, b) = pair.ends;
            let records = pair.records.iter().map(|n| &self.records[*n]);
            let records: Vec<&Event> = records.collect();
            Found {
                id: digest(&("lead", Kind::ShouldTalk, a, b)),
                kind: Kind::ShouldTalk,
                ends: vec![a.to_owned(), b.to_owned()],
                name: None,
                count: records.len(),
                why: pair.why,
                said: None,
                local: false,
                records,
            }
        });
        found.collect()
    }

    /// The subjects of each entity's records.
    pub(super) fn subjects(&self) -> BTreeMap<&str, BTreeSet<String>> {
        let mut out: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for (e, parties) in self.records.iter().zip(&self.parties) {
            let title = topic(e);
            if title.is_empty() || self.is_reading(e) {
                continue;
            }
            for (id, part) in parties {
                if part.evidence(e) {
                    out.entry(id).or_default().insert(title.clone());
                }
            }
        }
        out
    }
}
