//! The records behind one entity, newest first: a page of them, and the threads, files
//! and links they name (issue 166). They are the records its node counts. A place is text
//! from a record: nothing here opens, fetches or follows one.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Context, Result, ensure};
use intake::Intake;
use kernel::nouns::{Event, Value};
use kernel::schema::records::DOCUMENT;
use serde::Serialize;

use super::detail::{Recent, enveloped, excerpt, recent, subject, text};
use super::join::Part;
use super::{CAPS, Model};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Page {
    pub total: usize,
    /// From 1.
    pub page: usize,
    pub pages: usize,
    pub items: Vec<Recent>,
}

impl Page {
    /// Page `page` of these, from 1. Past the last one there is nothing.
    pub(super) fn of<T>(
        all: &[T],
        page: usize,
        row: impl Fn(&T) -> Option<Recent>,
    ) -> Result<Page> {
        ensure!(page > 0, "Pages start at 1");
        let from = (page - 1).saturating_mul(CAPS.page);
        Ok(Page {
            total: all.len(),
            page,
            pages: all.len().div_ceil(CAPS.page),
            items: all
                .iter()
                .skip(from)
                .take(CAPS.page)
                .filter_map(row)
                .collect(),
        })
    }
}

/// Where to read more about an entity.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Places {
    pub threads: PlaceList,
    pub files: PlaceList,
    pub links: PlaceList,
}

/// The newest few, and how many there are.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlaceList {
    pub total: usize,
    pub items: Vec<Place>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Place {
    pub name: String,
    /// When the newest record that names it is dated.
    pub at: String,
    pub source: String,
    /// Records that name it.
    pub records: usize,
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
            let bare = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
            let bare = match bare.strip_suffix(')') {
                Some(open) if bare.matches('(').count() < bare.matches(')').count() => open,
                _ => bare,
            };
            if bare == url {
                break;
            }
            url = bare;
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

fn attachments(e: &Event) -> Vec<serde_json::Value> {
    serde_json::from_str(text(e, "attachments")).unwrap_or_default()
}

/// The files attached to these records. An import keeps one it can read as a document
/// too, with the same `raw_ref`.
pub(super) fn attached(records: &[Event]) -> HashSet<String> {
    let files = records.iter().flat_map(attachments);
    files
        .filter_map(|a| a["raw_ref"].as_str().map(str::to_owned))
        .collect()
}

/// Whether a record is the document kept of one of these attached files.
pub(super) fn is_copy(e: &Event, attached: &HashSet<String>) -> bool {
    e.kind.as_str() == DOCUMENT && attached.contains(text(e, "raw_ref"))
}

/// The names of the files attached to a record, and its own if it is one.
pub(super) fn files(e: &Event) -> impl Iterator<Item = String> {
    let own = (e.kind.as_str() == DOCUMENT).then(|| subject(e));
    attachments(e)
        .into_iter()
        .filter_map(|a| a["name"].as_str().map(|name| excerpt(name, 200)))
        .chain(own)
        .filter(|name| !name.is_empty())
}

/// The addresses in what a record says. A thread's id can be one too, but nobody wrote it
/// to be read.
fn links(e: &Event) -> impl Iterator<Item = String> {
    e.fields
        .iter()
        .filter(|(name, _)| name.as_str() != "thread_id" && !enveloped(name))
        .filter_map(|(_, value)| Value::as_text(value))
        .flat_map(addresses)
        .map(|url| excerpt(url, 500))
}

/// Places by key, in the order of the newest record that names each.
#[derive(Default)]
struct Found {
    index: BTreeMap<(String, String), usize>,
    places: Vec<Place>,
}

impl Found {
    /// `e` names these. Records come newest first, so the first one sets the date.
    fn add(&mut self, e: &Event, named: impl IntoIterator<Item = (String, String)>) {
        let source = intake::sources(e).into_iter().next().unwrap_or_default();
        for (key, name) in named.into_iter().collect::<BTreeSet<_>>() {
            let at = *self.index.entry((source.clone(), key)).or_insert_with(|| {
                self.places.push(Place {
                    name: String::new(),
                    at: e.at.to_string(),
                    source: source.clone(),
                    records: 0,
                });
                self.places.len() - 1
            });
            let place = &mut self.places[at];
            place.records += 1;
            if place.name.is_empty() {
                place.name = name;
            }
        }
    }

    fn newest(self, unnamed: &str) -> PlaceList {
        let total = self.places.len();
        let mut items = self.places;
        items.truncate(CAPS.places);
        for place in items.iter_mut().filter(|p| p.name.is_empty()) {
            place.name = unnamed.into();
        }
        PlaceList { total, items }
    }
}

pub(super) fn places(records: &[(&Event, &Part<'_>)]) -> Places {
    let (mut threads, mut named, mut linked) =
        (Found::default(), Found::default(), Found::default());
    let same = |name: String| (name.clone(), name);
    for (e, _) in records {
        let thread = text(e, "thread_id").trim();
        if !thread.is_empty() {
            threads.add(e, [(thread.to_owned(), subject(e))]);
        }
        named.add(e, files(e).map(same));
        linked.add(e, links(e).map(same));
    }
    Places {
        threads: threads.newest("No subject"),
        files: named.newest(""),
        links: linked.newest(""),
    }
}

impl<'a> Model<'a> {
    /// The records an entity's node counts, newest first.
    pub(super) fn records_of(&self, id: &str) -> Vec<(&'a Event, &Part<'a>)> {
        let mut mine: Vec<_> = self
            .records
            .iter()
            .zip(&self.parties)
            .filter_map(|(e, parties)| Some((e, parties.get(id)?)))
            .filter(|(e, _)| self.source_of(e).is_none())
            .collect();
        mine.sort_by(|(a, _), (b, _)| (b.at, &b.id).cmp(&(a.at, &a.id)));
        mine
    }

    /// One page of an entity's records, from 1. Past the last one there is nothing.
    pub fn page(&self, i: &Intake<'_>, id: &str, page: usize) -> Result<Page> {
        self.map
            .nodes
            .iter()
            .find(|n| n.id == id)
            .context("No such entity")?;
        let mine = self.records_of(id);
        Page::of(&mine, page, |(e, part)| {
            recent(i, e, part, subject(e)).into_iter().next()
        })
    }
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
