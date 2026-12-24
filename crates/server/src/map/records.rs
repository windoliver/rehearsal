//! The records behind one entity, newest first: a page of them, and the threads, files
//! and links they name (issue 166). They are the records its node counts. A place is text
//! from a record: nothing here opens, fetches or follows one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use intake::Intake;
use intake::identifiers;
use kernel::nouns::{Event, Value};
use kernel::schema::records::{DOCUMENT, MESSAGE};
use serde::Serialize;

use super::detail::{Recent, excerpt, recent, setting, subject, text};
use super::join::{Join, Part};
use super::{CAPS, Model, took_place};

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

/// The names of the pictures sent with a record.
pub(super) fn images(e: &Event) -> HashSet<String> {
    let picture = |a: &serde_json::Value| {
        let media = a["media_type"].as_str().unwrap_or_default();
        media.starts_with("image/")
    };
    let pictures = attachments(e).into_iter().filter(picture);
    pictures
        .filter_map(|a| Some(a["name"].as_str()?.trim().to_owned()))
        .collect()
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

pub(super) fn files(e: &Event) -> impl Iterator<Item = String> {
    identifiers::files(e).map(|f| excerpt(&f, 200))
}

/// The order of a list of records, by when each happened.
pub(super) fn newest_first(a: &Event, b: &Event) -> std::cmp::Ordering {
    (took_place(b), &b.id).cmp(&(took_place(a), &a.id))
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
                    at: super::when(e),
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

    fn newest(self) -> PlaceList {
        let total = self.places.len();
        let mut items = self.places;
        items.truncate(CAPS.places);
        PlaceList { total, items }
    }
}

pub(super) fn places(records: &[(&Event, &Part<'_>)]) -> Places {
    let (mut threads, mut named, mut linked) =
        (Found::default(), Found::default(), Found::default());
    let same = |name: String| (name.clone(), name);
    for (e, _) in records {
        // A chat is one place, with every thread in it.
        let (thread, unnamed) = match identifiers::chat(e) {
            Some(chat) => (chat, "Unnamed chat"),
            None => (text(e, "thread_id").trim(), "No subject"),
        };
        if !thread.is_empty() {
            let name = Some(setting(e)).filter(|name| !name.is_empty());
            threads.add(e, [(thread.to_owned(), name.unwrap_or(unnamed.into()))]);
        }
        named.add(e, files(e).map(same));
        linked.add(e, identifiers::links(e).map(|url| same(excerpt(&url, 500))));
    }
    Places {
        threads: threads.newest(),
        files: named.newest(),
        links: linked.newest(),
    }
}

impl<'a> Model<'a> {
    /// The records an entity's node counts, newest first.
    pub(super) fn records_of(&self, id: &str) -> Vec<(&'a Event, &Part<'a>)> {
        let mine = self.newest(|n| self.parties[n].get(id));
        mine.into_iter().map(|(_, e, part)| (e, part)).collect()
    }

    /// The records that have a part to show, newest first, with their places.
    fn newest<'s>(
        &'s self,
        part: impl Fn(usize) -> Option<&'s Part<'a>>,
    ) -> Vec<(usize, &'a Event, &'s Part<'a>)> {
        let all = self.records.iter().enumerate();
        let mut out: Vec<_> = all
            .filter_map(|(n, e)| Some((n, e, part(n)?)))
            .filter(|(_, e, _)| !self.is_reading(e))
            .collect();
        out.sort_by(|(_, a, _), (_, b, _)| newest_first(a, b));
        out
    }

    /// The records a link between two entities counts: the ones that name both, and the
    /// ones of either that hold what the two have in common.
    fn behind_both(&self, id: &str, with: &str) -> Vec<(usize, &'a Event, &Part<'a>)> {
        let common = self.both(id, with);
        let close = self.together(id, with).map(|pair| pair.close);
        self.newest(|n| {
            let [mine, theirs] = [id, with].map(|id| self.parties[n].get(id));
            if common.is_some_and(|c| c.records.contains(&n)) {
                return mine.or(theirs);
            }
            let counts = close == Some(self.about.is_close(n)) && !self.again.contains(&n);
            theirs.and(mine).filter(|_| counts)
        })
    }

    /// Who wrote a message, by the name you know them by.
    fn writer(&self, i: &Intake<'_>, join: &Join<'_>, e: &Event) -> Option<String> {
        if e.kind.as_str() != MESSAGE {
            return None;
        }
        if e.fields.get("is_from_self") == Some(&Value::Bool(true)) {
            return Some("You".into());
        }
        let address = privacy::author(e)?;
        let known = join.owner(&address).map(|id| i.profiles[id].name.clone());
        let given = Some(text(e, "sender_name").trim()).filter(|name| !name.is_empty());
        Some(known.or(given.map(str::to_owned)).unwrap_or(address))
    }

    /// One page of an entity's records, or of what is behind a link to another, from 1. A
    /// link has a row for each thing both are on, with the newest record of it. Past the
    /// last page there is nothing.
    pub fn page(&self, i: &Intake<'_>, id: &str, with: Option<&str>, page: usize) -> Result<Page> {
        ensure!(page > 0, "Pages start at 1");
        self.map
            .nodes
            .iter()
            .find(|n| n.id == id)
            .context("No such entity")?;
        let join = Join::new(i);
        let mut rows: Vec<(&Event, &Part, usize, Vec<String>)> = vec![];
        let mut places: HashMap<usize, usize> = HashMap::new();
        let records = match with {
            Some(with) => self.behind_both(id, with),
            None => self.newest(|n| self.parties[n].get(id)),
        };
        for (n, e, part) in records {
            let writer = self.writer(i, &join, e);
            let about = with.map(|_| self.about.of(n).0);
            match about.and_then(|about| places.get(&about)) {
                Some(row) => {
                    let (_, _, records, by) = &mut rows[*row];
                    *records += 1;
                    by.extend(writer.filter(|w| !by.contains(w)));
                }
                None => {
                    places.extend(about.map(|about| (about, rows.len())));
                    rows.push((e, part, 1, writer.into_iter().collect()));
                }
            }
        }
        Page::of(&rows, page, |(e, part, records, by)| {
            let row = recent(i, e, part, subject(e)).into_iter().next()?;
            Some(Recent {
                by: by.clone(),
                records: Some(*records).filter(|n| *n > 1),
                ..row
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use intake::identifiers::addresses;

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
