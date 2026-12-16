//! The levels of the map (issue 164): where each entity of a group stands, who stands at
//! the group's edge, the words for the first level, and the topics a search finds.
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use super::ask::Named;
use super::detail::subject;
use super::{CAPS, Group, Known, Model, Node, State, most_important};
use serde::Serialize;

/// A place for each of these, given from the first added to the last. The first `most`
/// places go to those that come first by `rank`. One more takes the next free place. If
/// it belongs among the first, it changes places with the last of them by `rank`, and
/// everything else stays where it is.
pub(super) fn places<T: Copy>(
    added: impl IntoIterator<Item = T>,
    most: usize,
    rank: impl Fn(T, T) -> Ordering,
) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    for one in added {
        out.push(one);
        let end = out.len() - 1;
        let least = (0..most.min(end)).max_by(|a, b| rank(out[*a], out[*b]));
        if end >= most
            && let Some(least) = least
            && rank(one, out[least]).is_lt()
        {
            out.swap(least, end);
        }
    }
    out
}

/// An active entity comes before a quiet one, then the order of every other list.
fn drawn_first(a: &Node, b: &Node) -> Ordering {
    let quiet = |n: &Node| n.state == State::Quiet;
    quiet(a).cmp(&quiet(b)).then_with(|| most_important(a, b))
}

/// A topic that a search found, at the entity with most of its records.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Subject {
    pub name: String,
    /// Records of that entity on this topic.
    pub records: usize,
    pub entity: Named,
}

/// The first [`CAPS`]`.results` topics, and how many there are.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Subjects {
    /// The words asked for, so that a reader drops the answer to an earlier question.
    pub words: String,
    pub total: usize,
    pub items: Vec<Subject>,
}

impl Model<'_> {
    /// Give every group its place, and its entities and those at its edge theirs. `nodes`
    /// is in the order they were added.
    pub(super) fn place(&self, groups: &mut [Group], nodes: &[&Node]) {
        let group: HashMap<&str, &str> = nodes
            .iter()
            .map(|n| (n.id.as_str(), n.group.as_str()))
            .collect();
        // A link you stated has a direction, so it reaches into the group it points at. Two
        // entities seen together have none, so each reaches into the group of the other. A
        // filter hides links and moves no one, so it has no say here.
        let listed = self
            .map
            .links
            .iter()
            .map(|l| (l.from.as_str(), l.to.as_str(), l.known == Known::Observed));
        let unlisted = self.unlisted.iter().map(|(a, b)| (*a, *b, true));
        let mut reach: HashSet<(&str, &str)> = HashSet::new();
        for (from, to, both) in listed.chain(unlisted) {
            reach.insert((from, group[to]));
            if both {
                reach.insert((to, group[from]));
            }
        }
        let first: HashMap<&str, usize> = nodes
            .iter()
            .enumerate()
            .rev()
            .map(|(n, node)| (node.group.as_str(), n))
            .collect();
        groups.sort_by_key(|g| first[g.id.as_str()]);
        let ids = |all: Vec<&Node>| all.into_iter().map(|n| n.id.clone()).collect();
        for g in groups {
            let inside = nodes.iter().copied().filter(|n| n.group == g.id);
            let outside = nodes
                .iter()
                .copied()
                .filter(|n| n.group != g.id && reach.contains(&(n.id.as_str(), g.id.as_str())));
            g.inside = ids(places(inside, CAPS.group, drawn_first));
            g.outside = ids(places(outside, CAPS.outside, drawn_first));
        }
    }

    /// The topics with every one of these words. The exact name comes first, then the one
    /// with most records.
    pub fn topics(&self, words: &str) -> Subjects {
        let wanted: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        let nodes: BTreeMap<&str, &Node> =
            self.map.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut on: BTreeMap<String, BTreeMap<&str, usize>> = BTreeMap::new();
        for (e, parties) in self.records.iter().zip(&self.parties) {
            let title = subject(e);
            let holds = title.to_lowercase();
            if title.is_empty()
                || self.source_of(e).is_some()
                || !wanted.iter().all(|w| holds.contains(w))
            {
                continue;
            }
            for (id, _) in parties.iter().filter(|(_, part)| part.evidence(e)) {
                let records = on.entry(title.clone()).or_default();
                *records.entry(id).or_default() += 1;
            }
        }
        let mut items: Vec<Subject> = on
            .into_iter()
            .filter_map(|(name, records)| {
                let most = |a: &(&str, usize), b: &(&str, usize)| {
                    (b.1.cmp(&a.1)).then_with(|| most_important(nodes[a.0], nodes[b.0]))
                };
                let (id, records) = records.into_iter().min_by(most)?;
                let n = nodes[id];
                let entity = Named {
                    id: n.id.clone(),
                    name: n.name.clone(),
                    kind: n.kind.clone(),
                };
                Some(Subject {
                    name,
                    records,
                    entity,
                })
            })
            .collect();
        let exact = wanted.join(" ");
        items.sort_by_key(|t| (t.name.to_lowercase() != exact, std::cmp::Reverse(t.records)));
        let total = items.len();
        items.truncate(CAPS.results);
        Subjects {
            words: words.to_owned(),
            total,
            items,
        }
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The first level in words, which say what a group holds without the word "entity"
/// (issue 273).
pub(super) fn words(groups: &[Group]) -> String {
    if groups.is_empty() {
        return "Nothing yet".into();
    }
    let each = groups.iter().map(|g| {
        let quiet = match g.quiet {
            0 => String::new(),
            n => format!(", {n} quiet"),
        };
        format!(" {}, {} inside{quiet}.", g.name, g.entities)
    });
    let all = count(groups.len(), "group", "groups");
    format!("{all}.{}", each.collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::places;

    /// Whatever the order by rank, one more moves at most one other, the first places
    /// hold those that rank first, and no one is lost.
    #[test]
    fn one_more_moves_at_most_the_one_it_replaces() {
        let mut seed = 7_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 40) as usize
        };
        for _ in 0..200 {
            let most = 1 + next() % 8;
            let ranks: Vec<(usize, usize)> = (0..next() % 40).map(|n| (next() % 10, n)).collect();
            let place = |n: usize| places(ranks[..n].iter().copied(), most, |a, b| a.cmp(&b));
            for n in 0..ranks.len() {
                let (before, after) = (place(n), place(n + 1));
                let other: Vec<usize> = (0..n).filter(|at| before[*at] != after[*at]).collect();
                assert!(other.len() <= 1, "{before:?} {after:?}");
                if let [at] = other[..] {
                    assert_eq!((after[at], after[n]), (ranks[n], before[at]));
                }
                let mut first = after[..most.min(n + 1)].to_vec();
                let mut ranked = ranks[..=n].to_vec();
                first.sort_unstable();
                ranked.sort_unstable();
                assert_eq!(first, ranked[..first.len()]);
            }
        }
    }
}
