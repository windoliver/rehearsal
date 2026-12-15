//! How much an entity matters now, and whether it has gone quiet. Both are worked out
//! from counts of stored data, here and nowhere else. The score orders what needs a look
//! in this world. It says nothing about what a person is like. [`importance`] says the same
//! on the screen, from the weights below.

use std::collections::BTreeMap;

use serde::Serialize;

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
    /// What its links are worth together. A strong one is 300: see [`weight`] and [`pass_on`].
    pub links: usize,
    /// Open forecasts about it.
    pub forecasts: usize,
    /// Records in the last [`RECENT`] days.
    pub records: usize,
}

/// Each signal: what it can add to the score, and the count that adds all of it.
const OPEN: (f64, f64) = (40., 5.);
const LINKS: (f64, f64) = (30., 3000.); // Ten strong links.
const FORECASTS: (f64, f64) = (15., 5.);
const RECORDS: (f64, f64) = (15., 30.);

/// How much of its worth activity keeps with nothing open and no link behind it.
const ALONE: (f64, &str) = (1. / 3., "a third");

/// How much a confirmed link counts, by the strength you gave it. Whole numbers add up to
/// the same in any order, and fractions may not.
pub fn weight(strength: Option<&str>) -> usize {
    match strength {
        Some("weak") => 100,
        Some("medium") => 200,
        _ => 300,
    }
}

/// A confirmed link that points to an entity, and its [`weight`].
pub struct Pointer<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub weight: usize,
}

/// A link counts again by the score of what it comes from: one from an entity at 100 counts
/// twice. Each score is the one from before this step, so neither the order of the links nor
/// a ring of them changes the result.
pub fn pass_on<'a>(signals: &mut BTreeMap<&'a str, Signals>, pointers: &[Pointer<'a>]) {
    let before = |p: &Pointer| signals.get(p.from).map_or(0, |s| usize::from(score(s)));
    let more: Vec<usize> = pointers
        .iter()
        .map(|p| p.weight * before(p) / 100)
        .collect();
    for (p, more) in pointers.iter().zip(more) {
        signals.entry(p.to).or_default().links += more;
    }
}

/// From 0 to 100. Only an entity with none of the signals has 0.
pub fn score(s: &Signals) -> u8 {
    let part = |n: f64, (worth, full): (f64, f64)| worth * (n / full).min(1.);
    let open = s.decisions + s.promises;
    let backed =
        part(open as f64, OPEN) + part(s.links as f64, LINKS) + part(s.forecasts as f64, FORECASTS);
    let activity = part(s.records as f64, RECORDS) * if backed > 0. { 1. } else { ALONE.0 };
    let total = backed + activity;
    if total > 0. {
        total.round().max(1.) as u8
    } else {
        0
    }
}

/// How importance works, in words for the screen.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Importance {
    pub about: String,
    pub signals: Vec<Counted>,
    pub limits: Vec<String>,
}

/// One signal of the score.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Counted {
    pub counts: String,
    /// The most it adds to the score.
    pub worth: u32,
    /// What it takes to add all of that.
    pub full: String,
}

pub fn importance() -> Importance {
    let signal = |counts: &str, (worth, _): (f64, f64), full: String| Counted {
        counts: counts.into(),
        worth: worth as u32,
        full,
    };
    Importance {
        about: "Each entity gets a score from 0 to 100, worked out on this machine from what is \
                stored here. Nobody types it in and no model sets it. The highest scores come \
                first in search and in lists. An entity's mark on the map grows with its score."
            .into(),
        signals: vec![
            signal(
                "Open decisions about it, and open requests and promises with it",
                OPEN,
                format!("{}", OPEN.1),
            ),
            signal(
                "Confirmed links, by their strength. A link that points to it counts for up to \
                 twice as much, by the score of what it comes from.",
                LINKS,
                format!("{} strong links", LINKS.1 as usize / weight(Some("strong"))),
            ),
            signal(
                "Open forecasts about it",
                FORECASTS,
                format!("{}", FORECASTS.1),
            ),
            signal(
                &format!("Records in the last {RECENT} days"),
                RECORDS,
                format!("{}", RECORDS.1),
            ),
        ],
        limits: vec![
            format!(
                "Records alone, with nothing open, no forecast and no link behind them, count \
                 for {}.",
                ALONE.1
            ),
            "Links to evidence count for the claim, not for the evidence. A pack can leave a \
             kind of link out."
                .into(),
            "It ranks what needs a look in your world now. It does not measure anyone.".into(),
            "Activity is not closeness or influence.".into(),
            "A world with few records, links and open items gives a flat ranking, which says \
             little."
                .into(),
        ],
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
    use proptest::prelude::*;

    use super::*;

    /// `links` is how many strong ones they are worth.
    fn at(open: usize, links: f64, forecasts: usize, records: usize) -> u8 {
        score(&Signals {
            decisions: open,
            promises: 0,
            pointing: 0,
            outgoing: 0,
            evidence: 0,
            links: (links * 300.) as usize,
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

    /// One signal alone, however much of it there is.
    fn alone(which: usize, n: usize) -> Signals {
        let mut s = Signals::default();
        *[
            &mut s.decisions,
            &mut s.promises,
            &mut s.links,
            &mut s.forecasts,
            &mut s.records,
        ][which] = n;
        s
    }

    // Issue 167, point 3.
    proptest! {
        #[test]
        fn no_signal_reaches_the_top_by_itself(which in 0usize..5, n in 0usize..1_000_000) {
            let top = [OPEN, OPEN, LINKS, FORECASTS, RECORDS][which].0;
            let got = score(&alone(which, n));
            prop_assert!(f64::from(got) <= top && top < 50., "{got} of {top}");
        }

        /// What is behind it is an open item, two strong links or two open forecasts, or more.
        #[test]
        fn activity_with_nothing_behind_it_is_scaled_down(
            records in 0usize..1_000_000,
            (which, n) in prop_oneof![
                (0usize..2, 1usize..100),
                (Just(2), 2 * weight(None)..100 * weight(None)),
                (Just(3), 2usize..100),
            ],
        ) {
            let busy = score(&alone(4, records));
            let backed = alone(which, n);
            prop_assert!(busy < score(&backed), "{busy} for {records} records");
            // The same records count three times as much with something behind them.
            let both = score(&Signals { records, ..backed });
            if records >= 30 {
                prop_assert_eq!((busy, both - score(&backed)), (5, 15));
            }
        }
    }

    /// Point 2: the roof and the fence have one strong link each. The roof's comes from what
    /// you have most open, so it counts for more, whatever the order and around a ring.
    #[test]
    fn a_link_counts_for_more_when_what_it_comes_from_matters_more() {
        let pointer = |from, to| Pointer {
            from,
            to,
            weight: weight(Some("strong")),
        };
        let ranked = |pointers: &[Pointer<'static>]| {
            let linked = |open, links| Signals {
                decisions: open,
                links: links * weight(None),
                ..Signals::default()
            };
            let mut signals = BTreeMap::from([
                ("site", linked(9, 1)),
                ("roof", linked(0, 1)),
                ("shed", linked(0, 1)),
                ("fence", linked(0, 1)),
            ]);
            pass_on(&mut signals, pointers);
            ["site", "roof", "shed", "fence"].map(|id| signals[id].links)
        };
        // The site scores 43 and the shed 3, each before anything is passed on.
        let one_way = [pointer("site", "roof"), pointer("shed", "fence")];
        assert_eq!(ranked(&one_way), [300, 429, 300, 309]);
        let ring = || {
            vec![
                pointer("site", "roof"),
                pointer("roof", "site"),
                pointer("shed", "fence"),
            ]
        };
        let mut back = ring();
        back.reverse();
        assert_eq!(ranked(&ring()), [309, 429, 300, 309]);
        assert_eq!(ranked(&back), ranked(&ring()));
    }

    #[test]
    fn a_link_counts_twice_at_most() {
        for open in 0..20 {
            for links in [0, 1, 10, 1000] {
                for forecasts in 0..10 {
                    let mut signals = BTreeMap::from([(
                        "from",
                        Signals {
                            decisions: open,
                            links: links * weight(None),
                            forecasts,
                            records: 999,
                            ..Signals::default()
                        },
                    )]);
                    let weight = weight(Some("weak"));
                    let pointers = [Pointer {
                        from: "from",
                        to: "to",
                        weight,
                    }];
                    pass_on(&mut signals, &pointers);
                    assert!(signals["to"].links <= weight);
                }
            }
        }
    }

    /// Point 6: the words on the screen are the weights the score uses.
    #[test]
    fn how_importance_works_says_what_the_score_does() {
        let how = importance();
        let says = |n: usize| (how.signals[n].worth, how.signals[n].full.as_str());
        assert_eq!(says(0), (at(5, 0., 0, 0).into(), "5"));
        assert_eq!(says(1), (at(0, 10., 0, 0).into(), "10 strong links"));
        assert_eq!(says(2), (at(0, 0., 5, 0).into(), "5"));
        // Records count in full only with something behind them.
        let records = at(1, 0., 0, 30) - at(1, 0., 0, 0);
        assert_eq!(says(3), (records.into(), "30"));
        assert_eq!(at(0, 0., 0, 30), records / 3);
        assert!(how.limits[0].ends_with("count for a third."));
        assert_eq!(how.signals.iter().map(|s| s.worth).sum::<u32>(), 100);
        for short in [at(4, 0., 0, 0), at(0, 9., 0, 0), at(0, 0., 4, 0)] {
            assert!(![40, 30, 15].contains(&short), "{short}");
        }
    }

    /// Point 7: no word for what a person is like. The one exception says what it is not.
    #[test]
    fn no_reason_or_signal_names_a_trait() {
        let all = Signals {
            decisions: 1,
            promises: 1,
            pointing: 1,
            outgoing: 1,
            evidence: 1,
            links: 300,
            forecasts: 1,
            records: 1,
        };
        let how = importance();
        let mut said = vec![why(&all, 1, 1), how.about];
        said.extend(how.signals.into_iter().map(|s| s.counts));
        said.extend(how.limits.into_iter().filter(|l| !l.contains(" not ")));
        for text in said {
            for word in ["influence", "power", "senior", "close", "trust"] {
                assert!(!text.to_lowercase().contains(word), "{word}: {text}");
            }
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
            links: 1800,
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
