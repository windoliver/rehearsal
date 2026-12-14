//! What is attached to one entity, by type (#165): the total of each type, the order of
//! its list, and the first few. The map draws these around the entity and reads the rest
//! in pages. The totals are counted here, before a list is cut.
//!
//! It reads what the card reads: the records, topics and links the overview matched, the
//! card's own statements, the open questions behind its decision, the items between you,
//! and the forecasts in its track record.
use super::connections::{Matched, Seen};
use crate::views::ledger as words;
use anyhow::{Result, ensure};
use commitments::{Commitments, State};
use kernel::engine::World;
use kernel::ledger::{Forecast, Resolved};
use kernel::nouns::{EntityId, Time};
use scoring::ledger::{Ledger, is_live, void_named};
use serde_json::{Value, json};
use std::cmp::Reverse;
use store::Db;

/// A type of attachment, the order its list says it is in, and how many the map draws
/// before "Show all".
struct Type(&'static str, &'static str, usize);

const RECORDS: Type = Type("records", "newest first", 3);
const STATEMENTS: Type = Type("statements", "newest first, undated last", 3);
const LINKS: Type = Type("links", "strongest first, shared last", 3);
const TOPICS: Type = Type("topics", "most records first", 3);
const QUESTIONS: Type = Type("questions", "newest first", 3);
const PROMISES: Type = Type("promises", "due soonest first", 3);
const FORECASTS: Type = Type("forecasts", "newest first", 3);

/// The most items one page of "Show all" carries.
const PAGE: usize = 100;

/// One page of one type, from 0.
pub(super) struct Page {
    pub(super) kind: String,
    pub(super) number: usize,
}

/// The entity, and what the card has already read about it.
pub(super) struct Source<'a> {
    pub(super) db: &'a Db,
    pub(super) world: &'a World,
    pub(super) entity: &'a EntityId,
    pub(super) card: &'a Value,
    /// Its open questions, newest first.
    pub(super) questions: Vec<Value>,
    pub(super) ledger: &'a Ledger,
}

/// Every type with its first few items, or one page of one type.
pub(super) fn groups(s: Source<'_>, found: Matched<'_>, page: Option<Page>) -> Result<Vec<Value>> {
    let mut out = vec![];
    let page = page.as_ref();
    add(&mut out, page, RECORDS, &found.records, Seen::show);
    add(
        &mut out,
        page,
        STATEMENTS,
        &statements(s.card),
        Value::clone,
    );
    add(&mut out, page, LINKS, &found.links, Value::clone);
    add(&mut out, page, TOPICS, &found.topics, Value::clone);
    add(&mut out, page, QUESTIONS, &s.questions, Value::clone);
    add(&mut out, page, PROMISES, &promises(&s)?, Value::clone);
    let forecasts: Vec<&Forecast> = forecasts(&s);
    add(&mut out, page, FORECASTS, &forecasts, |f| {
        let status = match s.ledger.current(&f.id).map(|row| &row.found) {
            None => "Open".into(),
            Some(Resolved::Value(v)) => format!("Found {v}"),
            Some(Resolved::Void(why)) => format!("Void, {}", void_named(why)),
        };
        json!({"id":f.id,"text":words::asked(s.world, &f.question),"said":words::said(&f.distribution, &f.question.answer).0,
            "at":f.committed_at.to_string(),"due":f.question.due.to_string(),"status":status})
    });
    ensure!(!out.is_empty(), "Nothing of that type is attached");
    Ok(out)
}

fn add<T>(
    out: &mut Vec<Value>,
    page: Option<&Page>,
    Type(kind, order, cap): Type,
    all: &[T],
    show: impl Fn(&T) -> Value,
) {
    let (from, most) = match page {
        None => (0, cap),
        Some(p) if p.kind == kind => (p.number.saturating_mul(PAGE), PAGE),
        Some(_) => return,
    };
    let items: Vec<Value> = all.iter().skip(from).take(most).map(show).collect();
    let mut group = json!({"type":kind,"order":order,"total":all.len(),"items":items});
    if page.is_some() {
        group["from"] = json!(from);
    }
    out.push(group);
}

/// The card's belief rows, then its modelled parts, which carry no date.
fn statements(card: &Value) -> Vec<Value> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut beliefs = list(&card["panels"]["beliefs"]["data"]["rows"]);
    beliefs.sort_by_key(|b| Reverse(b["lastSeen"].as_str().unwrap_or_default().to_owned()));
    beliefs
        .into_iter()
        .map(|b| json!({"belief":b}))
        .chain(
            list(&card["modelled"])
                .into_iter()
                .filter(|m| *m != super::card::unmodelled())
                .map(|m| json!({"part":m["part"],"grounding":m["grounding"]})),
        )
        .collect()
}

/// The open items between you and the entity, both ways. One still in "maybe" is not a
/// promise yet. An ask read off a message is an item you owe, so it is listed once.
fn promises(s: &Source<'_>) -> Result<Vec<Value>> {
    if !commitments::present(s.db)? {
        return Ok(vec![]);
    }
    let items = Commitments::open(s.db)?;
    let people = crate::commitments_routes::people(s.db);
    let mut open = items.between(s.entity, &*people)?;
    open.retain(|b| b.state == State::Open);
    open.sort_by_key(|b| b.due.unwrap_or(Time::LATEST));
    open.into_iter()
        .map(|b| {
            let item = items.item(&b.item)?;
            Ok(json!({"id":b.item,"way":b.way,"what":b.what,"sentence":b.sentence,"due":b.due.map(|t|t.to_string()),
                "source":item.as_ref().map(|i|&i.source),"at":item.as_ref().map(|i|i.found_at.to_string())}))
        })
        .collect()
}

/// The forecasts the card's track record counts.
fn forecasts<'a>(s: &Source<'a>) -> Vec<&'a Forecast> {
    let mut all: Vec<&Forecast> = s
        .ledger
        .forecasts()
        .iter()
        .rev()
        .filter(|f| is_live(f) && f.question.subject == *s.entity)
        .collect();
    all.sort_by_key(|f| Reverse(f.committed_at));
    all
}
