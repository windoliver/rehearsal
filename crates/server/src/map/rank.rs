//! How much an entity matters now, and whether it has gone quiet. Both are worked out
//! from counts of stored data, here and nowhere else. The score orders what needs a look
//! in this world. It says nothing about what a person is like.

/// Days with nothing new after which an entity with nothing open is quiet.
pub const QUIET_AFTER: i64 = 60;
/// Days in which a record counts as recent.
pub const RECENT: i64 = 30;

/// What the score counts for one entity.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Signals {
    /// Open decisions about it.
    pub decisions: usize,
    /// Open requests and promises between you and it.
    pub promises: usize,
    /// Confirmed links that point to it and mean it is depended on.
    pub pointing: usize,
    /// Confirmed dependencies starting at this entity, excluding self-links.
    pub outgoing: usize,
    /// Confirmed links from it to supporting or challenging evidence.
    pub evidence: usize,
    /// Both kinds of link by strength, in thirds of a strong one. See [`weight`].
    pub links: usize,
    /// Open forecasts about it.
    pub forecasts: usize,
    /// Records in the last [`RECENT`] days.
    pub records: usize,
}

/// Each signal: what it can add to the score, and the count that adds all of it.
const OPEN: (f64, f64) = (40., 5.);
const LINKS: (f64, f64) = (30., 30.); // Ten strong links, in thirds.
const FORECASTS: (f64, f64) = (15., 5.);
const RECORDS: (f64, f64) = (15., 30.);

/// How much of its worth activity keeps with nothing open and no link behind it.
const ALONE: f64 = 1. / 3.;

/// How much a confirmed link counts, by the strength you gave it, in thirds of a strong
/// one. Whole numbers add up to the same in any order, and fractions may not.
pub fn weight(strength: Option<&str>) -> usize {
    match strength {
        Some("weak") => 1,
        Some("medium") => 2,
        _ => 3,
    }
}

/// From 0 to 100. Only an entity with none of the signals has 0.
pub fn score(s: &Signals) -> u8 {
    let part = |n: f64, (worth, full): (f64, f64)| worth * (n / full).min(1.);
    let open = s.decisions + s.promises;
    let backed =
        part(open as f64, OPEN) + part(s.links as f64, LINKS) + part(s.forecasts as f64, FORECASTS);
    let activity = part(s.records as f64, RECORDS) * if backed > 0. { 1. } else { ALONE };
    let total = backed + activity;
    if total > 0. {
        total.round().max(1.) as u8
    } else {
        0
    }
}

/// A signal in words. One with nothing in it has none.
fn some(n: usize, one: &str, many: &str) -> Option<String> {
    match n {
        0 => None,
        1 => Some(format!("1 {one}.")),
        n => Some(format!("{n} {many}.")),
    }
}

/// Each signal in words, in the order [`why`] gives them, and whether it rests on the
/// entity. Its links to evidence go from it, and its records are only activity.
fn signals(s: &Signals) -> [(bool, Option<String>); 7] {
    [
        (
            true,
            some(
                s.decisions,
                "open decision about it",
                "open decisions about it",
            ),
        ),
        (
            true,
            some(
                s.promises,
                "open request or promise with it",
                "open requests and promises with it",
            ),
        ),
        (
            true,
            some(s.pointing, "link points to it", "links point to it"),
        ),
        (false, some(s.outgoing, "outgoing link", "outgoing links")),
        (
            false,
            some(s.evidence, "link to evidence", "links to evidence"),
        ),
        (
            true,
            some(
                s.forecasts,
                "open forecast about it",
                "open forecasts about it",
            ),
        ),
        (
            false,
            some(
                s.records,
                &format!("record in {RECENT} days"),
                &format!("records in {RECENT} days"),
            ),
        ),
    ]
}

/// What rests on it, in counts: what is open about it, and the links that point to it.
pub fn resting(s: &Signals) -> Vec<String> {
    let rests = signals(s).into_iter().filter(|(rests, _)| *rests);
    rests.filter_map(|(_, words)| words).collect()
}

/// Why it ranks where it does, in counts. A signal with nothing in it is left out.
pub fn why(s: &Signals, place: usize, of: usize) -> String {
    let counted: Vec<String> = signals(s).into_iter().filter_map(|(_, w)| w).collect();
    let counted = if counted.is_empty() {
        "No open items, counted links or recent records.".to_owned()
    } else {
        counted.join(" ")
    };
    format!("{place} of {of}. {counted}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `links` is how many strong ones they are worth.
    fn at(open: usize, links: f64, forecasts: usize, records: usize) -> u8 {
        score(&Signals {
            decisions: open,
            promises: 0,
            pointing: 0,
            outgoing: 0,
            evidence: 0,
            links: (links * 3.) as usize,
            forecasts,
            records,
        })
    }

    #[test]
    fn the_weights_rank_an_invented_world() {
        let world = [
            ("two open decisions", at(2, 0., 0, 0), 16),
            ("four strong links", at(0, 4., 0, 0), 12),
            ("two open forecasts", at(0, 0., 2, 0), 6),
            ("a busy thread", at(0, 0., 0, 30), 5),
            ("the same thread with a link", at(0, 1., 0, 30), 18),
            ("everything", at(9, 99., 9, 999), 100),
            ("one record", at(0, 0., 0, 1), 1),
            ("nothing", at(0, 0., 0, 0), 0),
        ];
        for (what, got, want) in world {
            assert_eq!(got, want, "{what}");
        }
    }

    /// These links are worth 9 and the record a half. Added up as fractions in this order,
    /// the links came to a little less than 9, and the score to 9 instead of 10.
    #[test]
    fn a_weak_and_a_medium_link_count_as_one_strong_one() {
        let s = Signals {
            links: ["weak", "strong", "strong", "medium"]
                .into_iter()
                .map(|strength| weight(Some(strength)))
                .sum(),
            records: 1,
            ..Signals::default()
        };
        assert_eq!(score(&s), at(0, 3., 0, 1));
        assert_eq!(score(&s), 10);
    }

    #[test]
    fn activity_alone_never_outranks_one_open_item_or_a_few_links() {
        for records in [1, 10, 100, 10_000] {
            assert!(at(0, 0., 0, records) < at(1, 0., 0, 0));
            assert!(at(0, 0., 0, records) < at(0, 2., 0, 0));
        }
    }

    #[test]
    fn no_signal_reaches_the_top_by_itself() {
        let many = 100_000;
        for top in [
            at(many, 0., 0, 0),
            at(0, 1e6, 0, 0),
            at(0, 0., many, 0),
            at(0, 0., 0, many),
        ] {
            assert!(top <= 40, "{top}");
        }
    }

    #[test]
    fn outgoing_dependencies_evidence_and_records_rank_it_but_do_not_rest_on_it() {
        let s = Signals {
            decisions: 0,
            promises: 0,
            pointing: 3,
            outgoing: 1,
            evidence: 2,
            links: 18,
            forecasts: 1,
            records: 4,
        };
        assert_eq!(
            resting(&s),
            ["3 links point to it.", "1 open forecast about it."]
        );
        assert_eq!(
            why(&s, 1, 2),
            format!(
                "1 of 2. 3 links point to it. 1 outgoing link. 2 links to evidence. 1 open forecast about it. 4 records in {RECENT} days."
            )
        );
    }
}
