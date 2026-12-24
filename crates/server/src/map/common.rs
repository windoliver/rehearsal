//! What the records of two entities both hold (issue 187): the same file or link address,
//! the same channel, the same meeting series. It links two entities that no record names
//! together, and finds people who write about one thing and never to each other. All of it
//! is counted over stored records. No model is called, and no address is opened.

use std::collections::{BTreeMap, BTreeSet};

use intake::Intake;
use intake::identifiers::{Index, What, chat_thread, routes};
use kernel::nouns::{Event, Time};
use kernel::schema::records::MESSAGE;
use serde::Serialize;

use super::detail::{excerpt, setting, topic};
use super::join::Part;
use super::records::images;
use super::{CAPS, Model, day, known_since, quiet_before, rank, took_place};
use crate::Shared;

/// How many of the things two people share a lead names.
const NAMED: usize = 3;

/// What else the records of both ends of a link hold.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Common {
    /// In words: "same channel in 3 records".
    pub label: String,
    /// The records that hold it, without those that name both ends.
    pub records: usize,
}

/// One thing that records hold. Two tools can use one name for a channel or a series, so
/// each is known by the account it is in too. A file or an address is one everywhere.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Thing {
    what: What,
    account: Option<(String, String)>,
    value: String,
}

/// Who holds each thing, with the records of each. Records are in the order of the log.
type Holders<'a> = BTreeMap<Thing, BTreeMap<&'a str, Vec<usize>>>;

/// What two entities have in common.
pub(super) struct Both {
    what: BTreeSet<What>,
    /// Records that hold one of these things and name one of the two.
    pub records: BTreeSet<usize>,
    /// When the second of them was first on something the other was on.
    pub since: Time,
    /// The name of the thing that most of these records hold.
    pub on: String,
    /// How many of them hold it.
    most: usize,
}

impl Both {
    /// `together` says there are records that name both, which these are beside.
    pub(super) fn common(&self, together: bool) -> Common {
        let what: Vec<_> = self.what.iter().map(|w| w.word().to_owned()).collect();
        let records = self.records.len();
        let after = if together { "more" } else { "records" };
        Common {
            label: format!("same {} in {records} {after}", list(&what)),
            records,
        }
    }
}

/// People who share something and have no record between them.
pub(super) struct Apart<'a> {
    pub ends: (&'a str, &'a str),
    pub why: String,
    pub records: BTreeSet<usize>,
}

/// "a, b and c".
fn list(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The files, addresses, channel and series a record holds. A picture is left out: the
/// logo under a message is on every message from that office.
fn things(index: &Index<'_>, e: &Event) -> BTreeSet<Thing> {
    let pictures = images(e);
    let accounts = routes(e);
    let mut out = BTreeSet::new();
    index.visit(
        e,
        |field| What::of(field).is_some(),
        |field, value| {
            let Some(what) = What::of(field) else {
                return;
            };
            let thing = |account| Thing {
                what,
                account,
                value: value.to_owned(),
            };
            match what {
                What::File if pictures.contains(value) => {}
                What::File | What::Link => {
                    out.insert(thing(None));
                }
                _ => out.extend(accounts.iter().map(|a| thing(Some(a.clone())))),
            }
        },
    );
    out
}

/// An address with something after the name of its site. The front page of a site, as a
/// signature has it, is not a document.
fn is_document(url: &str) -> bool {
    let site = url.split_once("://").map_or(url, |(_, site)| site);
    let path = site.split_once(['/', '?', '#']);
    path.is_some_and(|(_, path)| !path.is_empty())
}

/// Each pair that holds a thing on records of their own, with those records. If a record of
/// one always names the other too, the pair is on records together and this adds nothing.
/// What more than [`CAPS`]`.crowd` hold ties no two of them, as with a record that names
/// as many.
fn each_pair<'a, 'h>(
    held: &'h Holders<'a>,
    mut see: impl FnMut((&'a str, &'a str), &'h Thing, [Vec<usize>; 2]),
) {
    let without = |of: &[usize], other: &[usize]| -> Vec<usize> {
        let own = of.iter().filter(|n| other.binary_search(n).is_err());
        own.copied().collect()
    };
    for (thing, by) in held.iter().filter(|(_, by)| by.len() <= CAPS.crowd) {
        for (a, on_a) in by {
            for (b, on_b) in
                by.range::<str, _>((std::ops::Bound::Excluded(*a), std::ops::Bound::Unbounded))
            {
                let own = [without(on_a, on_b), without(on_b, on_a)];
                if own.iter().all(|records| !records.is_empty()) {
                    see((a, b), thing, own);
                }
            }
        }
    }
}

impl<'a> Model<'a> {
    /// What each pair of entities has in common, on these records.
    pub(super) fn in_common(
        &self,
        i: &Intake<'_>,
        own: &[usize],
    ) -> BTreeMap<(&'a str, &'a str), Both> {
        let index = Index::new(&i.schema);
        let mut held = Holders::new();
        for n in own.iter().copied().filter(|n| !self.parties[*n].is_empty()) {
            // What went to a crowd is only its writer's.
            let wrote = |part: &Part| matches!(part, Part::Received | Part::Spoke(_));
            let holds = |part: &Part| self.about.is_close(n) || wrote(part);
            for thing in things(&index, &self.records[n]) {
                let by = held.entry(thing).or_default();
                for (id, _) in self.parties[n].iter().filter(|(_, part)| holds(part)) {
                    by.entry(*id).or_default().push(n);
                }
            }
        }
        let first = |records: &Vec<usize>| {
            let since = records.iter().map(|n| known_since(&self.records[*n]));
            since.min()
        };
        // What you sent to each of two people yourself says nothing of the two.
        let from_you = |id: &str, records: &[usize]| {
            let mut records = records.iter();
            records.all(|n| self.parties[*n].get(id) == Some(&Part::Sent))
        };
        let mut out: BTreeMap<_, Both> = BTreeMap::new();
        each_pair(&held, |ends, thing, records| {
            if from_you(ends.0, &records[0]) && from_you(ends.1, &records[1]) {
                return;
            }
            let since = records.iter().filter_map(first).max();
            let since = since.unwrap_or(Time::LATEST);
            let both = out.entry(ends).or_insert_with(|| Both {
                what: BTreeSet::new(),
                records: BTreeSet::new(),
                since,
                on: String::new(),
                most: 0,
            });
            both.what.insert(thing.what);
            both.since = both.since.min(since);
            let count = records.iter().map(Vec::len).sum();
            if count > both.most {
                both.most = count;
                both.on = match thing.what {
                    What::File | What::Link => excerpt(&thing.value, 100),
                    _ => setting(&self.records[records[0][0]]),
                };
            }
            both.records.extend(records.into_iter().flatten());
        });
        out
    }

    /// The people in World, by the kinds their cards go by, whatever pack those are from.
    pub(super) fn people(&self, i: &Intake<'_>) -> BTreeSet<&str> {
        let world = i.world();
        let ids = self.map.nodes.iter().map(|n| n.id.as_str());
        ids.filter(|id| advisor::rehearse::is_person(&world, &i.profiles[*id].entity.id))
            .collect()
    }

    /// Two people who each wrote or said something on one subject, channel or document in
    /// the last [`rank::QUIET_AFTER`] days, with no record between them in that time. What
    /// you sent to each, and what each was only copied on, is not theirs.
    pub(super) fn apart(&self, s: &Shared, i: &Intake<'_>, own: &[usize]) -> Vec<Apart<'a>> {
        /// What puts two people in touch.
        #[derive(PartialEq, Eq, PartialOrd, Ord)]
        enum On<'e> {
            Record(usize),
            Thread((String, String), &'e str),
        }
        let (now, people) = (s.now(), self.people(i));
        let cutoff = quiet_before(now, rank::QUIET_AFTER);
        let index = Index::new(&i.schema);
        let mut on: BTreeMap<&str, BTreeSet<On>> = BTreeMap::new();
        let mut held = Holders::new();
        // A subject in the case the first of them wrote it, and a chat by its name.
        let mut titles: BTreeMap<String, String> = BTreeMap::new();
        let mut chats: BTreeMap<String, String> = BTreeMap::new();
        for n in own.iter().copied() {
            let e = &self.records[n];
            if day(took_place(e)) <= cutoff {
                continue;
            }
            let mut wrote = vec![];
            for (id, part) in self.parties[n]
                .iter()
                .filter(|(id, _)| people.contains(*id))
            {
                let on = on.entry(id).or_default();
                on.insert(On::Record(n));
                if matches!(part, Part::Received | Part::Spoke(_)) {
                    wrote.push(*id);
                    if let Some(thread) = chat_thread(e) {
                        let accounts = routes(e).into_iter();
                        on.extend(accounts.map(|account| On::Thread(account, thread)));
                    }
                }
            }
            if wrote.is_empty() || e.at > now {
                continue;
            }
            let mut things = things(&index, e);
            things.retain(|t| match t.what {
                What::Link => is_document(&t.value),
                what => what != What::Series,
            });
            let title = topic(e);
            for chat in things.iter().filter(|t| t.what == What::Channel) {
                let name = setting(e);
                if title.is_empty() && !name.is_empty() {
                    chats.insert(chat.value.clone(), name);
                }
            }
            if e.kind.as_str() == MESSAGE && !title.is_empty() {
                let value = title.to_lowercase();
                titles.entry(value.clone()).or_insert(title);
                things.insert(Thing {
                    what: What::Subject,
                    account: None,
                    value,
                });
            }
            for thing in things {
                let by = held.entry(thing).or_default();
                for id in &wrote {
                    by.entry(id).or_default().push(n);
                }
            }
        }
        let mut pairs: BTreeMap<_, Vec<_>> = BTreeMap::new();
        each_pair(&held, |ends, thing, records| {
            pairs.entry(ends).or_default().push((thing, records));
        });
        pairs.retain(|(a, b), _| on[a].is_disjoint(&on[b]));
        let name = |thing: &Thing| match (thing.what, &thing.value) {
            (What::Subject, value) if titles.contains_key(value) => {
                format!("the subject “{}”", titles[value])
            }
            (What::Channel, value) if chats.contains_key(value) => {
                format!("the chat “{}”", chats[value])
            }
            (what, value) => format!("the {} {}", what.word(), excerpt(value, 100)),
        };
        let pairs = pairs.into_iter().map(|(ends, mut shared)| {
            shared.sort_by_key(|(_, [a, b])| std::cmp::Reverse(a.len() + b.len()));
            let mut names: Vec<String> = shared.iter().map(|(thing, _)| name(thing)).collect();
            if names.len() > NAMED {
                let more = names.split_off(NAMED).len();
                names.push(format!("{more} more"));
            }
            let records = shared.into_iter().flat_map(|(_, records)| records);
            let records: BTreeSet<usize> = records.flatten().collect();
            Apart {
                ends,
                why: format!(
                    "They share {} in {} records. No record between them in {} days.",
                    list(&names),
                    records.len(),
                    rank::QUIET_AFTER
                ),
                records,
            }
        });
        pairs.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{is_document, list};

    #[test]
    fn a_document_has_an_address_below_its_site() {
        for (url, expected) in [
            ("https://a.test/d/1", true),
            ("https://a.test/?doc=1", true),
            ("https://a.test", false),
            ("https://a.test/", false),
        ] {
            assert_eq!(is_document(url), expected, "{url}");
        }
    }

    #[test]
    fn a_list_reads_as_a_sentence_does() {
        let words = |n: usize| ["a", "b", "c"][..n].iter().map(|w| (*w).to_owned());
        let said: Vec<String> = (1..=3)
            .map(|n| list(&words(n).collect::<Vec<_>>()))
            .collect();
        assert_eq!(said, ["a", "a and b", "a, b and c"]);
    }
}
