//! What is attached to one entity, by type (issue 165): the total of each type, the order
//! of its list, and the first few. The map draws these around the entity and reads the
//! rest in pages. A total is the length of the whole list, counted before it is cut, and
//! is the one on the entity's node. Links are those the map's filters draw (issue 168), so
//! with a filter set their total can be less.

use std::cmp::Reverse;
use std::collections::HashSet;

use anyhow::{Result, ensure};
use intake::Intake;
use kernel::nouns::Time;
use scoring::ledger::Ledger;
use serde::Serialize;
use serde_json::{Value, json};

use super::detail::{recent, subject};
use super::join::Join;
use super::{CAPS, Linked, Model, State, decisions, forecasts, promises};
use crate::Shared;
use crate::views::ledger::{asked, said};

/// Each type, in the order the map draws them, and the order its list says it is in. The
/// words are short, so a card has room for all of them beside "Show all".
const TYPES: [(&str, &str); 7] = [
    ("records", "newest first"),
    ("statements", "most confident first"),
    ("links", "strongest first"),
    ("topics", "most records first"),
    ("decisions", "newest first"),
    ("promises", "due soonest first"),
    ("forecasts", "newest first"),
];

/// One page of one type, from 1.
pub struct Wanted {
    pub kind: String,
    pub page: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Attached {
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// The order of the list, in the words the screen shows.
    pub sorted: &'static str,
    /// All there are, however many `items` has.
    pub total: usize,
    pub items: Vec<Value>,
    /// The same window over active neighbours, only when hiding quiet ones changes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<ActiveLinks>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ActiveLinks {
    pub total: usize,
    pub items: Vec<Value>,
}

/// The part of a list to send.
struct Window {
    from: usize,
    most: usize,
}

impl Window {
    fn of<T>(&self, all: &[T], show: impl Fn(&T) -> Value) -> (usize, Vec<Value>) {
        let items = all.iter().skip(self.from).take(self.most).map(show);
        (all.len(), items.collect())
    }
}

/// The links you gave a strength, by it. Then those you gave none, then those only seen:
/// the ones with the most records together, then those with the most in common. Of two as
/// strong, the one to what matters more: `place` is its rank.
fn strongest_first(l: &Linked, place: usize) -> (usize, Reverse<(usize, usize)>, usize) {
    let seen = l.known == super::Known::Observed;
    let known = match (l.known, l.strength.as_deref()) {
        (super::Known::Observed, _) => 4,
        (_, Some("strong")) => 0,
        (_, Some("medium")) => 1,
        (_, Some("weak")) => 2,
        _ => 3,
    };
    (
        known,
        Reverse(if seen { l.weight() } else { (0, 0) }),
        place,
    )
}

impl<'a> Model<'a> {
    /// Every type with its first few items, or one page of one type. `statements` is the
    /// whole list the details beside the map show, which reads memory and the packs' models.
    pub fn attached(
        &self,
        s: &Shared,
        i: &'a Intake<'_>,
        id: &str,
        statements: &[Value],
        page: Option<&Wanted>,
    ) -> Result<Vec<Attached>> {
        ensure!(page.is_none_or(|p| p.page > 0), "Pages start at 1");
        let (db, now) = (s.db(), s.now());
        let join = Join::new(i);
        let window = page.map_or(
            Window {
                from: 0,
                most: CAPS.attached,
            },
            |p| Window {
                from: (p.page - 1).saturating_mul(CAPS.page),
                most: CAPS.page,
            },
        );
        let mut out = vec![];
        for (kind, sorted) in TYPES {
            if page.is_some_and(|p| p.kind != kind) {
                continue;
            }
            let mut active = None;
            let (total, items) = match kind {
                "records" => window.of(&self.records_of(id, None), |(e, part)| {
                    // The last thing said in it, when it has more than one line.
                    json!(recent(i, e, part, subject(e)).first())
                }),
                "statements" => window.of(statements, Value::clone),
                "links" => {
                    let mut links = self.links_of(i, id);
                    // A list read in pages is filtered before it is cut.
                    links.retain(|l| l.drawn);
                    links.sort_by_key(|l| strongest_first(l, self.standing[&l.id].1));
                    let all = window.of(&links, |l| json!(l));
                    let quiet: HashSet<_> = self
                        .map
                        .nodes
                        .iter()
                        .filter(|n| n.state == State::Quiet)
                        .map(|n| n.id.as_str())
                        .collect();
                    links.retain(|l| !quiet.contains(l.id.as_str()));
                    if links.len() != all.0 {
                        let (total, items) = window.of(&links, |l| json!(l));
                        active = Some(ActiveLinks { total, items });
                    }
                    all
                }
                "topics" => window.of(&self.topics_of(id), |t| json!(t)),
                "decisions" => {
                    let mut open = of(id, decisions(s, i, &join, now)?);
                    open.sort_by_key(|d| Reverse(d.raised_at));
                    window.of(&open, |d| {
                        json!({"id":d.id,"text":d.text,"at":d.raised_at.to_string(),"simulated":d.job.is_some()})
                    })
                }
                "promises" => {
                    let mut open = of(id, promises(s, &join)?);
                    open.sort_by_key(|p| p.due.unwrap_or(Time::LATEST));
                    window.of(&open, |p| {
                        json!({"id":p.id,"way":if p.owner.is_you(){"you_owe"}else{"owed_to_you"},"what":p.what,
                            "sentence":p.sentence,"due":p.due.map(|t|t.to_string()),"source":p.source,"at":p.found_at.to_string()})
                    })
                }
                _ => {
                    let ledger = Ledger::read(db, now)?;
                    let mut open = of(id, forecasts(&ledger, &join));
                    open.sort_by_key(|f| Reverse(f.committed_at));
                    let world = i.world();
                    window.of(&open, |f| {
                        json!({"id":f.id,"text":asked(&world,&f.question),"said":said(&f.distribution,&f.question.answer).0,
                            "at":f.committed_at.to_string(),"due":f.question.due.to_string()})
                    })
                }
            };
            out.push(Attached {
                kind,
                sorted,
                total,
                items,
                active,
            });
        }
        ensure!(!out.is_empty(), "Nothing of that type is attached");
        Ok(out)
    }
}

fn of<T>(id: &str, all: Vec<(&str, T)>) -> Vec<T> {
    let its = all.into_iter().filter(|(about, _)| *about == id);
    its.map(|(_, x)| x).collect()
}
