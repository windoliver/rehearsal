//! The details beside the map (#166): whether an entity is active, what is attached to
//! it, and the places its records point to. They come from the card's own view and the
//! records `connections` matched to the entity, and nothing is stored. A thread, file or
//! link is text from a record: nothing here opens, fetches or follows one.
use super::{
    card::resolve,
    connections::{excerpt, text},
    kind_name,
};
use crate::Shared;
use anyhow::{Context, Result};
use commitments::{Commitments, item::State};
use intake::Intake;
use kernel::nouns::{EntityId, Event, Span, Time, Value as Field};
use scoring::observe::Handles;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// With nothing open and no record for this long, an entity is quiet.
const QUIET_AFTER: Span = Span(60 * 86_400);
const RECENT_DAYS: i64 = 30;
/// How many threads, files or links are named; the rest are a count.
const SHOWN: usize = 5;
/// Records on one page.
const PAGE: usize = 20;

/// Active or quiet as of `now`. With no record and nothing open there is no date to tell by.
fn state(last: Option<Time>, open: bool, now: Time) -> Option<&'static str> {
    match last {
        _ if open => Some("active"),
        Some(last) if now.since(last) <= QUIET_AFTER => Some("active"),
        Some(_) => Some("quiet"),
        None => None,
    }
}

/// The open requests they made of you, and the other open promises between you.
fn open_items(s: &Shared, i: &Intake, id: &EntityId) -> Result<(usize, usize)> {
    let db = s.db();
    if !commitments::present(db)? {
        return Ok((0, 0));
    }
    let asked: BTreeSet<String> = db.read_sql(|c| {
        if !c.table_exists(None, "asks_read")? {
            return Ok(BTreeSet::new());
        }
        c.prepare("SELECT item FROM asks_read WHERE item IS NOT NULL")?
            .query_map([], |r| r.get(0))?
            .collect()
    })?;
    let people = Handles::of_world(&i.world());
    let open = Commitments::open(db)?.between(id, &people)?;
    let (requests, promises): (Vec<_>, Vec<_>) = open
        .iter()
        .filter(|b| b.state == State::Open)
        .partition(|b| asked.contains(&b.item));
    Ok((requests.len(), promises.len()))
}

fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Why it may need attention, in counts. It is not a score, and it rates no one.
fn why(open: [(usize, &str); 3], pointing: usize, recent: usize) -> String {
    let open: Vec<_> = open
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| counted(n, what))
        .collect();
    let named = match &open[..] {
        [] => "Nothing open names it".to_owned(),
        [one] => format!("Named in {one}"),
        [first @ .., last] => format!("Named in {} and {last}", first.join(", ")),
    };
    let pointing = match pointing {
        0 => "No confirmed link points to it".to_owned(),
        1 => "1 confirmed link points to it".to_owned(),
        n => format!("{n} confirmed links point to it"),
    };
    let recent = match recent {
        0 => "No record".to_owned(),
        n => counted(n, "record"),
    };
    format!("{named}. {pointing}. {recent} in the last {RECENT_DAYS} days.")
}

/// Every statement on the card: what it says someone does, most confident first, then
/// how its parts are modelled, which carry no date.
fn statements(card: &Value) -> Vec<Value> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut rows = list(&card["panels"]["beliefs"]["data"]["rows"]);
    rows.sort_by(|a, b| {
        let confidence = |v: &Value| v["confidence"].as_f64().unwrap_or_default();
        confidence(b)
            .total_cmp(&confidence(a))
            .then_with(|| b["lastSeen"].as_str().cmp(&a["lastSeen"].as_str()))
    });
    rows.iter()
        .map(|r| {
            json!({"when":r["when"],"then":r["then"],"grounding":r["grounding"],"at":r["lastSeen"],
                "basis":format!("{} · {} · {:.0}% confidence",
                    r["evidence"].as_str().unwrap_or_default(),
                    r["state"]["text"].as_str().unwrap_or_default(),
                    100. * r["confidence"].as_f64().unwrap_or_default())})
        })
        .chain(
            list(&card["modelled"])
                .iter()
                // The card's placeholder when nothing is modelled.
                .filter(|m| m["part"] != "Behaviour")
                .map(|m| json!({"then":m["part"],"grounding":m["grounding"]})),
        )
        .collect()
}

fn source(e: &Event) -> String {
    intake::sources(e)
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ")
}

/// A subject without the marks a reply or a forward adds.
fn subject(e: &Event) -> &str {
    let mut s = text(e, "subject").trim();
    while let Some((mark, rest)) = s.split_once(':')
        && matches!(mark.to_ascii_lowercase().as_str(), "re" | "fw" | "fwd")
    {
        s = rest.trim_start();
    }
    s
}

/// The web addresses a text states, as it has them. An address is ASCII, so it ends at
/// the first character that is not, or that no address holds. A full stop or bracket
/// that closes the sentence around it is not part of it.
fn addresses(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| !c.is_ascii_graphic() || "<>\"`{}|\\^[]".contains(c))
            .unwrap_or(tail.len());
        let mut url = &tail[..end];
        loop {
            let cut = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
            let cut = match cut.strip_suffix(')') {
                Some(open) if cut.matches('(').count() < cut.matches(')').count() => open,
                _ => cut,
            };
            if cut == url {
                break;
            }
            url = cut;
        }
        if ["http://", "https://"].iter().any(|scheme| {
            url.strip_prefix(scheme)
                .is_some_and(|host| !host.is_empty())
        }) {
            out.push(url);
        }
        rest = &tail[end..];
    }
    out
}

fn files(e: &Event) -> Vec<String> {
    let mut names: Vec<String> = serde_json::from_str::<Vec<Value>>(text(e, "attachments"))
        .unwrap_or_default()
        .iter()
        .filter_map(|a| a["name"].as_str().map(str::to_owned))
        .collect();
    if e.kind.as_str() == "document" && text(e, "title") != "pasted text" {
        names.push(text(e, "title").to_owned());
    }
    names
}

#[derive(Default)]
struct Place {
    name: String,
    at: String,
    source: String,
    records: usize,
}

/// Places by key, in the order of the newest record that names each.
#[derive(Default)]
struct Places {
    index: BTreeMap<(String, String), usize>,
    found: Vec<Place>,
}

impl Places {
    /// `e` names these places. Records come newest first, so the first sets the date.
    fn add(&mut self, e: &Event, places: impl IntoIterator<Item = (String, String)>) {
        let source = source(e);
        for (key, name) in places.into_iter().collect::<BTreeMap<_, _>>() {
            let at = *self.index.entry((source.clone(), key)).or_insert_with(|| {
                self.found.push(Place {
                    at: e.at.to_string(),
                    source: source.clone(),
                    ..Place::default()
                });
                self.found.len() - 1
            });
            let place = &mut self.found[at];
            place.records += 1;
            if place.name.is_empty() {
                place.name = name;
            }
        }
    }

    fn shown(&self, unnamed: &str) -> Value {
        let items: Vec<_> = self
            .found
            .iter()
            .take(SHOWN)
            .map(|p| {
                let name = if p.name.is_empty() { unnamed } else { &p.name };
                json!({"name":name,"at":p.at,"source":p.source,"records":p.records})
            })
            .collect();
        json!({"total":self.found.len(),"items":items})
    }
}

fn more(records: &[&Event]) -> Value {
    let (mut threads, mut named, mut links) =
        (Places::default(), Places::default(), Places::default());
    for e in records {
        let thread = text(e, "thread_id").trim();
        if !thread.is_empty() {
            threads.add(e, [(thread.to_owned(), excerpt(subject(e), 100))]);
        }
        let same = |name: String| (name.clone(), name);
        named.add(
            e,
            files(e)
                .iter()
                .map(|name| excerpt(name, 200))
                .filter(|name| !name.is_empty())
                .map(same),
        );
        links.add(
            e,
            ["body_text", "location"]
                .iter()
                .flat_map(|field| addresses(text(e, field)))
                .map(|url| same(excerpt(url, 500))),
        );
    }
    json!({"threads":threads.shown("No subject"),"files":named.shown("No name"),"links":links.shown("No address")})
}

/// The details of one entity, from its card, its overview and its records, newest first.
pub(super) fn of(
    s: &Shared,
    i: &Intake,
    id: &EntityId,
    card: &Value,
    overview: &Value,
    records: &[&Event],
    questions: usize,
) -> Result<Value> {
    let now = s.now();
    let (requests, promises) = open_items(s, i, id)?;
    let statements = statements(card);
    let links = overview["links"].as_array().map_or(&[][..], Vec::as_slice);
    let pointing = links
        .iter()
        .filter(|l| l["incoming"] == true && l["observed"] == false)
        .count();
    let recent = records
        .iter()
        .filter(|e| e.at <= now && now.since(e.at) <= Span(RECENT_DAYS * 86_400))
        .count();
    let last = records.first().map(|e| e.at);
    Ok(json!({
        "state": state(last, questions + requests + promises > 0, now),
        "last": last.map(|t| t.to_string()),
        "why": why(
            [(questions, "open question"), (requests, "open request"), (promises, "open promise")],
            pointing,
            recent,
        ),
        "totals": {"records":records.len(),"statements":statements.len(),"links":links.len(),
            "questions":questions,"requests":requests,"promises":promises},
        "statements": statements,
        "more": more(records),
    }))
}

fn what(e: &Event) -> String {
    match e.kind.as_str() {
        "message" if e.fields.get("is_from_self") == Some(&Field::Bool(true)) => {
            "Sent message".into()
        }
        "message" => "Received message".into(),
        "event" => "Calendar event".into(),
        "document" if !intake::transcript::speakers(e).is_empty() => "Transcript".into(),
        other => {
            let name = kind_name(other).replace('_', " ");
            let mut rest = name.chars();
            rest.next()
                .map(|c| c.to_uppercase().collect::<String>() + rest.as_str())
                .unwrap_or_else(|| "Record".into())
        }
    }
}

/// One page of an entity's records, newest first. `query` is `page=N`, from 1.
pub(super) fn records(i: &Intake, entity: &str, query: Option<&str>) -> Result<Value> {
    let page: usize =
        match query.and_then(|q| q.split('&').find_map(|p| p.strip_prefix("page="))) {
            Some(n) => n.parse().context("page takes a whole number")?,
            None => 1,
        }
        .max(1);
    let id = resolve(i, entity)?.entity.id.as_str();
    let all = i.records()?;
    let (_, named) = super::connections::overview(i, &all, Some(id));
    let items: Vec<_> = named
        .iter()
        .skip((page - 1).saturating_mul(PAGE))
        .take(PAGE)
        .map(|e| {
            let title = ["subject", "title", "counterparty", "body_text"]
                .iter()
                .map(|field| excerpt(text(e, field), 100))
                .find(|s| !s.is_empty())
                .unwrap_or_else(|| "No text in this record".into());
            json!({"at":e.at.to_string(),"source":source(e),"what":what(e),"title":title})
        })
        .collect();
    Ok(json!({"total":named.len(),"page":page,"pages":named.len().div_ceil(PAGE),"items":items}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_ends_where_the_sentence_around_it_goes_on() {
        for (text, expected) in [
            ("See https://a.test/x.", vec!["https://a.test/x"]),
            ("(https://a.test/x)", vec!["https://a.test/x"]),
            (
                "https://a.test/w_(b) and http://b.test?",
                vec!["https://a.test/w_(b)", "http://b.test"],
            ),
            (
                "[https://a.test](https://a.test/y)",
                vec!["https://a.test", "https://a.test/y"],
            ),
            ("<https://a.test/x|the map>", vec!["https://a.test/x"]),
            ("请看https://a.test/x。谢谢", vec!["https://a.test/x"]),
            ("https:// and http are not addresses", vec![]),
        ] {
            assert_eq!(addresses(text), expected, "{text}");
        }
    }
}
