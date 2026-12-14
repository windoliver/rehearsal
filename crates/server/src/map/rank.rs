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
    /// Open decisions, requests and promises.
    pub open: usize,
    /// Confirmed links that point to it: a strong one counts 1, a weak one a third.
    pub links: f64,
    /// Open forecasts about it.
    pub forecasts: usize,
    /// Records in the last [`RECENT`] days.
    pub records: usize,
}

/// Each signal: what it can add to the score, and the count that adds all of it.
const OPEN: (f64, f64) = (40., 5.);
const LINKS: (f64, f64) = (30., 10.);
const FORECASTS: (f64, f64) = (15., 5.);
const RECORDS: (f64, f64) = (15., 30.);

/// How much of its worth activity keeps with nothing open and no link behind it.
const ALONE: f64 = 1. / 3.;

/// How much a confirmed link counts, by the strength you gave it.
pub fn weight(strength: Option<&str>) -> f64 {
    match strength {
        Some("weak") => 1. / 3.,
        Some("medium") => 2. / 3.,
        _ => 1.,
    }
}

/// From 0 to 100. Only an entity with none of the signals has 0.
pub fn score(s: &Signals) -> u8 {
    let part = |n: f64, (worth, full): (f64, f64)| worth * (n / full).min(1.);
    let backed =
        part(s.open as f64, OPEN) + part(s.links, LINKS) + part(s.forecasts as f64, FORECASTS);
    let activity = part(s.records as f64, RECORDS) * if backed > 0. { 1. } else { ALONE };
    let total = backed + activity;
    if total > 0. {
        total.round().max(1.) as u8
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(open: usize, links: f64, forecasts: usize, records: usize) -> u8 {
        score(&Signals {
            open,
            links,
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
}
