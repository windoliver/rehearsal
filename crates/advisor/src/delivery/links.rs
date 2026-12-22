//! Links between action items and situations (Build 8; design §04 "Action item").
//!
//! - The first step of a choice you took becomes an action item (package 4.4): yours,
//!   to the situation's subject, due by the situation's deadline. "Do nothing" has no
//!   first step. You said so in the app, so the item is confirmed. It waits until the
//!   choice can no longer be undone.
//! - An item that is late or at risk raises a situation, once: the app's reading of it
//!   is stored as one observed event that names the person it is with, and a trigger
//!   template per kind of entity raises the situation from it through the advisor's own
//!   pass (package 4.2), with the choices that kind's situations open. When the item
//!   ends, a second event closes the loop, so an open situation closes by itself.

use std::collections::{BTreeMap, BTreeSet};

use commitments::extract::FoundKind;
use commitments::records::{Author, Record};
use commitments::{Commitments, Extraction, Found, Item, Party, People, State as ItemState};
use kernel::engine::World;
use kernel::nouns::{ChoiceTemplateId, EntityId, Event, EventType, Span, Time, Value};
use kernel::questions::Predicate;
use scoring::calendar::WorkingHours;
use serde::Serialize;

use super::{Delivery, clock, tables};
use crate::situations::{APP_READING, APP_SOURCE, Advisor, Error, Passed, Result, TOOK, UNDO_FOR};
use crate::triggers::{self, Raises, Template};

/// The app's reading that an item is late or at risk.
pub const ITEM_DUE: &str = "delivery/item_due";
/// The app's reading that an item it raised a situation for has ended.
pub const ITEM_ENDED: &str = "delivery/item_ended";
/// How long after an item's reading its situation is raised, unless the item ends first.
pub const ITEM_WITHIN: Span = Span(60);
/// The label of the action items made from a choice's first step.
pub const FIRST_STEP: &str = "advisor/first_step";

/// What linking did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Linked {
    /// Action items made from the first step of a choice you took.
    pub items: Vec<String>,
    /// Items late or at risk, read once each.
    pub due: Vec<String>,
    /// Items read as due that have ended.
    pub ended: Vec<String>,
    #[serde(skip)]
    pub passed: Passed,
}

/// The trigger templates that raise a situation from an item's reading: one for each
/// kind of entity the packs raise situations about, with the choices and questions of
/// the first such template.
pub fn item_templates(templates: &[Template]) -> Vec<Template> {
    let mut out: Vec<Template> = Vec::new();
    for t in templates.iter().filter(|t| t.raises == Raises::Situation) {
        if out.iter().any(|o| o.about == t.about) {
            continue;
        }
        out.push(Template {
            trigger: format!("{ITEM_DUE}:{}", t.about),
            about: t.about.clone(),
            text: "an action item with them is late or at risk".into(),
            after: EventType::new(ITEM_DUE),
            within: ITEM_WITHIN,
            fires_unless: Predicate::EventBy {
                event: EventType::new(ITEM_ENDED),
            },
            raises: Raises::Situation,
            opens: t.opens.clone(),
            weights: t.weights.clone(),
            decide_within: t.decide_within,
        });
    }
    out
}

/// The people a world knows, by their entity id.
struct InWorld<'w>(&'w World);

impl People for InWorld<'_> {
    fn entity(&self, handle: &str) -> Option<EntityId> {
        let id = EntityId::new(handle);
        self.0.entities.contains_key(&id).then_some(id)
    }
}

fn store(e: impl std::fmt::Display) -> Error {
    Error::Store(e.to_string())
}

/// The person an item is with: whom you owe, or who owes you.
fn counterpart(item: &Item) -> Option<&EntityId> {
    match (&item.owner, &item.to) {
        (Party::You, other) | (other, Party::You) => other.entity(),
        _ => None,
    }
}

impl Delivery<'_> {
    /// Make the first steps of choices you took into action items, read late and at-risk
    /// items once each, then run the advisor's pass with the item templates added to the
    /// packs' own, so a situation is raised from an item's reading.
    pub fn link(&self, templates: &[Template], hours: &WorkingHours, now: Time) -> Result<Linked> {
        let mut out = Linked::default();
        let mut all = templates.to_vec();
        all.extend(item_templates(templates));
        let mut advisor = Advisor::new(self.db(), self.world(), all)?;
        if let Some(named) = self.identifiers {
            advisor = advisor.with_identifiers(named);
        }
        self.first_steps(&advisor, now, &mut out)?;
        self.items_due(hours, now, &mut out)?;
        out.passed = advisor.pass(now)?;
        Ok(out)
    }

    /// The first step of each choice you took, as an action item, once, after the ten
    /// minutes in which it can be undone (#268).
    fn first_steps(&self, advisor: &Advisor<'_>, now: Time, out: &mut Linked) -> Result<()> {
        let decisions: Vec<_> = advisor
            .decisions()?
            .into_iter()
            .filter(|d| d.by == "you" && d.choice.is_some() && d.at.plus(UNDO_FOR) < now)
            .collect();
        if decisions.is_empty() {
            return Ok(());
        }
        let (events, _) = triggers::observed(self.db(), now)?;
        let commitments = Commitments::open(self.db()).map_err(store)?;
        let people = InWorld(self.world());
        for d in decisions {
            let key = format!("step:{}", d.situation);
            if tables::link(self.db(), &key)?.is_some() {
                continue;
            }
            let s = advisor.situation(&d.situation)?;
            let choice = ChoiceTemplateId::new(d.choice.as_deref().unwrap_or_default());
            let first = self
                .world()
                .schema
                .choices
                .get(&choice)
                .filter(|c| !matches!(c.change, kernel::nouns::Change::Nothing));
            let took = events.iter().find(|e| {
                e.kind.as_str() == TOOK
                    && e.fields.get("situation").and_then(Value::as_text) == Some(s.id.as_str())
            });
            let (Some(c), Some(took)) = (first, took) else {
                // "Do nothing" has no first step; a choice the world no longer has
                // cannot be read.
                tables::put_link(
                    self.db(),
                    &key,
                    &tables::Link {
                        item: String::new(),
                        situation: Some(s.id.clone()),
                        event: None,
                        ended_event: None,
                    },
                    now,
                )?;
                continue;
            };
            let drafted = s.choices.iter().find(|d| d.choice == choice);
            let words = drafted.map_or(c.about.as_str(), |d| d.words());
            let record = Record {
                seq: 0,
                event: took.clone(),
                source: APP_SOURCE.into(),
                thread: s.thread.clone(),
                author: Author::You,
                to: vec![s.subject.as_str().to_owned()],
                text: words.to_owned(),
            };
            let step = Found {
                sentence: words.to_owned(),
                what: words.to_owned(),
                owner: "author".into(),
                to: "recipient".into(),
                due: Some(s.deadline.to_string()),
                kind: FoundKind::Other,
                confidence: 1.0,
                same_as: None,
            };
            let extraction = Extraction {
                found: vec![step],
                label: FIRST_STEP.into(),
            };
            let applied = commitments
                .apply(&record, &extraction, &people, now)
                .map_err(store)?;
            let item = applied.items.first().cloned().unwrap_or_default();
            if !item.is_empty() {
                let made = commitments
                    .all()
                    .map_err(store)?
                    .into_iter()
                    .find(|i| i.id == item);
                if made.is_some_and(|i| i.state == ItemState::Maybe) {
                    commitments
                        .confirm(&item, None, &people, now)
                        .map_err(store)?;
                }
                out.items.push(item.clone());
            }
            tables::put_link(
                self.db(),
                &key,
                &tables::Link {
                    item,
                    situation: Some(s.id.clone()),
                    event: Some(took.id.as_str().to_owned()),
                    ended_event: None,
                },
                now,
            )?;
        }
        Ok(())
    }

    /// Read each late or at-risk item once, and each such item that ended once.
    fn items_due(&self, hours: &WorkingHours, now: Time, out: &mut Linked) -> Result<()> {
        if !commitments::present(self.db()).map_err(store)? {
            return Ok(());
        }
        let commitments = Commitments::open(self.db()).map_err(store)?;
        for item in commitments.all().map_err(store)? {
            let key = format!("due:{}", item.id);
            let Some(with) = counterpart(&item)
                .filter(|e| self.world().entities.contains_key(*e))
                .cloned()
            else {
                continue;
            };
            match tables::link(self.db(), &key)? {
                None => {
                    if item.state != ItemState::Open {
                        continue;
                    }
                    let shown = commitments.shown(item.clone(), hours, now).map_err(store)?;
                    if !(shown.late || shown.at_risk) {
                        continue;
                    }
                    let how = if shown.late { "late" } else { "at_risk" };
                    let e = self.read_item(ITEM_DUE, &item.id, &with, how, now)?;
                    tables::put_link(
                        self.db(),
                        &key,
                        &tables::Link {
                            item: item.id.clone(),
                            situation: None,
                            event: Some(e.id.as_str().to_owned()),
                            ended_event: None,
                        },
                        now,
                    )?;
                    out.due.push(item.id);
                }
                Some(mut l) => {
                    let ended = !matches!(item.state, ItemState::Open | ItemState::Maybe);
                    if !ended || l.ended_event.is_some() {
                        continue;
                    }
                    let e = self.read_item(ITEM_ENDED, &item.id, &with, item.state.name(), now)?;
                    l.ended_event = Some(e.id.as_str().to_owned());
                    tables::put_link(self.db(), &key, &l, now)?;
                    out.ended.push(item.id);
                }
            }
        }
        Ok(())
    }

    /// The app's reading of an item, in the observed log. It names the person, the item
    /// and how it stands; no text of the item's record.
    fn read_item(
        &self,
        kind: &str,
        item: &str,
        with: &EntityId,
        how: &str,
        now: Time,
    ) -> Result<Event> {
        let mut fields = BTreeMap::new();
        fields.insert("source".to_owned(), Value::Text(APP_READING.into()));
        fields.insert("item".to_owned(), Value::Text(item.to_owned()));
        fields.insert("how".to_owned(), Value::Text(how.to_owned()));
        self.append(kind, vec![with.clone()], fields, now)
    }
}

/// The readings of items due within a day of `now`, or late: a situation they raise
/// does not count toward the daily limit.
pub(super) fn items_due_soon(d: &Delivery<'_>, now: Time) -> Result<BTreeSet<String>> {
    let links = tables::links(d.db(), "due:")?;
    if links.is_empty() {
        return Ok(BTreeSet::new());
    }
    let items: BTreeMap<String, Item> = Commitments::open(d.db())
        .and_then(|c| c.all())
        .map_err(store)?
        .into_iter()
        .map(|i| (i.id.clone(), i))
        .collect();
    Ok(links
        .into_iter()
        .filter(|(_, l)| {
            items
                .get(&l.item)
                .and_then(|i| i.due)
                .is_some_and(|due| due.0 - now.0 <= clock::DAY.0)
        })
        .filter_map(|(_, l)| l.event)
        .collect())
}
