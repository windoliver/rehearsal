//! What the people you know say they are working on, each in their own words with the
//! message that says it. A plain rule finds it in their newest report, and your agent can
//! hand in what a record says of somebody (see [`intake::things`]). Nothing is worked out:
//! without such words there is nothing to show.
//!
//! It is for your own screen, as the facts beside it are.

use super::citation::{self, standing};
use super::*;
use advisor::situations::doing::{self, CHINESE_REPORT, REPORT};
use intake::Intake;
use jiff::tz::TimeZone;
use kernel::nouns::{Event, Span, Value as Field};
use scoring::observe::{Automated, Handles};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// How far back a message that tells of it is read. Older work may be over.
const TOLD: Span = Span(45 * 86_400);

/// Words of a report, with the day in them that was ahead then and has passed since.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Line {
    pub what: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passed: Option<String>,
}

/// One thing somebody works on.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Item {
    #[serde(flatten)]
    pub line: Line,
    /// What they say of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub under: Vec<Line>,
    /// Whom their report names as its owner, when it is not them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// That owner is you, so it is no work of theirs.
    #[serde(skip)]
    pub yours: bool,
    /// The sentence behind it, when `what` is a part of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    pub at: Time,
    pub source: Value,
    /// What an agent handed in, for you to take back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
}

/// What each of `people` works on. What their report gives to you is left out.
pub(crate) fn of(
    s: &Shared,
    w: &World,
    i: &Intake,
    people: &BTreeSet<&EntityId>,
) -> Result<BTreeMap<EntityId, Vec<Item>>> {
    let mut found = told(s, w, i, people)?;
    for items in found.values_mut() {
        items.retain(|i| !i.yours);
    }
    found.retain(|_, items| !items.is_empty());
    Ok(found)
}

/// The same, with what their report gives to you.
pub(crate) fn told(
    s: &Shared,
    w: &World,
    i: &Intake,
    people: &BTreeSet<&EntityId>,
) -> Result<BTreeMap<EntityId, Vec<Item>>> {
    let mut found = said(s, w, people)?;
    let zone = TimeZone::system();
    for (person, said) in i.doing()? {
        let id = EntityId::new(person);
        if !people.contains(&id) || said.said.at.0 < s.now().0 - TOLD.0 {
            continue;
        }
        let items = found.entry(id).or_default();
        // The report has it already.
        let known = said.said.status.to_lowercase();
        let says = |l: &Line| l.what.to_lowercase().contains(&known);
        if items
            .iter()
            .any(|i| says(&i.line) || i.under.iter().any(says))
        {
            continue;
        }
        items.push(Item {
            draft: Some(said.id()),
            source: json!({"at":said.said.at,"source":said.said.source,"record":said.record}),
            line: line(said.said.status, said.said.at, s.now(), &zone),
            under: vec![],
            owner: None,
            yours: false,
            at: said.said.at,
            quote: Some(said.quote),
        });
    }
    for items in found.values_mut() {
        items.truncate(doing::MOST);
    }
    Ok(found)
}

fn line(what: String, said: Time, now: Time, zone: &TimeZone) -> Line {
    let passed = doing::passed(&what, said, now, zone).map(|d| d.to_string());
    Line { what, passed }
}

/// The names and the addresses your own messages carry.
#[derive(Default)]
struct You {
    names: Vec<String>,
    addresses: Vec<String>,
}

impl You {
    fn read(db: &store::Db) -> Result<You> {
        let all = |field: &str| {
            db.read_sql(|c| {
                c.prepare(&format!(
                    "SELECT DISTINCT json_extract(fields, '$.{field}') FROM observed
                     WHERE type='message' AND erased=0
                       AND json_extract(fields, '$.is_from_self')=1
                       AND json_extract(fields, '$.{field}') IS NOT NULL"
                ))?
                .query_map([], |r| r.get(0))?
                .collect()
            })
        };
        Ok(You {
            names: all("sender_name")?,
            addresses: all("sender_id")?,
        })
    }

    /// Some sources give no name with what you sent. Your address stands in for it then.
    fn is(&self, owner: &str) -> bool {
        if self.names.is_empty() {
            return self
                .addresses
                .iter()
                .any(|a| doing::is_address_of(owner, a));
        }
        self.names.iter().any(|n| doing::is_called(owner, n))
    }
}

/// From their own messages: the newest report of each, or else the newest message
/// with a sentence that says it.
fn said(
    s: &Shared,
    w: &World,
    people: &BTreeSet<&EntityId>,
) -> Result<BTreeMap<EntityId, Vec<Item>>> {
    let (db, now) = (s.db(), s.now());
    if people.is_empty() {
        return Ok(BTreeMap::new());
    }
    let english: Vec<String> = REPORT.iter().map(|w| format!("\"{w}\"")).collect();
    // The index does not split Chinese into words.
    let chinese = CHINESE_REPORT
        .iter()
        .chain(&["我在做", "我在忙", "我正在忙"]);
    let chinese: Vec<String> = chinese.map(|w| format!("instr(text, '{w}')>0")).collect();
    let focus = ["focusing on", "focused on"].map(|w| format!("\"{w}\""));
    let english = [english, focus.to_vec()].concat().join(" OR ");
    let rows: Vec<i64> = db.read_sql(|c| {
        c.prepare(&format!(
            "SELECT rowid FROM search WHERE search MATCH ?1
             UNION SELECT rowid FROM search WHERE {} ORDER BY 1 DESC LIMIT 2000",
            chinese.join(" OR ")
        ))?
        .query_map([english], |r| r.get(0))?
        .collect()
    })?;
    let which = format!(
        "o.type='message' AND o.at>={} AND o.at<=?1 AND o.seq IN (SELECT value FROM json_each(?2))",
        now.0 - TOLD.0
    );
    let events = standing(db, &which, json!(rows).to_string(), now)?;
    let handles = Handles::of_world(w);
    let automated = Automated::new(ingest::Senders::open(db)?.overrules()?);
    let mut newest: BTreeMap<EntityId, (bool, Vec<doing::Work>, Event)> = BTreeMap::new();
    for e in events {
        let text = |name: &str| e.fields.get(name).and_then(Field::as_text);
        let sender = text("sender_id").and_then(|handle| handles.owner(handle));
        let Some(person) = sender.filter(|id| people.contains(id)) else {
            continue;
        };
        if automated.is(&e) {
            continue;
        }
        let words = sources::files::words_of(&e).unwrap_or_default();
        let Some(told) = doing::doing(text("subject").unwrap_or_default(), &words) else {
            continue;
        };
        let better = newest
            .get(person)
            .is_none_or(|(report, _, was)| (told.report, e.at) >= (*report, was.at));
        if better {
            newest.insert(person.clone(), (told.report, told.items, e));
        }
    }
    let owned =
        |(_, items, _): &(bool, Vec<doing::Work>, Event)| items.iter().any(|i| i.owner.is_some());
    let you = if newest.values().any(owned) {
        You::read(db)?
    } else {
        You::default()
    };
    let zone = TimeZone::system();
    newest
        .into_iter()
        .map(|(person, (_, items, e))| {
            let mut source = citation::observed(&e);
            let name = situations::display_name(db, w, &person)?;
            source["from"] = json!(name);
            let item = |work: doing::Work| Item {
                line: line(work.what, e.at, now, &zone),
                under: work
                    .under
                    .into_iter()
                    .map(|l| line(l, e.at, now, &zone))
                    .collect(),
                yours: work.owner.as_ref().is_some_and(|o| you.is(o)),
                owner: work.owner.filter(|o| !doing::is_called(o, &name)),
                quote: None,
                at: e.at,
                source: source.clone(),
                draft: None,
            };
            Ok((person, items.into_iter().map(item).collect()))
        })
        .collect()
}
