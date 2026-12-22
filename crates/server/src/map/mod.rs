//! The map: one model of every entity, what links them and the groups they fall in,
//! whatever pack they come from (issue 172). World draws it, and the card takes its part
//! of it. Every count, cap, order, state and score on the map is worked out here.
//!
//! It is a projection. Each read works it out again from the stores on this machine, so
//! an edit, a merge, its undoing and a deletion all show at once, and nothing is kept.
//!
//! Its written shape is `web/src/view/map.ts` and the JSON Schemas made from it.

pub mod ask;
mod attached;
mod common;
pub(crate) mod detail;
pub(crate) mod filter;
mod join;
mod leads;
mod levels;
pub mod rank;
mod records;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use advisor::situations::Situation;
use anyhow::Result;
use commitments::{Commitments, Item, Party};
use filter::Filter;
use intake::packs::map::Tuning;
use intake::{Intake, Mode};
use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::Forecast;
use kernel::nouns::{Belief, BeliefState, Event, EventId, RelationTypeId, Span, Time, Value};
use kernel::schema::Grounding;
use kernel::schema::records::{EVENT, TRANSACTION, is_record_type};
use scoring::ledger::{Ledger, is_live};
use serde::{Deserialize, Serialize};

pub use attached::{Attached, Wanted};
use common::Both;
pub use common::Common;
pub use detail::{Attribute, Details, Entity, Happened, Linked, Observation, Recent, Topic};
pub(crate) use detail::{excerpt, topic};
use join::{Join, Part, Parties};
pub use levels::{Subject, Subjects};
pub use records::{Page, Place, PlaceList, Places};

use crate::Shared;
use crate::intake_routes::{access, card, kind_name};

/// Goes up when a name or a meaning below changes. Readers check it.
pub const VERSION: u32 = 8;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Map {
    pub version: u32,
    /// The groups in words, for a screen reader.
    pub description: String,
    /// Prefer an active entity, then the last exchange, then the newest record.
    /// If all are quiet this gives the starting point when they are shown.
    pub start: Option<String>,
    pub caps: Caps,
    /// How the score works, in words.
    pub importance: rank::Importance,
    /// Each kind with an entity, or the group a pack puts it in. The one that had an entity
    /// first comes first, so a new group takes the next place.
    pub groups: Vec<Group>,
    /// Every entity, by its id.
    pub nodes: Vec<Node>,
    /// Every confirmed link, then every assumed one, then `caps.pairs` pairs seen in
    /// records: those with the most records together, then those with the most in common.
    pub links: Vec<Link>,
    /// The kinds of link there are, for a filter to name.
    pub relations: BTreeSet<String>,
    /// Links the filters in the address leave undrawn, in `links` or not.
    pub hidden: usize,
    /// The other pairs seen in records: those with fewer, and those only on records that
    /// name more than `caps.crowd` entities. Each entity still lists its own.
    pub unlisted: usize,
    /// Those you exchange messages with, most messages first.
    pub contacts: Vec<String>,
}

/// How many of each thing a reader shows before it says how many more there are.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Caps {
    /// Matches of a search.
    pub results: usize,
    /// Contacts around you.
    pub contacts: usize,
    /// Links drawn at one entity.
    pub links: usize,
    /// Entities listed as seen with it.
    pub shared: usize,
    /// Statements about one entity, before the whole list.
    pub statements: usize,
    /// Threads, files or links its records name.
    pub places: usize,
    /// Rows on a page of anything attached to it.
    pub page: usize,
    /// Its newest records.
    pub records: usize,
    /// Its most used subjects.
    pub topics: usize,
    /// Entities drawn in a group before "show all".
    pub group: usize,
    /// Entities of other groups drawn at its edge.
    pub outside: usize,
    /// What is drawn around an expanded entity, of each type.
    pub attached: usize,
    /// The most entities on one record, or with one thing in common, that links each pair
    /// of them.
    pub crowd: usize,
    /// Pairs seen in records in `links`. A busy world has tens of thousands, and each read
    /// of the map would carry them all.
    pub pairs: usize,
}

pub const CAPS: Caps = Caps {
    results: 25,
    contacts: 8,
    links: 2,
    shared: 6,
    statements: 5,
    places: 5,
    page: 20,
    records: 4,
    topics: 4,
    group: 24,
    outside: 8,
    attached: 3,
    crowd: 12,
    pairs: 500,
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    /// The kind, such as `pack/kind`, or the name a pack gives the group in its `map.yaml`.
    pub id: String,
    pub name: String,
    pub about: String,
    /// The kinds inside, as a filter names them.
    pub kinds: BTreeSet<String>,
    pub entities: usize,
    pub active: usize,
    pub quiet: usize,
    /// Its entities by place. The first `caps.group` places are for the active ones that
    /// matter most. A new entity takes the next place, or that of the one it replaces there.
    pub inside: Vec<String>,
    /// The entities of other groups with a link into this one, placed the same way.
    pub outside: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// A record in the last [`rank::QUIET_AFTER`] days, or something open.
    Active,
    Quiet,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    /// The names of what was merged into it. A search finds it by these too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// The kind without its pack's prefix, as the address of a card has it.
    pub kind: String,
    /// The id of its group.
    pub group: String,
    /// A forecast about it has a score, or a rule gives its values exactly.
    pub scored: bool,
    /// It stays on this machine: the rule the card applies before an agent reads it.
    pub local: bool,
    pub state: State,
    /// From 0 to 100, by [`rank::score`].
    pub score: u8,
    /// Its place among them all by [`most_important`], from 1.
    pub place: usize,
    pub totals: Totals,
    /// When its last record as of the app's clock happened ([`when`]). Empty if it has none yet.
    pub last: String,
    /// When you last exchanged something with it, or others did. Left out if nobody has.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub exchanged: String,
    pub sources: BTreeSet<String>,
    /// When its quiet counts from: its last record or, with none yet, when you added it or
    /// last changed it. A quiet entity is quiet since then.
    pub since: String,
    /// Something open names it: a decision, request, promise or forecast, or the record
    /// that raised one.
    #[serde(skip)]
    pub open: bool,
    /// The part of the open total you owe.
    /// Both ways reads it without adding a field to every map response.
    #[serde(skip)]
    you_owe: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Totals {
    /// Records that name it. What the app reads off a record is not another one.
    pub records: usize,
    /// Messages from you to it alone, and from it.
    pub sent: usize,
    pub received: usize,
    /// Calendar events.
    pub meetings: usize,
    /// Turns it speaks in transcripts.
    pub turns: usize,
    pub links: usize,
    /// Statements on its card: what memory holds about it and has not closed, what you
    /// stated, and what its kind models.
    pub statements: usize,
    /// Open decisions about it.
    pub decisions: usize,
    /// Open requests and promises between you and it.
    pub promises: usize,
    /// Open forecasts about it.
    pub forecasts: usize,
}

/// How a link is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Known {
    /// You confirmed it. Only these reach a simulation, a score or a path.
    Confirmed,
    /// Both ends are on the same records, or their records hold the same thing. Nothing
    /// more is claimed.
    Observed,
    /// A draft you have neither confirmed nor ignored.
    Assumed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Link {
    pub from: String,
    pub to: String,
    pub kind: String,
    /// The link in words.
    pub label: String,
    /// What a link of this kind means.
    pub about: String,
    pub known: Known,
    /// `up` or `down`, where you said which.
    pub direction: Option<String>,
    /// `weak`, `medium` or `strong`, where you said which.
    pub strength: Option<String>,
    /// When it began: the time you gave, the first record with both, the day both were first
    /// on what they have in common, or when you drafted it.
    pub since: String,
    /// Records that name both ends.
    pub records: usize,
    /// What other records of the two both hold. With no record that names both, this is
    /// what links them.
    pub common: Option<Common>,
    /// What the records behind it are in, by name: the subject or the chat of the newest
    /// that names both ends or, with none, what the two have in common.
    pub on: Option<String>,
    /// The filters in the address keep it. Without any, every link is drawn.
    pub drawn: bool,
    /// Which end counts toward rank. The stored arrow stays the same.
    #[serde(skip)]
    credit: Credit,
    /// The relation type of a link a pack declares and the store holds. A run reads only
    /// these, and only where a behaviour reads its type.
    #[serde(skip)]
    pub relation_type: Option<RelationTypeId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Credit {
    /// A dependency contributes to both entities, with its direction preserved.
    Dependency,
    /// Support and challenge both count toward the claim that cites the evidence.
    Evidence,
    /// Observed pairs and relations excluded by the pack.
    None,
}

impl Credit {
    fn for_label(label: &str) -> Self {
        let label = label.trim();
        if label.eq_ignore_ascii_case("Supported by") || label.eq_ignore_ascii_case("Challenged by")
        {
            Self::Evidence
        } else {
            Self::Dependency
        }
    }
}

/// What the records say of one entity.
#[derive(Default)]
struct Tally {
    totals: Totals,
    you_owe: usize,
    recent: usize,
    last: String,
    /// When the last record in which it and you, or others, speak or meet happened.
    exchanged: String,
    sources: BTreeSet<String>,
    /// On the record that raised an open decision or opened an open forecast.
    named: bool,
}

/// What the records say of two entities named together.
#[derive(Clone, Copy)]
struct Pair {
    records: usize,
    since: Time,
    /// Where the newest of them is in the model's records.
    newest: usize,
    /// On a record small enough to link each pair on it.
    listed: bool,
}

/// The model, and the index it was made from, which [`Model::entity`] reads again.
pub struct Model<'a> {
    pub map: Map,
    /// Entities with a score on the ledger.
    pub scored: BTreeSet<String>,
    records: &'a [Event],
    parties: Vec<Parties<'a, 'a>>,
    /// Where each record is in `records`.
    ids: HashMap<&'a str, usize>,
    pairs: BTreeMap<(&'a str, &'a str), Pair>,
    /// What else the records of two entities both hold.
    common: BTreeMap<(&'a str, &'a str), Both>,
    /// The pairs seen in records that the map counts and does not list.
    unlisted: Vec<(&'a str, &'a str)>,
    /// What the packs say about the map.
    tuning: Tuning,
    /// Which links are drawn.
    filter: Filter,
    /// What each score counts, and its place among them all, from 1.
    standing: BTreeMap<String, (rank::Signals, usize)>,
}

/// An open decision still waits for an answer, has not been put aside and has time left.
pub(crate) fn waiting(s: &Situation, now: Time) -> bool {
    s.state.pending() && s.state != advisor::situations::State::Dismissed && s.deadline >= now
}

/// The kinds of link seen only in records: some name both ends, or none does and the
/// records of each hold the same thing.
const SEEN: &str = "Seen together";
const IN_COMMON: &str = "In common";
const SEEN_ABOUT: &str = "Both are named on the same records. Nothing more is claimed.";
const IN_COMMON_ABOUT: &str =
    "Records of each hold the same thing, and none names both. Nothing more is claimed.";

pub(crate) fn seen_together(records: usize) -> String {
    let s = if records == 1 { "" } else { "s" };
    format!("{records} shared record{s}")
}

impl Link {
    /// A link known this way, with the rest to fill in.
    fn blank(known: Known) -> Link {
        Link {
            from: String::new(),
            to: String::new(),
            kind: String::new(),
            label: String::new(),
            about: String::new(),
            known,
            direction: None,
            strength: None,
            since: String::new(),
            records: 0,
            common: None,
            on: None,
            drawn: true,
            credit: Credit::None,
            relation_type: None,
        }
    }
}

/// A link with the direction and the strength you gave it.
fn pushes(i: &Intake, known: Known, l: &intake::Link) -> Link {
    let to = i.profiles.get(&l.to).map_or(&*l.to, |p| &*p.name);
    Link {
        kind: l.label.clone(),
        label: format!("{} · {} {}", l.label, l.direction, l.strength),
        about: format!("Pushes {to} {}. Strength: {}.", l.direction, l.strength),
        direction: Some(l.direction.clone()),
        strength: Some(l.strength.clone()),
        since: l.since.to_string(),
        credit: Credit::for_label(&l.label),
        ..Link::blank(known)
    }
}

fn day(t: Time) -> String {
    t.to_string()[..10].to_owned()
}

/// When a record happened, for a reader to write in their own zone. One that says only its
/// day gives that day, which no zone moves: an all-day meeting, a payment, and an event of a
/// pack's own kind dated at midnight UTC, as a file with no time of day is read.
fn when(e: &Event) -> String {
    match e.kind.as_str() {
        EVENT if e.fields.get("all_day") == Some(&Value::Bool(true)) => day(e.at),
        TRANSACTION => {
            let date = detail::text(e, "date");
            let dated = Time::parse(&format!("{date}T00:00:00Z")).is_ok();
            if dated { date.to_owned() } else { day(e.at) }
        }
        _ if !is_record_type(&e.kind) && e.at.0.rem_euclid(86_400) == 0 => day(e.at),
        _ => e.at.to_string(),
    }
}

/// The day of a time [`when`] wrote, in UTC.
fn on(at: &str) -> &str {
    at.get(..10).unwrap_or(at)
}

/// An entity whose last record is on this day or before it has had nothing for `days`.
fn quiet_before(now: Time, days: i64) -> String {
    day(now.plus(Span(-days * 86_400)))
}

/// Nothing open names it, and nothing has come since the cutoff.
fn is_quiet(open: bool, since: &str, cutoff: &str) -> bool {
    !open && on(since) <= cutoff
}

/// The order of every list of entities: by score, then the day of the newest record, then
/// the id.
fn most_important(a: &Node, b: &Node) -> std::cmp::Ordering {
    (b.score, on(&b.last))
        .cmp(&(a.score, on(&a.last)))
        .then_with(|| a.id.cmp(&b.id))
}

/// The last part of a pack's name, in words: `pack/fed_by` is "fed by".
fn plain(id: &str) -> String {
    kind_name(id).replace('_', " ")
}

/// When you added an entity.
struct Added {
    /// Its place among them all. Nothing you do later changes it.
    place: i64,
    /// When you added it, or last changed its keys or what you stated of it.
    changed: Time,
}

fn added(s: &Shared) -> Result<HashMap<String, Added>> {
    Ok(s.db().read_sql(|c| {
        c.prepare("SELECT id, seq, recorded_at FROM entities WHERE erased=0")?
            .query_map([], |r| {
                let added = Added {
                    place: r.get(1)?,
                    changed: Time(r.get(2)?),
                };
                Ok((r.get(0)?, added))
            })?
            .collect()
    })?)
}

pub fn read<'a>(s: &Shared, i: &'a Intake<'_>, records: &'a [Event]) -> Result<Model<'a>> {
    let now = s.now();
    let join = Join::new(i);
    let mut model = Model {
        map: Map {
            version: VERSION,
            description: String::new(),
            start: None,
            caps: CAPS,
            importance: rank::importance(),
            groups: vec![],
            nodes: vec![],
            links: vec![],
            relations: BTreeSet::new(),
            hidden: 0,
            unlisted: 0,
            contacts: vec![],
        },
        scored: scored(s)?,
        records,
        parties: records.iter().map(|e| join.parties(e)).collect(),
        ids: records
            .iter()
            .enumerate()
            .map(|(n, e)| (e.id.as_str(), n))
            .collect(),
        pairs: BTreeMap::new(),
        common: BTreeMap::new(),
        unlisted: vec![],
        tuning: Tuning::read(s.root(), &i.schema)?,
        filter: Filter::default(),
        standing: BTreeMap::new(),
    };
    model.fold_readings();
    let mut tallies = model.tally(now);
    model.common = model.in_common(i, &model.lead_records(s)?);
    model.confirmed(s, i, &join, now)?;
    model.assumed(i, &join)?;
    model.observed();
    for l in &model.map.links {
        for end in [&l.from, &l.to] {
            if let Some(id) = join.entity(end) {
                tallies.entry(id).or_default().totals.links += 1;
            }
        }
    }
    model.map.unlisted = model.unlisted.len();
    model.map.relations = model.map.links.iter().map(|l| l.kind.clone()).collect();
    for (a, b) in &model.unlisted {
        model.map.relations.insert(model.shown(a, b).0.into());
    }
    for (a, b) in &model.unlisted {
        for id in [a, b] {
            tallies.entry(id).or_default().totals.links += 1;
        }
    }
    count_statements(s, i, &mut tallies, now)?;
    count_open(s, i, &join, &model, &mut tallies, now)?;
    let kept = access::Kept::read(s, i, records, |n| model.names(n).collect())?;
    model.nodes(i, tallies, &added(s)?, &kept, now);
    Ok(model)
}

/// The subjects with a score on the ledger, outside backtests.
fn scored(s: &Shared) -> Result<BTreeSet<String>> {
    Ok(s.db().read_sql(|c| {
        c.prepare(
            "SELECT DISTINCT f.subject FROM forecasts f JOIN scores s ON f.id=s.forecast
             WHERE f.erased=0 AND f.origin!='backtest' AND f.subject IS NOT NULL",
        )?
        .query_map([], |r| r.get(0))?
        .collect()
    })?)
}

impl<'a> Model<'a> {
    /// The record an event was read off, if the log still holds it.
    fn source_of(&self, e: &'a Event) -> Option<&'a str> {
        join::read_off(e).and_then(|id| Some(*self.ids.get_key_value(id)?.0))
    }

    /// Whether the app made this event itself, off a record the log holds or off the clock.
    /// It is no record of its own.
    fn is_reading(&self, e: &'a Event) -> bool {
        self.source_of(e).is_some() || join::by_the_app(e)
    }

    /// A reading names whom its record is about. Give the record those names.
    fn fold_readings(&mut self) {
        let mut read: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for (n, e) in self.records.iter().enumerate() {
            if let Some(record) = self.source_of(e) {
                let named = self.parties[n].keys().copied();
                read.entry(record).or_default().extend(named);
            }
        }
        for (n, e) in self.records.iter().enumerate() {
            for id in read.get(e.id.as_str()).into_iter().flatten() {
                self.parties[n].entry(id).or_insert(Part::Named);
            }
        }
    }

    /// Everyone on the record with this id, if the log holds it.
    fn on_record(&self, id: Option<&EventId>) -> impl Iterator<Item = &'a str> + '_ {
        let n = id.and_then(|id| self.ids.get(id.as_str()).copied());
        n.into_iter().flat_map(|n| self.names(n))
    }

    /// Every entity on record `n`.
    fn names(&self, n: usize) -> impl Iterator<Item = &'a str> + '_ {
        self.parties[n].keys().copied()
    }

    fn tally(&mut self, now: Time) -> BTreeMap<&'a str, Tally> {
        let mut tallies: BTreeMap<&str, Tally> = BTreeMap::new();
        let lately = now.plus(Span(-rank::RECENT * 86_400));
        for (row, (e, parties)) in self.records.iter().zip(&self.parties).enumerate() {
            if parties.is_empty() || self.is_reading(e) {
                continue;
            }
            let (at, sources) = (when(e), intake::sources(e));
            for (id, part) in parties {
                let t = tallies.entry(id).or_default();
                t.totals.records += 1;
                match part {
                    Part::Sent => t.totals.sent += 1,
                    Part::Received => t.totals.received += 1,
                    Part::Invited => t.totals.meetings += 1,
                    Part::Spoke(turns) => t.totals.turns += turns.len(),
                    Part::Subject | Part::Named => {}
                }
                t.recent += usize::from(e.at > lately && e.at <= now);
                // A future event stays on file but does not count as past activity.
                if e.at <= now && at > t.last {
                    t.last.clone_from(&at);
                }
                if e.at <= now && !matches!(part, Part::Subject | Part::Named) && at > t.exchanged {
                    t.exchanged.clone_from(&at);
                }
                t.sources.extend(sources.iter().cloned());
            }
            let listed = parties.len() <= CAPS.crowd;
            let ids: Vec<&str> = parties.keys().copied().collect();
            for (n, a) in ids.iter().enumerate() {
                for b in &ids[n + 1..] {
                    let pair = self.pairs.entry((a, b)).or_insert(Pair {
                        records: 0,
                        since: e.at,
                        newest: row,
                        listed,
                    });
                    pair.records += 1;
                    pair.since = pair.since.min(e.at);
                    if e.at >= self.records[pair.newest].at {
                        pair.newest = row;
                    }
                    pair.listed |= listed;
                }
            }
        }
        tallies
    }

    fn together(&self, a: &str, b: &str) -> Option<Pair> {
        let ends = if a < b { (a, b) } else { (b, a) };
        self.pairs.get(&ends).copied()
    }

    fn both<'s>(&'s self, a: &'s str, b: &'s str) -> Option<&'s Both> {
        self.common.get(&if a < b { (a, b) } else { (b, a) })
    }

    /// What two entities have in common, for a link between them.
    fn common(&self, a: &str, b: &str) -> Option<Common> {
        let together = self.together(a, b).is_some();
        Some(self.both(a, b)?.common(together))
    }

    /// What the records behind a link between two entities are in, by name.
    fn on(&self, a: &str, b: &str) -> Option<String> {
        let name = match self.together(a, b) {
            Some(pair) => detail::setting(&self.records[pair.newest]),
            None => self.both(a, b)?.on.clone(),
        };
        Some(name).filter(|name| !name.is_empty())
    }

    /// A link you stated: what it says, between the entities its ends are now. A merged
    /// entity's links are those of the one it was merged into, as the simulator plays them.
    fn stated(&self, join: &Join, from: &str, to: &str, link: Link) -> Option<Link> {
        let (from, to) = (join.entity(from)?, join.entity(to)?);
        (from != to).then(|| Link {
            from: from.to_owned(),
            to: to.to_owned(),
            records: self.together(from, to).map_or(0, |p| p.records),
            common: self.common(from, to),
            on: self.on(from, to),
            ..link
        })
    }

    /// The links you confirmed.
    fn confirmed(&mut self, s: &Shared, i: &Intake, join: &Join, now: Time) -> Result<()> {
        let mut links = vec![];
        for (from, p) in &i.profiles {
            for l in &p.links {
                let link = pushes(i, Known::Confirmed, l);
                links.extend(self.stated(join, from, &l.to, link));
            }
        }
        for r in s.db().relations()?.iter().filter(|r| r.holds_at(now)) {
            let Some(def) = i.schema.relation_types.get(&r.kind) else {
                continue;
            };
            let kind = plain(r.kind.as_str());
            let link = Link {
                label: if def.about.is_empty() {
                    kind.clone()
                } else {
                    def.about.clone()
                },
                kind,
                about: def.about.clone(),
                since: r.since.to_string(),
                credit: if self.tuning.depends(&r.kind) {
                    Credit::Dependency
                } else {
                    Credit::None
                },
                relation_type: Some(r.kind.clone()),
                ..Link::blank(Known::Confirmed)
            };
            links.extend(self.stated(join, r.from.as_str(), r.to.as_str(), link));
        }
        self.map.links = links;
        Ok(())
    }

    /// The links you, or an agent for you, drafted and you have not decided on. Confirming
    /// one makes it a confirmed link, and ignoring it takes it off the map.
    fn assumed(&mut self, i: &Intake, join: &Join) -> Result<()> {
        let mut links = vec![];
        for (draft, at) in i.drafted()? {
            let input = draft.input;
            let (Mode::Link, [direction, strength]) = (input.mode, &input.answers[..]) else {
                continue;
            };
            let l = intake::Link {
                to: input.to,
                label: input.name,
                direction: direction.clone(),
                strength: strength.clone(),
                since: at,
            };
            let link = pushes(i, Known::Assumed, &l);
            links.extend(self.stated(join, &input.from, &l.to, link));
        }
        self.map.links.extend(links);
        Ok(())
    }

    /// What kind of link the records show between two entities, and what it means.
    fn shown(&self, a: &str, b: &str) -> (&'static str, &'static str) {
        match self.together(a, b) {
            Some(_) => (SEEN, SEEN_ABOUT),
            None => (IN_COMMON, IN_COMMON_ABOUT),
        }
    }

    /// The link between two entities that the records show and you did not confirm.
    fn seen(&self, a: &str, b: &str) -> Link {
        let (kind, about) = self.shown(a, b);
        let (together, common) = (self.together(a, b), self.common(a, b));
        let words = common.as_ref().map(|c| c.label.clone());
        let since = together
            .map(|p| p.since)
            .or(self.both(a, b).map(|b| b.since));
        Link {
            from: a.to_owned(),
            to: b.to_owned(),
            kind: kind.into(),
            label: match (together, words) {
                (Some(p), Some(words)) => format!("{} · {words}", seen_together(p.records)),
                (Some(p), None) => seen_together(p.records),
                (None, words) => detail::sentence(&words.unwrap_or_default()),
            },
            about: about.into(),
            since: since.map(|t| t.to_string()).unwrap_or_default(),
            records: together.map_or(0, |p| p.records),
            common,
            on: self.on(a, b),
            drawn: self.filter.keeps([a, b], Known::Observed, kind, None),
            ..Link::blank(Known::Observed)
        }
    }

    /// The pairs on the same records, then those whose records hold the same thing. A
    /// confirmed link between the two counts those records itself, and a pair on the same
    /// records says what else it has in common, so the pair is there once. A draft does not:
    /// what the records show stays there without it.
    fn observed(&mut self) {
        let joined: HashSet<(&str, &str)> = self
            .map
            .links
            .iter()
            .filter(|l| l.known == Known::Confirmed)
            .flat_map(|l| {
                let (a, b) = (l.from.as_str(), l.to.as_str());
                [(a, b), (b, a)]
            })
            .collect();
        let alone = self
            .pairs
            .iter()
            .filter(|(ends, _)| !joined.contains(*ends));
        let (mut listed, rest): (Vec<_>, Vec<_>) = alone.partition(|(_, p)| p.listed);
        listed.sort_by_key(|(_, p)| std::cmp::Reverse(p.records));
        let mut common: Vec<_> = self
            .common
            .iter()
            .filter(|(ends, _)| !joined.contains(*ends) && !self.pairs.contains_key(*ends))
            .collect();
        common.sort_by_key(|(_, both)| std::cmp::Reverse(both.records.len()));
        let listed = listed.into_iter().map(|(ends, _)| *ends);
        let mut listed: Vec<_> = listed
            .chain(common.iter().map(|(ends, _)| **ends))
            .collect();
        let mut unlisted: Vec<_> = rest.into_iter().map(|(ends, _)| *ends).collect();
        unlisted.extend(listed.split_off(listed.len().min(CAPS.pairs)));
        let seen: Vec<Link> = listed.iter().map(|(a, b)| self.seen(a, b)).collect();
        self.unlisted = unlisted;
        self.map.links.extend(seen);
    }

    fn nodes(
        &mut self,
        i: &Intake,
        mut tallies: BTreeMap<&str, Tally>,
        added: &HashMap<String, Added>,
        kept: &access::Kept,
        now: Time,
    ) {
        let mut signals: BTreeMap<&str, rank::Signals> = BTreeMap::new();
        for (id, t) in &tallies {
            let s = signals.entry(id).or_default();
            s.decisions = t.totals.decisions;
            s.promises = t.totals.promises;
            s.forecasts = t.totals.forecasts;
            s.records = t.recent;
        }
        let mut pointers = vec![];
        let confirmed = |l: &&Link| l.known == Known::Confirmed;
        for l in self.map.links.iter().filter(confirmed) {
            let weight = rank::weight(l.strength.as_deref());
            match l.credit {
                Credit::Dependency => {
                    let s = signals.entry(&l.to).or_default();
                    s.pointing += 1;
                    s.links += weight;
                    pointers.push(rank::Pointer {
                        from: &l.from,
                        to: &l.to,
                        weight,
                    });
                    // Both endpoints get attention, but only the target bears the dependency.
                    if l.from != l.to {
                        let source = signals.entry(&l.from).or_default();
                        source.outgoing += 1;
                        source.links += weight;
                    }
                }
                Credit::Evidence => {
                    let s = signals.entry(&l.from).or_default();
                    s.evidence += 1;
                    s.links += weight;
                }
                Credit::None => {}
            }
        }
        rank::pass_on(&mut signals, &pointers);
        let cutoff = quiet_before(now, rank::QUIET_AFTER);
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        let mut standing = BTreeMap::new();
        let mut nodes = vec![];
        let mut start = None;
        let entities = i
            .profiles
            .iter()
            .filter(|(id, _)| !i.merged.contains_key(*id));
        for (id, p) in entities {
            let t = tallies.remove(id.as_str()).unwrap_or_default();
            let id_of_kind = p.entity.kind.as_str();
            let kind = kind_name(id_of_kind).to_owned();
            let tuned = self.tuning.group(&p.entity.kind);
            let group = tuned.unwrap_or(id_of_kind).to_owned();
            let open = t.named || t.totals.decisions + t.totals.promises + t.totals.forecasts > 0;
            // With no record yet, count from the day you added it, so what you just added
            // is on the map.
            let since = if t.last.is_empty() {
                let changed = added.get(id).map(|a| a.changed.to_string());
                changed.unwrap_or_default()
            } else {
                t.last.clone()
            };
            let state = if is_quiet(open, &since, &cutoff) {
                State::Quiet
            } else {
                State::Active
            };
            let g = groups.entry(group.clone()).or_insert_with(|| Group {
                id: group.clone(),
                name: tuned.unwrap_or(&kind).to_owned(),
                about: String::new(),
                kinds: BTreeSet::new(),
                entities: 0,
                active: 0,
                quiet: 0,
                inside: vec![],
                outside: vec![],
            });
            if g.kinds.insert(kind.clone())
                && let Some(def) = i.schema.kinds.get(&p.entity.kind)
                && !def.about.is_empty()
            {
                let more = if g.about.is_empty() { "" } else { " · " };
                g.about.push_str(&format!("{more}{}", def.about));
            }
            g.entities += 1;
            match state {
                State::Active => g.active += 1,
                State::Quiet => g.quiet += 1,
            }
            // The first by id among those with the newest day.
            let newest = (
                state == State::Active,
                on(&t.exchanged).to_owned(),
                on(&t.last).to_owned(),
            );
            if start.as_ref().is_none_or(|(day, _)| newest > *day) {
                start = Some((newest, id.clone()));
            }
            let signals = signals.remove(id.as_str()).unwrap_or_default();
            nodes.push(Node {
                id: id.clone(),
                name: p.name.clone(),
                also: i
                    .merged
                    .iter()
                    .filter(|(_, into)| *into == id)
                    .filter_map(|(from, _)| Some(i.profiles.get(from)?.name.clone()))
                    .collect(),
                kind,
                group,
                scored: self.scored.contains(id)
                    || i.schema
                        .behaviours_of(&p.entity.kind)
                        .any(|b| b.grounding == Grounding::Rule),
                local: kept.here([id.as_str()], &[]),
                state,
                score: rank::score(&signals),
                place: 0,
                totals: t.totals,
                last: t.last,
                sources: t.sources,
                since,
                open,
                you_owe: t.you_owe,
                exchanged: t.exchanged,
            });
            standing.insert(id.clone(), (signals, 0));
        }
        let mut ranked: Vec<&mut Node> = nodes.iter_mut().collect();
        ranked.sort_by(|a, b| most_important(a, b));
        for (n, node) in ranked.into_iter().enumerate() {
            node.place = n + 1;
            if let Some((_, place)) = standing.get_mut(&node.id) {
                *place = n + 1;
            }
        }
        self.standing = standing;
        self.map.start = start.map(|(_, id)| id);
        let messages = |n: &&Node| n.totals.sent + n.totals.received;
        let mut contacts: Vec<&Node> = nodes.iter().filter(|n| messages(n) > 0).collect();
        contacts.sort_by_key(|n| std::cmp::Reverse(messages(n)));
        self.map.contacts = contacts.iter().map(|n| n.id.clone()).collect();
        let mut by_age: Vec<&Node> = nodes.iter().collect();
        by_age.sort_by_key(|n| added.get(&n.id).map(|a| a.place));
        let mut groups: Vec<Group> = groups.into_values().collect();
        self.place(&mut groups, &by_age);
        self.map.description = levels::words(&groups);
        self.map.groups = groups;
        self.map.nodes = nodes;
    }
}

/// The latest version of every belief memory has not closed, about any entity.
fn open_beliefs(s: &Shared, now: Time) -> Result<Vec<Belief>> {
    let mut latest: HashMap<String, Belief> = HashMap::new();
    for row in s.db().read(LogId::Beliefs, &Cut { recorded_at: now })?.rows {
        if let Row::Belief(b) = row
            && latest
                .get(b.id.as_str())
                .is_none_or(|have| have.version < b.version)
        {
            latest.insert(b.id.to_string(), b);
        }
    }
    latest.retain(|_, b| b.state != BeliefState::Closed);
    Ok(latest.into_values().collect())
}

/// What the card lists, over every entity in one pass.
fn count_statements<'a>(
    s: &Shared,
    i: &'a Intake<'_>,
    tallies: &mut BTreeMap<&'a str, Tally>,
    now: Time,
) -> Result<()> {
    for b in open_beliefs(s, now)? {
        // As on the card, what was said of an entity merged into another stays with it.
        if let Some((id, _)) = i.profiles.get_key_value(b.about.as_str()) {
            tallies.entry(id).or_default().totals.statements += 1;
        }
    }
    let mut kinds = BTreeMap::new();
    for (id, p) in &i.profiles {
        let kind = &p.entity.kind;
        let parts = *kinds
            .entry(kind)
            .or_insert_with(|| card::targets(i, kind).len());
        tallies.entry(id).or_default().totals.statements +=
            card::stated(p).len() + parts + i.confirmed_of(id).len();
    }
    Ok(())
}

/// Open decisions, requests and promises, and forecasts. Each rule is the one the card
/// uses, over every entity in one pass.
fn count_open<'a>(
    s: &Shared,
    i: &Intake<'_>,
    join: &Join<'a>,
    model: &Model<'a>,
    tallies: &mut BTreeMap<&'a str, Tally>,
    now: Time,
) -> Result<()> {
    for (id, decision) in decisions(s, i, join, now)? {
        tallies.entry(id).or_default().totals.decisions += 1;
        for named in model.on_record(decision.raised_by.as_ref()) {
            tallies.entry(named).or_default().named = true;
        }
    }
    for (id, item) in promises(s, join)? {
        let tally = tallies.entry(id).or_default();
        tally.totals.promises += 1;
        tally.you_owe += usize::from(item.owner.is_you());
    }
    for (id, f) in forecasts(&Ledger::read(s.db(), now)?, join) {
        tallies.entry(id).or_default().totals.forecasts += 1;
        for named in model.on_record(f.question.stimulus.as_ref()) {
            tallies.entry(named).or_default().named = true;
        }
    }
    Ok(())
}

/// A comparison can name several candidates. Its subject is the first one.
/// Count each decision once per entity, even after a merge.
fn decisions<'a>(
    s: &Shared,
    i: &Intake<'_>,
    join: &Join<'a>,
    now: Time,
) -> Result<Vec<(&'a str, Situation)>> {
    if !advisor::situations::present(s.db())? {
        return Ok(vec![]);
    }
    let world = i.world();
    let advisor = advisor::situations::Advisor::new(s.db(), &world, vec![])?;
    let mut open = vec![];
    for decision in advisor
        .situations()?
        .into_iter()
        .filter(|x| waiting(x, now))
    {
        let choices = decision
            .choices
            .iter()
            .map(|c| c.subject(&decision.subject));
        let ids: BTreeSet<_> = std::iter::once(&decision.subject)
            .chain(choices)
            .filter_map(|id| join.entity(id.as_str()))
            .collect();
        open.extend(ids.into_iter().map(|id| (id, decision.clone())));
    }
    Ok(open)
}

/// Every open request and promise between you and an entity, with that entity.
fn promises<'a>(s: &Shared, join: &Join<'a>) -> Result<Vec<(&'a str, Item)>> {
    if !commitments::present(s.db())? {
        return Ok(vec![]);
    }
    let who = |p: &Party| match p {
        Party::Person { handle, entity } => entity
            .as_ref()
            .and_then(|e| join.entity(e.as_str()))
            .or_else(|| join.owner(handle))
            .or_else(|| join.entity(handle)),
        _ => None,
    };
    let all = Commitments::open(s.db())?.all()?.into_iter();
    Ok(all
        .filter(|item| item.state == commitments::State::Open)
        .filter_map(|item| {
            let other = match (item.owner.is_you(), item.to.is_you()) {
                (true, false) => who(&item.to),
                (false, true) => who(&item.owner),
                _ => None,
            };
            Some((other?, item))
        })
        .collect())
}

/// Every open forecast, with the entity it is about.
fn forecasts<'a, 'l>(ledger: &'l Ledger, join: &Join<'a>) -> Vec<(&'a str, &'l Forecast)> {
    let all = ledger.forecasts().iter();
    all.filter(|f| is_live(f) && ledger.current(&f.id).is_none())
        .filter_map(|f| Some((join.entity(f.question.subject.as_str())?, f)))
        .collect()
}
