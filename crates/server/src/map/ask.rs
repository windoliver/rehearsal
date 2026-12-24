//! Questions asked of the map (issue 173). The CLI, the agent tools and the screen each
//! put a [`Question`] with the same filters to [`answer`], and get the same answer: what
//! matches, in what order, how many, and how each statement and link is known.
//!
//! An answer only reads. What leaves through the CLI or an agent obeys the rule of
//! `context`: an entity kept on this machine is counted and not named, and the address
//! opens it on the screen. No text of a record is in an answer.

use std::collections::{BTreeMap, HashMap, VecDeque};

use anyhow::{Context, Result, bail, ensure};
use intake::Intake;
use kernel::nouns::{BeliefState, Event, RelationTypeId, Time};
use memory::{BeliefOrigin, BeliefView, Memory, after_when};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::filter::{Filter, Knowns, Strength, same};
use super::leads::{self, Lead};
use super::{
    CAPS, Common, Details, Known, Link, Linked, Model, Node, State, Totals, VERSION, is_quiet,
    most_important, plain, quiet_before, rank,
};
use crate::Shared;
use crate::intake_routes::card;
use kernel::schema::Target;

/// Chains between two entities.
const CHAINS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    Find,
    About,
    Links,
    Path,
    Top,
    Quiet,
    Leads,
    BothWays,
    PassesThrough,
}

/// A question as the CLI, the tools and the skill list it.
pub struct Shape {
    pub question: Question,
    pub name: &'static str,
    pub about: &'static str,
    pub needs: &'static [&'static str],
    pub takes: &'static [&'static str],
}

pub const SHAPES: [Shape; 9] = [
    Shape {
        question: Question::Find,
        name: "find",
        about: "Entities whose name, kind, topics or statements hold every one of the words, most important first. Message text is not searched.",
        needs: &["words"],
        takes: &["kind", "group", "state", "since", "limit"],
    },
    Shape {
        question: Question::About,
        name: "about",
        about: "One entity: its state, last record, totals, why it ranks where it does, key statements and links.",
        needs: &["entity"],
        takes: &["limit"],
    },
    Shape {
        question: Question::Links,
        name: "links",
        about: "What an entity is linked to. `known` is confirmed, observed or assumed, or more than one with commas between. An assumed link is a draft nobody has confirmed. `direction` is in, out, up or down, `strength` is the least of weak, medium or strong.",
        needs: &["entity"],
        takes: &[
            "relation",
            "kind",
            "group",
            "known",
            "strength",
            "direction",
            "since",
            "limit",
        ],
    },
    Shape {
        question: Question::Path,
        name: "path",
        about: "The shortest chains of confirmed links between two entities, `entity` and `to`. No path is an answer.",
        needs: &["entity", "to"],
        takes: &["limit"],
    },
    Shape {
        question: Question::Top,
        name: "top",
        about: "The most important entities now, each with why. `state` is active or quiet.",
        needs: &[],
        takes: &["kind", "group", "state", "since", "limit"],
    },
    Shape {
        question: Question::Quiet,
        name: "quiet",
        about: "Entities with nothing open and no record in the last `days`, 60 unless you say. One with no record counts from the day you added it.",
        needs: &[],
        takes: &["days", "kind", "group", "limit"],
    },
    Shape {
        question: Question::Leads,
        name: "leads",
        about: "Worth a look, not facts. `lead` is missing_link, not_in_world, much_depends or should_talk. One you ignored or drafted is left out.",
        needs: &[],
        takes: &["lead", "kind", "group", "limit"],
    },
    Shape {
        question: Question::BothWays,
        name: "both_ways",
        about: "Open asks in each direction and the last exchange with each of the people involved. One way means only you are waiting.",
        needs: &[],
        takes: &["limit"],
    },
    Shape {
        question: Question::PassesThrough,
        name: "passes_through",
        about: "People seen separately with others who share no record. Each lead counts distinct pairs and shows the records behind it.",
        needs: &[],
        takes: &["limit"],
    },
];

impl Question {
    pub fn named(name: &str) -> Option<Question> {
        let name = name.replace('-', "_");
        SHAPES.iter().find(|s| s.name == name).map(|s| s.question)
    }

    pub fn shape(self) -> &'static Shape {
        let at = SHAPES.iter().position(|s| s.question == self);
        &SHAPES[at.unwrap_or_default()]
    }
}

/// Which end a link points to, or which way it moves what it points to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    In,
    Out,
    Up,
    Down,
}

/// What is asked about, and the filters. One name has one meaning at every door.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ask {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// An id or a name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// The other end of a path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// A kind of entity, with or without its pack. For links, that of the other end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// A group, by its id or its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// A kind of link, in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known: Option<Knowns>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<Strength>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    /// Entities with a record on this day or later, or links that began then or later.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<leads::Kind>,
    /// The most rows to list. It does not change what is counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

impl Ask {
    /// The fields as a command line or an address has them, all of them text.
    pub fn of(fields: impl IntoIterator<Item = (String, String)>) -> Result<Ask> {
        let mut ask = serde_json::Map::new();
        for (name, text) in fields {
            let value = if matches!(name.as_str(), "days" | "limit") {
                let n: u32 = text
                    .parse()
                    .with_context(|| format!("`{name}` is a whole number"))?;
                json!(n)
            } else {
                json!(text)
            };
            ensure!(
                ask.insert(name.clone(), value).is_none(),
                "Give `{name}` once"
            );
        }
        Ok(serde_json::from_value(Value::Object(ask))?)
    }

    /// The fields that are set, by name, with their values as an address has them.
    fn set(&self) -> Vec<(String, String)> {
        let text = |v: Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
        match json!(self) {
            Value::Object(fields) => fields.into_iter().map(|(k, v)| (k, text(v))).collect(),
            _ => vec![],
        }
    }

    fn check(&self, shape: &Shape) -> Result<()> {
        for (name, value) in self.set() {
            let name = name.as_str();
            ensure!(
                shape.needs.contains(&name) || shape.takes.contains(&name),
                "`{}` does not take `{name}`. It takes {}",
                shape.name,
                [shape.needs, shape.takes].concat().join(", ")
            );
            ensure!(
                !value.trim().is_empty() && value.len() <= 500,
                "Give `{name}` a value"
            );
        }
        let set: Vec<String> = self.set().into_iter().map(|(name, _)| name).collect();
        for name in shape.needs {
            ensure!(
                set.iter().any(|s| s == name),
                "`{}` needs `{name}`",
                shape.name
            );
        }
        if let Some(since) = &self.since {
            ensure!(
                since.len() == 10 && Time::parse(&format!("{since}T00:00:00Z")).is_ok(),
                "Write `since` as a date, such as 2026-11-30"
            );
        }
        ensure!(self.limit != Some(0), "`limit` starts at 1");
        ensure!(
            self.days.is_none_or(|days| (1..=36_500).contains(&days)),
            "`days` is from 1 to 36500"
        );
        Ok(())
    }
}

/// Who reads the answer. The screen stays on this machine. The CLI and the agent tools may
/// hand it to a hosted model, and a caller cannot claim to be the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    Screen,
    Agent,
}

/// An entity by name, where an answer points to it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Named {
    pub id: String,
    pub name: String,
    pub kind: String,
}

/// An entity as a row of an answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub group: String,
    pub state: State,
    pub last: String,
    pub score: u8,
    /// Its place among every entity, from 1.
    pub place: usize,
    pub why: String,
    pub totals: Totals,
    /// What held the words: `name`, `kind`, `topic` or `statement`.
    pub matched_on: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct About {
    /// What you wrote about it.
    pub summary: String,
    pub details: Details,
    /// The key ones, then what its kind models. `totals.statements` counts them all, but
    /// for the modelled ones.
    pub statements: Vec<Statement>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Statement {
    pub text: String,
    /// `inferred` from records, `stated` by you, or `modelled` for every entity of its kind.
    pub known: &'static str,
    /// An inferred statement that waits for more evidence.
    pub candidate: bool,
    /// Records behind it, for and against.
    pub records: usize,
    /// When the last of them happened, or you stated it. Empty if neither is known.
    pub last: String,
}

/// A link with both its ends.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tie {
    pub from: Named,
    pub to: Named,
    /// What kind of link it is.
    pub relation: String,
    pub label: String,
    /// What a link of this kind means.
    pub about: String,
    pub known: Known,
    pub direction: Option<String>,
    pub strength: Option<String>,
    pub since: String,
    /// Records that name both ends.
    pub records: usize,
    /// What other records of the two both hold.
    pub common: Option<Common>,
    /// The relation type of a link a pack declares and the store holds.
    #[serde(skip)]
    pub relation_type: Option<RelationTypeId>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BothWays {
    pub entity: Named,
    pub you_owe: usize,
    pub owed_to_you: usize,
    pub last_exchange: String,
    pub one_way: bool,
}

/// The evidence on one side of a possible connection.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SharedWith {
    pub entity: Named,
    pub count: usize,
    pub records: Vec<leads::Behind>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Passage {
    pub via: Named,
    /// Distinct pairs who have no record together. Only the first few are shown.
    pub count: usize,
    pub pairs: Vec<[SharedWith; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Answer {
    /// The version of the model it was read from.
    pub version: u32,
    pub ask: Question,
    /// The question and its filters, in words.
    pub asked: String,
    /// How many match, listed here or not. For `about`, how many links it has.
    pub matched: usize,
    /// Those kept on this machine. The address shows them.
    pub withheld: usize,
    /// The entity asked about.
    pub entity: Option<Found>,
    pub about: Option<About>,
    pub entities: Vec<Found>,
    pub links: Vec<Tie>,
    /// Each chain of links in order, from the first entity to the second.
    pub paths: Vec<Vec<Tie>>,
    pub leads: Vec<Lead>,
    pub both_ways: Vec<BothWays>,
    pub passes_through: Vec<Passage>,
    /// The entities a name may mean, when it names no entity or more than one.
    pub candidates: Vec<Named>,
    /// What a reader should know that the rows do not say.
    pub note: Option<String>,
    /// The same answer on the map.
    pub address: String,
}

/// The answer, or only its address when what it is about stays on this machine.
pub fn answer(
    s: &Shared,
    i: &Intake<'_>,
    question: Question,
    ask: &Ask,
    door: Door,
) -> Result<Value> {
    ask.check(question.shape())?;
    let records = i.records()?;
    let model = super::read(s, i, &records)?;
    let asked = Asked {
        s,
        i,
        nodes: model.map.nodes.iter().map(|n| (n.id.as_str(), n)).collect(),
        model: &model,
        question,
        ask,
        door,
    };
    asked.check_names()?;
    let answer = match question {
        Question::Find => asked.find()?,
        Question::Top => asked.list(|_| true, None),
        Question::Quiet => asked.quiet(),
        Question::Leads => asked.leads()?,
        Question::BothWays => asked.both_ways(),
        Question::PassesThrough => asked.passes_through()?,
        Question::About | Question::Links | Question::Path => {
            let name = ask.entity.as_deref().unwrap_or_default();
            let one = match asked.resolve(name) {
                Ok(id) => id,
                Err(candidates) => return Ok(json!(asked.unsure(name, candidates))),
            };
            let other = match ask.to.as_deref().map(|to| (to, asked.resolve(to))) {
                None => None,
                Some((_, Ok(id))) => Some(id),
                Some((to, Err(candidates))) => {
                    return Ok(json!(asked.unsure(to, candidates)));
                }
            };
            if [Some(one), other].iter().flatten().any(|id| asked.kept(id)) {
                return Ok(json!({"link": asked.address(Some(one), other)}));
            }
            match (question, other) {
                (Question::Path, Some(other)) => asked.path(one, other)?,
                (Question::Links, _) => asked.links(one),
                _ => asked.about(one)?,
            }
        }
    };
    Ok(json!(answer))
}

/// The confirmed links of one entity, as `links` with `known` confirmed lists them at
/// this door: the first `limit`, with every one counted. `None` when the entity stays on
/// this machine and this door may not name it, where `answer` gives only an address.
pub fn confirmed_links(
    s: &Shared,
    i: &Intake<'_>,
    model: &Model<'_>,
    id: &str,
    limit: usize,
    door: Door,
) -> Result<Option<Answer>> {
    let ask: Ask = serde_json::from_value(json!({"entity":id,"known":"confirmed","limit":limit}))?;
    let asked = Asked {
        s,
        i,
        nodes: model.map.nodes.iter().map(|n| (n.id.as_str(), n)).collect(),
        model,
        question: Question::Links,
        ask: &ask,
        door,
    };
    if asked.kept(id) {
        return Ok(None);
    }
    Ok(Some(if asked.nodes.contains_key(id) {
        asked.links(id)
    } else {
        asked.blank(String::new(), None, None)
    }))
}

struct Asked<'m, 'a> {
    s: &'m Shared,
    i: &'m Intake<'a>,
    model: &'m Model<'m>,
    nodes: BTreeMap<&'m str, &'m Node>,
    question: Question,
    ask: &'m Ask,
    door: Door,
}

impl<'m> Asked<'m, '_> {
    /// This entity may not be named at this door.
    fn kept(&self, id: &str) -> bool {
        self.door == Door::Agent && self.nodes.get(id).is_none_or(|n| n.local)
    }

    fn limit(&self, usual: usize) -> usize {
        self.ask.limit.unwrap_or(usual)
    }

    /// A kind or a group that is not on the map is a slip, and is not zero matches.
    fn check_names(&self) -> Result<()> {
        if self.ask.kind.is_some() && !self.nodes.values().any(|n| self.in_kind(n)) {
            let mut kinds: Vec<&str> = self.nodes.values().map(|n| n.kind.as_str()).collect();
            kinds.sort_unstable();
            kinds.dedup();
            bail!("No such kind on the map. It has {}", kinds.join(", "));
        }
        if self.ask.group.is_some() && !self.nodes.values().any(|n| self.in_group(n)) {
            let groups: Vec<&str> = self.model.map.groups.iter().map(|g| &*g.name).collect();
            bail!("No such group on the map. It has {}", groups.join(", "));
        }
        Ok(())
    }

    fn in_kind(&self, n: &Node) -> bool {
        self.ask.kind.as_deref().is_none_or(|kind| {
            let full = self.i.profiles[&n.id].entity.kind.as_str();
            same(kind, &n.kind) || same(kind, full)
        })
    }

    fn in_group(&self, n: &Node) -> bool {
        self.ask.group.as_deref().is_none_or(|group| {
            let mut groups = self.model.map.groups.iter();
            groups.any(|g| g.id == n.group && (same(group, &g.id) || same(group, &g.name)))
        })
    }

    fn named(&self, id: &str) -> Named {
        let n = self.nodes[id];
        Named {
            id: n.id.clone(),
            name: n.name.clone(),
            kind: n.kind.clone(),
        }
    }

    fn found(&self, n: &Node, matched_on: Vec<&'static str>) -> Found {
        let (signals, place) = &self.model.standing[&n.id];
        Found {
            id: n.id.clone(),
            name: n.name.clone(),
            kind: n.kind.clone(),
            group: n.group.clone(),
            state: n.state,
            last: n.last.clone(),
            score: n.score,
            place: *place,
            why: rank::why(signals, *place, self.nodes.len()),
            totals: n.totals,
            matched_on,
        }
    }

    /// An answer with no rows yet.
    fn blank(&self, what: String, one: Option<&str>, other: Option<&str>) -> Answer {
        // What the words of the question already say.
        let subject = ["words", "entity", "to", "limit", "days"];
        let filters = self.ask.set().into_iter();
        let filters = filters.filter(|(name, _)| !subject.contains(&name.as_str()));
        let asked = filters.fold(what, |said, (name, value)| {
            format!("{said} · {name} {value}")
        });
        Answer {
            version: VERSION,
            ask: self.question,
            asked,
            matched: 0,
            withheld: 0,
            entity: None,
            about: None,
            entities: vec![],
            links: vec![],
            paths: vec![],
            leads: vec![],
            both_ways: vec![],
            passes_through: vec![],
            candidates: vec![],
            note: None,
            address: self.address(one, other),
        }
    }

    /// The page that asks the same question. An entity asked about is the one selected.
    fn address(&self, one: Option<&str>, other: Option<&str>) -> String {
        let mut url = reqwest::Url::parse("http://127.0.0.1/world").expect("a fixed address");
        let _ = url.set_port(Some(self.s.info().port));
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("ask", self.question.shape().name);
            for (name, value) in self.ask.set() {
                match (name.as_str(), one, other) {
                    ("entity", Some(id), _) => query.append_pair("focus", id),
                    ("to", _, Some(id)) => query.append_pair("to", id),
                    _ => query.append_pair(&name, &value),
                };
            }
        }
        url.into()
    }

    // -----------------------------------------------------------------------
    // Names

    /// The entity with this id, or the only one with this name. Anything else is not
    /// guessed: the candidates are those with the name, or with one close to it.
    fn resolve(&self, query: &str) -> Result<&'m str, Vec<&'m Node>> {
        let query = query.trim();
        let whole = self.i.merged.get(query).map_or(query, String::as_str);
        if let Some((id, _)) = self.nodes.get_key_value(whole) {
            return Ok(id);
        }
        let by = |close: &dyn Fn(&str) -> bool| {
            let mut found: BTreeMap<&str, &Node> = BTreeMap::new();
            for (id, p) in &self.i.profiles {
                let root = self.i.merged.get(id).unwrap_or(id);
                if close(&p.name.to_lowercase())
                    && let Some((id, n)) = self.nodes.get_key_value(root.as_str())
                {
                    found.insert(id, n);
                }
            }
            let mut found: Vec<&Node> = found.into_values().collect();
            found.sort_by(|a, b| most_important(a, b));
            found
        };
        let wanted = query.to_lowercase();
        let exact = by(&|name| name == wanted);
        match exact[..] {
            [one] => Ok(one.id.as_str()),
            [] => Err(by(&|name| near(&wanted, name))),
            _ => Err(exact),
        }
    }

    fn unsure(&self, query: &str, candidates: Vec<&Node>) -> Answer {
        let mut out = self.blank(format!("Which “{query}”?"), None, None);
        let all = candidates.len();
        let open = candidates.into_iter().filter(|n| !self.kept(&n.id));
        out.candidates = open.map(|n| self.named(&n.id)).collect();
        out.withheld = all - out.candidates.len();
        out.candidates.truncate(self.limit(CAPS.results));
        out.note = Some(
            if all == 0 {
                "No entity has that name, or one close to it."
            } else {
                "That names no single entity. Ask again with one of these ids."
            }
            .into(),
        );
        out
    }

    // -----------------------------------------------------------------------
    // Lists of entities

    fn list(&self, keep: impl Fn(&Node) -> bool, what: Option<String>) -> Answer {
        let matches = self.nodes.values().filter(|n| keep(n));
        self.rows(
            matches.map(|n| (*n, vec![])).collect(),
            what.unwrap_or_else(|| "Most important now".into()),
        )
    }

    /// Put the filters on the matches, order them, and leave out what may not be named.
    fn rows(&self, matches: Vec<(&Node, Vec<&'static str>)>, what: String) -> Answer {
        let mut out = self.blank(what, None, None);
        let mut matches: Vec<_> = matches
            .into_iter()
            .filter(|(n, _)| {
                self.in_kind(n)
                    && self.in_group(n)
                    && self.ask.state.is_none_or(|state| state == n.state)
                    && self.ask.since.as_ref().is_none_or(|since| n.last >= *since)
            })
            .collect();
        out.matched = matches.len();
        matches.retain(|(n, _)| !self.kept(&n.id));
        out.withheld = out.matched - matches.len();
        matches.sort_by(|(a, _), (b, _)| most_important(a, b));
        matches.truncate(self.limit(CAPS.results));
        let found = matches.into_iter().map(|(n, on)| self.found(n, on));
        out.entities = found.collect();
        out
    }

    fn quiet(&self) -> Answer {
        let days = self.ask.days.map_or(rank::QUIET_AFTER, i64::from);
        let cutoff = quiet_before(self.s.now(), days);
        self.list(
            |n| is_quiet(n.open, &n.since, &cutoff),
            Some(format!("Nothing open and no record in {days} days")),
        )
    }

    fn find(&self) -> Result<Answer> {
        let query = self.ask.words.as_deref().unwrap_or_default();
        let wanted: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let holds = |text: &str| {
            let text = text.to_lowercase();
            wanted.iter().all(|w| text.contains(w))
        };
        let subjects = self.model.subjects();
        let mut said: HashMap<String, bool> = HashMap::new();
        for b in super::open_beliefs(self.s, self.s.now())? {
            let held = b.estimate.as_text().is_some_and(&holds);
            *said.entry(b.about.to_string()).or_default() |= held;
        }
        let mut shallow = false;
        let mut matches = vec![];
        let filtered = self.ask.state.is_some() || self.ask.since.is_some();
        for (id, n) in &self.nodes {
            // Matching one entity by name against its state or its last day would tell them.
            if filtered && self.kept(id) {
                shallow = true;
                continue;
            }
            let mut on = vec![];
            if holds(&n.name) || n.also.iter().any(|name| holds(name)) {
                on.push("name");
            }
            if holds(&n.kind) {
                on.push("kind");
            }
            // To say that the words are in what is known of an entity is to say what is
            // known of it.
            if self.kept(id) {
                shallow = true;
            } else {
                if subjects.get(id).into_iter().flatten().any(|t| holds(t)) {
                    on.push("topic");
                }
                let stated = card::stated(&self.i.profiles[*id]);
                if said.get(*id) == Some(&true)
                    || stated.iter().filter_map(|p| p["part"].as_str()).any(&holds)
                    || self.i.confirmed_of(id).iter().any(|(text, ..)| holds(text))
                {
                    on.push("statement");
                }
            }
            if !on.is_empty() {
                matches.push((*n, on));
            }
        }
        let mut out = self.rows(matches, format!("Matches for “{}”", query.trim()));
        if shallow {
            out.note = Some(
                "Entities kept on this machine are matched by name and kind only, and messages are not searched. So no match does not mean that there is no record. The address matches the rest of what is known of those entities too.".into(),
            );
        }
        Ok(out)
    }

    fn both_ways(&self) -> Answer {
        let mut out = self.blank("Both ways · open asks".into(), None, None);
        let mut open: Vec<_> = self
            .model
            .people(self.i)
            .into_iter()
            .map(|id| self.nodes[id])
            .filter(|n| n.totals.promises > 0)
            .collect();
        out.matched = open.len();
        open.retain(|n| !self.kept(&n.id));
        out.withheld = out.matched - open.len();
        open.sort_by(|a, b| {
            b.totals
                .promises
                .cmp(&a.totals.promises)
                .then_with(|| most_important(a, b))
        });
        out.both_ways = open
            .into_iter()
            .take(self.limit(CAPS.results))
            .map(|n| BothWays {
                entity: self.named(&n.id),
                you_owe: n.you_owe,
                owed_to_you: n.totals.promises - n.you_owe,
                last_exchange: n.exchanged.clone(),
                one_way: n.you_owe == 0,
            })
            .collect();
        out
    }

    fn passes_through(&self) -> Result<Answer> {
        let mut out = self.blank("Passes through".into(), None, None);
        out.note = Some("Each lead counts pairs who appear separately with someone in common. The records cannot show whether anyone passed a request along.".into());
        let people = self.model.people(self.i);
        let mut on: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for n in self.model.lead_records(self.s)? {
            for id in self.model.names(n).filter(|id| people.contains(id)) {
                on.entry(id).or_default().push(n);
            }
        }
        for (via, records) in on {
            if records.len() < 2 {
                continue;
            }
            let mut shared: BTreeMap<&str, Vec<&Event>> = BTreeMap::new();
            for n in records {
                for id in self
                    .model
                    .names(n)
                    .filter(|id| *id != via && people.contains(id))
                {
                    shared.entry(id).or_default().push(&self.model.records[n]);
                }
            }
            // A pair counts once, however many times either side appears. Check every
            // record for a direct connection, even those the map leaves off the page.
            let others: Vec<_> = shared.keys().copied().collect();
            let mut count = 0;
            let mut examples = vec![];
            let mut held = self.kept(via);
            for (at, &a) in others.iter().enumerate() {
                for &b in &others[at + 1..] {
                    if self.model.together(a, b).is_some() {
                        continue;
                    }
                    count += 1;
                    held |= self.kept(a) || self.kept(b);
                    if examples.len() < CAPS.shared {
                        examples.push([a, b]);
                    }
                }
            }
            if count == 0 {
                continue;
            }
            out.matched += 1;
            if held {
                out.withheld += 1;
                continue;
            }
            let side = |id: &str| SharedWith {
                entity: self.named(id),
                count: shared[id].len(),
                records: leads::behind(shared[id].clone()),
            };
            out.passes_through.push(Passage {
                via: self.named(via),
                count,
                pairs: examples.into_iter().map(|pair| pair.map(side)).collect(),
            });
        }
        out.passes_through
            .sort_by_key(|r| std::cmp::Reverse(r.count));
        out.passes_through.truncate(self.limit(CAPS.results));
        Ok(out)
    }

    fn leads(&self) -> Result<Answer> {
        let mut out = self.blank("Worth a look. Not a fact.".into(), None, None);
        let mut found = self.model.leads(self.s, self.i)?;
        found.retain(|l| {
            let some = |f: &dyn Fn(&Node) -> bool| l.ends.iter().any(|id| f(self.nodes[&**id]));
            self.ask.lead.is_none_or(|lead| lead == l.kind)
                && (self.ask.kind.is_none() || some(&|n| self.in_kind(n)))
                && (self.ask.group.is_none() || some(&|n| self.in_group(n)))
        });
        out.matched = found.len();
        if self.door == Door::Agent {
            found.retain(|l| !l.local && !l.ends.iter().any(|id| self.kept(id)));
        }
        out.withheld = out.matched - found.len();
        found.truncate(self.limit(CAPS.results));
        let leads = found.into_iter().map(|l| l.lead(|id| self.named(id)));
        out.leads = leads.collect();
        Ok(out)
    }

    // -----------------------------------------------------------------------
    // One entity, and two

    fn about(&self, id: &str) -> Result<Answer> {
        let n = self.nodes[id];
        let mut out = self.blank(n.name.clone(), Some(id), None);
        self.ties(id, |_| true, &mut out);
        out.entity = Some(self.found(n, vec![]));
        out.about = Some(About {
            summary: self.i.profiles[id].about().to_owned(),
            details: self.model.entity(self.s, self.i, id)?.details,
            statements: self.statements(id)?,
        });
        Ok(out)
    }

    /// The key statements, in the order of the details beside the map: the most confident
    /// first, then the newest. What its kind models says the least about it, and comes last.
    fn statements(&self, id: &str) -> Result<Vec<Statement>> {
        let p = &self.i.profiles[id];
        let memory = Memory::open(self.s.db())?;
        let seen = |b: &BeliefView| b.last_seen.unwrap_or(b.belief.valid_from);
        let mut held = memory.beliefs(&p.entity.id, self.s.now())?;
        held.retain(|b| b.belief.state != BeliefState::Closed);
        held.sort_by(|a, b| {
            let confidence = b.belief.confidence.total_cmp(&a.belief.confidence);
            confidence.then_with(|| seen(b).cmp(&seen(a)))
        });
        let mut out: Vec<Statement> = held
            .into_iter()
            .map(|b| Statement {
                text: format!(
                    "When {}, then {}",
                    after_when(&b.claim.situation),
                    b.claim.behaviour
                ),
                known: match b.origin {
                    BeliefOrigin::Stated => "stated",
                    BeliefOrigin::Inferred => "inferred",
                },
                candidate: b.belief.state == BeliefState::Candidate,
                records: b.support + b.against,
                last: seen(&b).to_string(),
            })
            .collect();
        let plainly = |text: String, known| Statement {
            text,
            known,
            candidate: false,
            records: 0,
            last: String::new(),
        };
        let stated = card::stated(p);
        let stated = stated.iter().filter_map(|part| part["part"].as_str());
        out.extend(stated.map(|text| plainly(text.to_owned(), "stated")));
        let confirmed = self.i.confirmed_of(p.entity.id.as_str());
        out.extend(confirmed.into_iter().map(|(text, at, _)| Statement {
            last: at.to_string(),
            ..plainly(text, "stated")
        }));
        let modelled = card::targets(self.i, &p.entity.kind);
        out.extend(modelled.into_iter().map(|target| {
            let name = match target {
                Target::Event(e) => plain(e.as_str()),
                Target::Variable(v) => plain(v),
            };
            plainly(format!("Its kind models {name}"), "modelled")
        }));
        out.truncate(CAPS.statements);
        Ok(out)
    }

    fn links(&self, id: &str) -> Answer {
        let name = &self.nodes[id].name;
        let mut out = self.blank(format!("Links of {name}"), Some(id), None);
        out.entity = Some(self.found(self.nodes[id], vec![]));
        let filter = Filter {
            known: self.ask.known.clone(),
            strength: self.ask.strength,
            relation: self.ask.relation.clone(),
            touches: None,
        };
        let kept = |l: &Linked| {
            let strength = l.strength.as_deref();
            filter.keeps([id, &l.id], l.known, &l.relation, strength)
        };
        self.ties(id, |l| kept(l) && self.wanted(l), &mut out);
        out
    }

    fn wanted(&self, l: &Linked) -> bool {
        let a = self.ask;
        let other = self.nodes[&*l.id];
        let stated = l.known != Known::Observed;
        self.in_kind(other)
            && self.in_group(other)
            && a.since.as_ref().is_none_or(|since| l.since >= *since)
            && a.direction.is_none_or(|d| match d {
                Direction::In => stated && l.incoming,
                Direction::Out => stated && !l.incoming,
                Direction::Up => l.direction.as_deref() == Some("up"),
                Direction::Down => l.direction.as_deref() == Some("down"),
            })
    }

    /// The links of one entity: those you confirmed, those waiting for you, then those with
    /// the most topics together, then those with the most in common.
    fn ties(&self, id: &str, wanted: impl Fn(&Linked) -> bool, out: &mut Answer) {
        let mut links = self.model.links_of(self.i, id);
        links.retain(wanted);
        out.matched = links.len();
        links.retain(|l| !self.kept(&l.id));
        out.withheld = out.matched - links.len();
        links.sort_by(|a, b| {
            let first = |l: &Linked| match l.known {
                Known::Confirmed => (2, l.weight()),
                Known::Assumed => (1, l.weight()),
                Known::Observed => (0, l.weight()),
            };
            first(b)
                .cmp(&first(a))
                .then_with(|| most_important(self.nodes[&*a.id], self.nodes[&*b.id]))
        });
        links.truncate(self.limit(CAPS.results));
        let tie = |l: Linked| {
            let (from, to) = if l.incoming {
                (&*l.id, id)
            } else {
                (id, &*l.id)
            };
            Tie {
                from: self.named(from),
                to: self.named(to),
                relation: l.relation,
                label: l.label,
                about: l.about,
                known: l.known,
                direction: l.direction,
                strength: l.strength,
                since: l.since,
                records: l.records,
                common: l.common,
                relation_type: l.relation_type,
            }
        };
        out.links = links.into_iter().map(tie).collect();
    }

    fn path(&self, from: &str, to: &str) -> Result<Answer> {
        ensure!(from != to, "Name two entities. Both are {from}");
        let (a, b) = (&self.nodes[from].name, &self.nodes[to].name);
        let mut out = self.blank(format!("From {a} to {b}"), Some(from), Some(to));
        let chains = self.chains(from, to);
        out.matched = chains.len();
        let mut open: Vec<_> = chains
            .into_iter()
            .filter(|chain| {
                let mut ends = chain.iter().flat_map(|l| [&l.from, &l.to]);
                !ends.any(|id| self.kept(id))
            })
            .collect();
        out.withheld = out.matched - open.len();
        open.truncate(self.limit(CHAINS));
        let tie = |l: &Link| Tie {
            from: self.named(&l.from),
            to: self.named(&l.to),
            relation: l.kind.clone(),
            label: l.label.clone(),
            about: l.about.clone(),
            known: l.known,
            direction: l.direction.clone(),
            strength: l.strength.clone(),
            since: l.since.clone(),
            records: l.records,
            common: l.common.clone(),
            relation_type: l.relation_type.clone(),
        };
        out.paths = open
            .into_iter()
            .map(|chain| chain.into_iter().map(tie).collect())
            .collect();
        if out.matched == 0 {
            out.note = Some("No path. No chain of confirmed links joins them.".into());
        }
        Ok(out)
    }

    /// Every shortest chain, up to the most rows an answer lists. A link is followed from
    /// either end. Of two links between the same pair, the stronger one stands for both.
    fn chains(&self, from: &str, to: &str) -> Vec<Vec<&'m Link>> {
        let mut joins: BTreeMap<&str, BTreeMap<&str, &Link>> = BTreeMap::new();
        let confirmed = |l: &&Link| l.known == Known::Confirmed;
        for l in self.model.map.links.iter().filter(confirmed) {
            for (a, b) in [(&l.from, &l.to), (&l.to, &l.from)] {
                let best = joins.entry(a).or_default().entry(b).or_insert(l);
                if rank::weight(l.strength.as_deref()) > rank::weight(best.strength.as_deref()) {
                    *best = l;
                }
            }
        }
        let mut far: HashMap<&str, usize> = HashMap::from([(to, 0)]);
        let mut next = VecDeque::from([to]);
        while let Some(at) = next.pop_front() {
            for other in joins.get(at).into_iter().flat_map(BTreeMap::keys) {
                if !far.contains_key(other) {
                    far.insert(other, far[at] + 1);
                    next.push_back(other);
                }
            }
        }
        let Some(steps) = far.get(from).copied() else {
            return vec![];
        };
        let mut chains: Vec<(&str, Vec<&Link>)> = vec![(from, vec![])];
        for left in (0..steps).rev() {
            let mut longer = vec![];
            for (at, chain) in chains {
                for (other, link) in &joins[at] {
                    if far.get(other) == Some(&left) && longer.len() < CAPS.results {
                        let mut chain = chain.clone();
                        chain.push(*link);
                        longer.push((*other, chain));
                    }
                }
            }
            chains = longer;
        }
        chains.into_iter().map(|(_, chain)| chain).collect()
    }
}

/// Whether a lower-case name is close to what was asked: one holds the other, or they, or
/// a word of the name, differ by a slip or two.
fn near(wanted: &str, name: &str) -> bool {
    let long = |s: &str| s.chars().count() >= 3;
    let slips = (wanted.chars().count() / 4).clamp(1, 2);
    (long(wanted) && name.contains(wanted))
        || (long(name) && wanted.contains(name))
        || (long(wanted)
            && name
                .split_whitespace()
                .chain([name])
                .any(|part| distance(wanted, part) <= slips))
}

/// The fewest letters to add, drop or change to make one word the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (n, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = n + 1;
        for (m, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != *y);
            corner = row[m + 1];
            row[m + 1] = change.min(row[m] + 1).min(corner + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slip_is_near_and_another_name_is_not() {
        for (wanted, name) in [
            ("kestrl", "kestrel paper"),
            ("kestrel", "kestrel paper"),
            ("kestrel paper ltd", "kestrel paper"),
            ("meya", "maya"),
        ] {
            assert!(near(wanted, name), "{wanted} {name}");
        }
        for (wanted, name) in [("dan", "maya"), ("a", "maya"), ("harbour", "kestrel paper")] {
            assert!(!near(wanted, name), "{wanted} {name}");
        }
        assert_eq!(distance("kitten", "sitting"), 3);
    }
}
