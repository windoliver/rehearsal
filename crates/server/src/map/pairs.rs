//! What the records that name two entities say of the two. They are counted by what they
//! are about, so a subject counts once, however many mails, notices and meetings it came
//! in. A record that went to a crowd says little about two of those on it: it counts only
//! while no smaller one names both, and the map draws no line for it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use intake::identifiers::{DIRECT, chat};
use kernel::nouns::{Event, Time};
use kernel::schema::records::MESSAGE;
use sources::files::words_of;

use super::CAPS;
use super::detail::{setting, topic};
use super::join::{Part, Parties};

/// The words that tell a mail sent again from a short one, such as "Thanks, all good",
/// which people do write twice.
const AGAIN: usize = 8;

/// Mails sent again word for word to the same people, as a calendar does for each change
/// to an event. The first is a message, and these are not. One of two may be cut short, as
/// the preview in a mailbox's list is.
pub(super) fn again(records: &[Event]) -> HashSet<usize> {
    let mut alike: HashMap<(Option<String>, Vec<String>, String), Vec<usize>> = HashMap::new();
    for (n, e) in records.iter().enumerate() {
        let about = topic(e).to_lowercase();
        if e.kind.as_str() == MESSAGE && !about.is_empty() {
            let mut to = privacy::others(e);
            to.sort();
            alike
                .entry((privacy::author(e), to, about))
                .or_default()
                .push(n);
        }
    }
    let mut out = HashSet::new();
    for mut mails in alike.into_values().filter(|mails| mails.len() > 1) {
        mails.sort_by_key(|n| records[*n].at);
        let mut said: Vec<String> = Vec::new();
        for n in mails {
            let words = words_of(&records[n]).unwrap_or_default();
            let words: Vec<&str> = words.split_whitespace().collect();
            if words.len() < AGAIN {
                continue;
            }
            let words = words.join(" ");
            let same = |s: &String| s.starts_with(&words) || words.starts_with(s);
            if said.iter().any(same) {
                out.insert(n);
            } else {
                said.push(words);
            }
        }
    }
    out
}

/// What a record is about.
struct Subject<'a> {
    /// Empty when nothing names it.
    name: String,
    /// Everyone on a record about it.
    on: BTreeSet<&'a str>,
}

/// What every record is about: its subject or title, the chat it was said in or, with none
/// of these, itself.
#[derive(Default)]
pub(super) struct About<'a> {
    of: Vec<usize>,
    /// Whether a record went to few enough to say something of each two on it.
    close: Vec<bool>,
    all: Vec<Subject<'a>>,
}

impl<'a> About<'a> {
    pub fn read(records: &[Event], parties: &[Parties<'a, '_>]) -> About<'a> {
        let mut about = About::default();
        let mut places: HashMap<String, usize> = HashMap::new();
        for (e, parties) in records.iter().zip(parties) {
            let mut name = setting(e);
            let key = match chat(e).filter(|_| topic(e).is_empty()) {
                Some(chat) => {
                    if name.is_empty() {
                        name = "Unnamed chat".into();
                    }
                    format!("chat {chat}")
                }
                None if name.is_empty() => format!("record {}", e.id),
                None => format!("about {}", name.to_lowercase()),
            };
            let place = *places.entry(key).or_insert_with(|| {
                about.all.push(Subject {
                    name,
                    on: BTreeSet::new(),
                });
                about.all.len() - 1
            });
            // What its words name was not on it.
            let on = parties.iter().filter(|(_, part)| **part != Part::Told);
            about.all[place].on.extend(on.clone().map(|(id, _)| id));
            about.of.push(place);
            let people = on.count().max(privacy::others(e).len());
            about.close.push(people <= CAPS.crowd);
        }
        about
    }

    pub fn is_close(&self, n: usize) -> bool {
        self.close[n]
    }

    /// The subject of record `n`, by its place, and its name.
    pub fn of(&self, n: usize) -> (usize, &str) {
        (self.of[n], &self.all[self.of[n]].name)
    }

    /// The subject that says most of these two: the one with the fewest others on it, then
    /// the one in most of their records, then the newest.
    pub fn telling(&self, pair: &Pair) -> Option<&str> {
        // Every chat between two people has the same words for a name, and they tell nothing.
        let tells = |name: &str| !name.is_empty() && name != DIRECT;
        let named = pair
            .about
            .iter()
            .filter(|(s, _)| tells(&self.all[**s].name));
        let (subject, _) = named.min_by_key(|(s, (records, newest))| {
            (self.all[**s].on.len(), Reverse(*records), Reverse(*newest))
        })?;
        Some(&self.all[*subject].name)
    }

    /// What two are both on, in words.
    pub fn words(&self, pair: &Pair) -> String {
        let shared = self.shared(pair.about.keys().copied(), pair.records);
        if pair.close {
            shared
        } else {
            format!("{shared}, to more than {} people", CAPS.crowd)
        }
    }

    /// The same of a list of records, with how many those are.
    pub fn words_in(&self, records: &[usize]) -> String {
        let on: BTreeSet<usize> = records.iter().map(|n| self.of[*n]).collect();
        let shared = self.shared(on.iter().copied(), records.len());
        if self.named(on.iter().copied()) && on.len() < records.len() {
            format!("{shared} in {} records", records.len())
        } else {
            shared
        }
    }

    /// "3 shared topics", or "5 shared records" where nothing names what one is about.
    fn shared(&self, on: impl Iterator<Item = usize> + Clone, records: usize) -> String {
        let (n, what) = if self.named(on.clone()) {
            (on.count(), "topic")
        } else {
            (records, "record")
        };
        format!("{n} shared {what}{}", if n == 1 { "" } else { "s" })
    }

    fn named(&self, mut on: impl Iterator<Item = usize>) -> bool {
        on.all(|s| !self.all[s].name.is_empty())
    }
}

/// The records that name two entities.
pub(super) struct Pair {
    /// They are small enough to say something of the two.
    pub close: bool,
    pub records: usize,
    pub since: Time,
    /// How many of them are about each subject, and when the newest of those happened.
    about: BTreeMap<usize, (usize, Time)>,
    /// How many are one's own account of their work, which names the other.
    pub work: usize,
    /// Whether the first of the two gave it.
    pub first_works: bool,
}

impl Pair {
    pub fn topics(&self) -> usize {
        self.about.len()
    }
}

/// The records of each two entities.
pub(super) type Pairs<'a> = BTreeMap<(&'a str, &'a str), Pair>;

/// Count record `n` for each two entities on it. What a report or a page names goes only with
/// whoever wrote it: one on three things says nothing of who reads it, or of two of the three.
pub(super) fn count<'a>(
    pairs: &mut Pairs<'a>,
    about: &About<'a>,
    n: usize,
    at: Time,
    parties: &Parties<'a, '_>,
) {
    let subject = about.of[n];
    let on: Vec<(&str, &Part)> = parties.iter().map(|(id, part)| (*id, part)).collect();
    for (first, (a, is)) in on.iter().enumerate() {
        for (b, was) in &on[first + 1..] {
            let told = [is, was].map(|part| **part == Part::Told);
            let works = told[1] && is.wrote() || told[0] && was.wrote();
            if (told[0] || told[1]) && !works {
                continue;
            }
            // Its author says it, however many it went to.
            let close = about.close[n] || works;
            let new = || Pair {
                close,
                records: 0,
                since: at,
                about: BTreeMap::new(),
                work: 0,
                first_works: false,
            };
            let pair = pairs.entry((a, b)).or_insert_with(new);
            if close && !pair.close {
                *pair = new();
            }
            if close != pair.close {
                continue;
            }
            pair.records += 1;
            pair.since = pair.since.min(at);
            let (records, newest) = pair.about.entry(subject).or_insert((0, at));
            *records += 1;
            *newest = (*newest).max(at);
            if works {
                pair.work += 1;
                pair.first_works = told[1];
            }
        }
    }
}
