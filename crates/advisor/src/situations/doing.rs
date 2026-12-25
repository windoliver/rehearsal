//! What somebody says they are working on: the points of a report of theirs, or a sentence
//! such as "I'm working on the harbor plan". A plain rule reads it from their own words and
//! copies them. A project keeps the points under it, and the owner the report names. What
//! they ask is left out: nothing is worked out.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use kernel::nouns::Time;

use super::asks::rule::sentences;
use super::away;
use crate::delivery::clock;

/// How many projects of one message are kept, and how many points under each.
pub const MOST: usize = 5;
const UNDER: usize = 2;
/// Whole sentences up to this many characters are kept, and a first one up to the second.
const CLIP: usize = 160;
const LONGEST: usize = 240;
/// A message with this many points can be a report.
const POINTS: usize = 2;

/// Words a report has in its subject, its first line or a heading. The search index finds
/// messages by these too.
pub const REPORT: &[&str] = &[
    "update",
    "updates",
    "status",
    "weekly",
    "report",
    "progress",
    "highlights",
    "this week",
    "top 5",
    "top five",
    "standup",
    "working on",
];
pub const CHINESE_REPORT: &[&str] = &["周报", "进展", "正在做", "正在忙"];
/// Headings above points that are not work of theirs.
const APART: &[&str] = &[
    "blocker",
    "blocked",
    "risk",
    "pto",
    "ooo",
    "ooto",
    "out of office",
    "vacation",
    "time off",
    "observation",
    "ask",
    "help needed",
    "question",
    "link",
    "reference",
    "attendee",
    "agenda",
    "fyi",
];
/// A point that says there is nothing.
const NOTHING: &[&str] = &[
    "none",
    "n/a",
    "na",
    "nothing",
    "no updates",
    "no update",
    "tbd",
];
/// A heading for what fits nowhere else. It names no work.
const REST: &[&str] = &["misc", "miscellaneous", "other", "others"];
/// What names an owner after a project: "Harbor map (owner: Dan Reyes)".
const OWNER: &[&str] = &["pic", "owner", "dri", "lead", "led by", "assignee"];
/// How a point about the project above it starts: "Status: on track".
const ABOUT: &[&str] = &[
    "update",
    "updates",
    "status",
    "objective",
    "goal",
    "progress",
    "risk",
    "risks",
    "eta",
    "next",
    "blocker",
    "blockers",
];
/// A date in figures follows one of these. "3/5 tables" is no date.
const DATED: &[&str] = &[
    "on", "by", "for", "until", "till", "due", "before", "is", "eta", "target", "(", ":", "-",
];
/// How a sentence about one's own work starts, in lower case.
const MINE: &[&str] = &[
    "i'm working on",
    "i am working on",
    "i've been working on",
    "i have been working on",
    "i'm currently working on",
    "i am currently working on",
    "currently working on",
    "still working on",
    "working on",
    "we're working on",
    "we are working on",
    "i'm focusing on",
    "i am focusing on",
    "i'm focused on",
    "i am focused on",
    "我正在做",
    "我在做",
    "正在做",
    "我正在忙",
    "我在忙",
];

/// What a message says its author works on, and whether it is a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doing {
    pub report: bool,
    pub items: Vec<Work>,
}

/// One thing in it, with the points under it and the owner the report names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub what: String,
    pub under: Vec<String>,
    pub owner: Option<String>,
}

/// The point a line of a list makes, and how far in it stands.
fn point(line: &str) -> Option<(usize, &str)> {
    let start = line.trim_start();
    let within = line.chars().count() - start.chars().count();
    let after = start
        .strip_prefix(['•', '●', '▪', '◦', '○', '·', '–', '-', '*'])
        .or_else(|| {
            let digits = start.trim_start_matches(|c: char| c.is_ascii_digit());
            (digits.len() < start.len())
                .then(|| digits.strip_prefix(['.', ')']))
                .flatten()
        })?;
    // "-3 degrees", "3.5 days" and "**bold**" are no points.
    let said = after.trim_start();
    (after.len() > said.len() && !said.is_empty()).then_some((within, said))
}

/// Whether `text` holds `word` as whole words, or as the start of its plural.
fn holds(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].trim_start_matches('s');
        !before.is_some_and(char::is_alphanumeric)
            && !after.chars().next().is_some_and(char::is_alphanumeric)
    })
}

/// Whether a subject is that of a report: "Weekly status".
pub fn is_report(subject: &str) -> bool {
    reports(subject)
}

fn reports(text: &str) -> bool {
    let lower = text.to_lowercase();
    REPORT.iter().any(|w| holds(&lower, w)) || CHINESE_REPORT.iter().any(|w| text.contains(w))
}

/// A line of its own above points: short, and no sentence.
fn heading(line: &str) -> bool {
    line.ends_with([':', '：'])
        || (line.split_whitespace().count() <= 5 && !line.ends_with(['.', '?', '!', ',']))
}

/// Its whole sentences that fit. A first one that is too long ends at a comma or a word.
fn clip(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_matches('*').trim();
    let long = |t: &str| t.chars().count();
    if long(text) <= CLIP {
        return text.to_owned();
    }
    let mut kept = String::new();
    for s in sentences(text) {
        // "e.g. the crane" goes on.
        let whole = !kept.is_empty() && !["e.g.", "i.e.", "vs."].iter().any(|w| kept.ends_with(w));
        if whole && long(&kept) + long(&s) >= CLIP {
            break;
        }
        if !kept.is_empty() {
            kept.push(' ');
        }
        kept.push_str(&s);
    }
    if long(&kept) <= LONGEST {
        return kept;
    }
    let cut: String = kept.chars().take(LONGEST).collect();
    let end = cut
        .rfind([',', ';'])
        .filter(|at| *at > cut.len() / 2)
        .or_else(|| cut.rfind(' '))
        .unwrap_or(cut.len());
    format!("{}…", &cut[..end])
}

/// A project and the owner named after it: "Harbor map (owner: Dan Reyes)".
fn owned(line: &str) -> Option<(&str, &str)> {
    let (what, named) = line.trim().strip_suffix(')')?.rsplit_once('(')?;
    let (word, who) = named.split_once([':', '：'])?;
    let named = OWNER.contains(&&*word.trim().to_lowercase());
    let (what, who) = (what.trim(), who.trim());
    (named && !what.is_empty() && !who.is_empty()).then_some((what, who))
}

/// Whether a point says something about the project above it.
fn about(said: &str) -> bool {
    said.split_once([':', '：']).is_some_and(|(label, _)| {
        let label = label.to_lowercase();
        label.split_whitespace().count() <= 3
            && label
                .split_whitespace()
                .next()
                .is_some_and(|w| ABOUT.contains(&w))
    })
}

/// Whether a point tells something, and does not only name it.
fn tells(said: &str) -> bool {
    said.ends_with(['.', '!', '。']) || said.split_whitespace().count() > 8
}

fn names(said: &str) -> bool {
    !tells(said) && !said.contains([':', '：']) && said.split_whitespace().count() <= 5
}

struct Point<'a> {
    within: usize,
    said: &'a str,
    /// Which list it is in, and which part of the report. A heading that names an owner
    /// starts a list and no part.
    list: usize,
    part: usize,
}

/// The projects of a report, each with the points under it.
fn listed(subject: &str, words: &str) -> Vec<Work> {
    let mut points: Vec<Point> = Vec::new();
    // The project that heads a list.
    let mut heads: Vec<(usize, usize, &str)> = Vec::new();
    let mut told = reports(subject);
    let (mut apart, mut first) = (false, true);
    let (mut list, mut part) = (0, 0);
    for line in words.lines().filter(|l| !l.trim().is_empty()) {
        if let Some((within, said)) = point(line) {
            let bare = said.trim_end_matches('.').to_lowercase();
            if !apart && !said.ends_with(['?', '？']) && !NOTHING.contains(&&*bare) {
                points.push(Point {
                    within,
                    said,
                    list,
                    part,
                });
            }
            continue;
        }
        let line = line.trim();
        if owned(line).is_some() {
            list += 1;
            apart = false;
            heads.push((list, part, line));
            continue;
        }
        let head = heading(line);
        if head || first {
            told |= reports(line);
        }
        // Words between two lists end the part that is not theirs only when they name another.
        if head {
            let lower = line.to_lowercase();
            apart = APART.iter().any(|w| holds(&lower, w));
            list += 1;
            part += 1;
        }
        first = false;
    }
    if !told || points.len() < POINTS {
        return Vec::new();
    }
    // A part that names owners lists the projects. The others say the same in short.
    let parts: Vec<usize> = heads
        .iter()
        .map(|(_, part, _)| *part)
        .chain(
            points
                .iter()
                .filter(|p| owned(p.said).is_some())
                .map(|p| p.part),
        )
        .collect();
    if !parts.is_empty() {
        points.retain(|p| parts.contains(&p.part));
    }
    let headed = |list: usize| heads.iter().find(|(at, _, _)| *at == list);
    let out = points
        .iter()
        .filter(|p| headed(p.list).is_none())
        .map(|p| p.within)
        .min()
        .unwrap_or(0);
    let work = |line: &str| {
        let (what, owner) = owned(line).map_or((line, None), |(what, who)| (what, Some(who)));
        Work {
            what: clip(what),
            under: Vec::new(),
            owner: owner.map(str::to_owned),
        }
    };
    let mut found: Vec<Work> = Vec::new();
    let mut last = None;
    // Some mail loses how far in a point stands. Names with sentences after each are
    // projects then.
    let mut flat = false;
    for (n, p) in points.iter().enumerate() {
        if last != Some(p.list) {
            last = Some(p.list);
            if let Some((_, _, line)) = headed(p.list) {
                found.push(work(line));
            } else {
                let here: Vec<_> = points[n..]
                    .iter()
                    .take_while(|o| o.list == p.list)
                    .filter(|o| o.within == out)
                    .collect();
                let pairs = here
                    .windows(2)
                    .filter(|w| names(w[0].said) && tells(w[1].said));
                flat = names(p.said) && pairs.count() >= 2;
                // The first of a list belongs to nothing before it.
                found.push(Work::default());
            }
        }
        let bare = p.said.trim_end_matches([':', '.']).to_lowercase();
        let below = headed(p.list).is_some()
            || owned(p.said).is_none()
                && (p.within > out || about(p.said) || flat && tells(p.said));
        if REST.contains(&&*bare) {
            // What follows it stands alone.
            found.push(Work::default());
        } else if !below {
            found.push(work(p.said));
        } else if let Some(over) = found.last_mut() {
            if !over.what.is_empty() {
                if over.under.len() < UNDER {
                    over.under.push(clip(p.said));
                }
            } else if p.within == out {
                found.push(work(p.said));
            }
        }
    }
    found.retain(|w| !w.what.is_empty());
    found
}

/// A day that `text` names, that was ahead when it was said and has passed since. None
/// while another it names is still ahead.
pub fn passed(text: &str, said: Time, now: Time, zone: &TimeZone) -> Option<Date> {
    let (said, today) = (clock::date(zone, said), clock::date(zone, now));
    let words = away::plain(text);
    let last = (0..words.len())
        .filter(|at| {
            let next = |n: usize| words.get(at + n).map(String::as_str);
            let figures = next(1) == Some("/") && next(3) != Some("/");
            let before = at.checked_sub(1).map(|b| &*words[b]);
            let dated = before.is_some_and(|w| DATED.contains(&w));
            let whole = next(1) == Some("-") && next(3) == Some("-");
            let named = |w: Option<&str>| w.is_some_and(|w| super::due::month(w).is_some());
            figures && dated || whole || named(next(0)) || named(next(1))
        })
        .filter_map(|at| away::day(&words, at, said))
        .map(|(day, _)| day)
        .max()?;
    (last > said && last < today).then_some(last)
}

fn name_words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The words of an owner's name, without the place after it.
fn owner_words(owner: &str) -> Vec<String> {
    let mut words = name_words(owner);
    // The two letters of a place after the name.
    let place = |w: &str| w.len() == 2 && w.chars().all(|c| c.is_ascii_uppercase());
    if words.len() > 2 && owner.split_whitespace().next_back().is_some_and(place) {
        words.pop();
    }
    words
}

/// Whether an owner a report names is the one called `name`: "Dan Reyes US" is Dan Reyes,
/// and so is "Dan".
pub fn is_called(owner: &str, name: &str) -> bool {
    let (owner_words, name) = (owner_words(owner), name_words(name));
    !name.is_empty() && (owner_words == name || owner_words.len() == 1 && owner_words[0] == name[0])
}

/// Whether an address is made of an owner's first and last name: "dan.reyes@", "danr@",
/// "dareyes@" or "reyesdan@" for Dan Reyes. One of them is whole. "dreyes@" may be
/// Dora's, so one letter of the first name is not enough.
pub fn is_address_of(owner: &str, address: &str) -> bool {
    let words = owner_words(owner);
    let (Some(first), Some(last), Some((local, _))) =
        (words.first(), words.last(), address.split_once('@'))
    else {
        return false;
    };
    let local: String = local.to_lowercase().split(['.', '_', '-']).collect();
    let starts = |name: &str, part: Option<&str>, least: usize| {
        part.is_some_and(|p| p.chars().count() >= least && name.starts_with(p))
    };
    words.len() > 1
        && (starts(last, local.strip_prefix(first.as_str()), 1)
            || starts(first, local.strip_suffix(last.as_str()), 2)
            || starts(first, local.strip_prefix(last.as_str()), 2))
}

/// What the author of a message says they are working on. `None` when it does not say.
pub fn doing(subject: &str, words: &str) -> Option<Doing> {
    let items = listed(subject, words);
    if !items.is_empty() {
        return Some(Doing {
            report: true,
            items,
        });
    }
    let mine = |s: &String| {
        let lower = s.to_lowercase().replace('’', "'");
        !s.ends_with(['?', '？']) && MINE.iter().any(|w| lower.starts_with(w))
    };
    let items: Vec<_> = sentences(words)
        .iter()
        .filter(|s| mine(s))
        .take(MOST)
        .map(|s| Work {
            what: clip(s),
            ..Work::default()
        })
        .collect();
    (!items.is_empty()).then_some(Doing {
        report: false,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(subject: &str, words: &str) -> Vec<String> {
        let items = doing(subject, words).map(|d| d.items).unwrap_or_default();
        items.into_iter().map(|w| w.what).collect()
    }

    /// Each project as "what [owner] > a point | another".
    fn drawn(subject: &str, words: &str) -> Vec<String> {
        let items = doing(subject, words).map(|d| d.items).unwrap_or_default();
        let one = |w: Work| {
            let owner = w.owner.map(|o| format!(" [{o}]")).unwrap_or_default();
            format!("{}{owner} > {}", w.what, w.under.join(" | "))
        };
        items.into_iter().map(one).collect()
    }

    #[test]
    fn a_project_keeps_the_points_under_it() {
        let nested = "- Harbor map\n  - Two of five sheets drawn\n  - Printing is next\n  - A third point\n- Pilot rota";
        assert_eq!(
            drawn("Weekly update", nested),
            [
                "Harbor map > Two of five sheets drawn | Printing is next",
                "Pilot rota > "
            ]
        );
        // Mail that lost how far in each point stands.
        let flat = "This week:\n\n* Harbor map\n\n* Drew two of the five sheets.\n\n* Asked the printers for a date.\n\n* Pilot rota\n\n* Wrote the winter shifts down.\n\n* Misc\n\n* Two visits";
        assert_eq!(
            drawn("", flat),
            [
                "Harbor map > Drew two of the five sheets. | Asked the printers for a date.",
                "Pilot rota > Wrote the winter shifts down.",
                "Two visits > "
            ]
        );
        // One name before one sentence are two things.
        assert_eq!(
            drawn("Status", "- Pilot rota\n- Drew two of the five sheets."),
            ["Pilot rota > ", "Drew two of the five sheets. > "]
        );
    }

    #[test]
    fn a_project_keeps_the_owner_a_report_names() {
        let numbered = "Summary\n\n1. The harbor map is drawn except for one sheet.\n2. The rota is live.\n\nThis week\n\n1. Harbor map (PIC: Sam Lee US)\n\n1. Update: Four sheets are drawn.\n\n2. Status: At risk : due 10/14.\n\n3. Risk: the printers.\n\n1. Pilot rota (Owner: Dan Reyes)\n\n1. Update: Live.\n\nLater\n\n1. Harbor map: print it.";
        let projects = [
            "Harbor map [Sam Lee US] > Update: Four sheets are drawn. | Status: At risk : due 10/14.",
            "Pilot rota [Dan Reyes] > Update: Live.",
        ];
        assert_eq!(drawn("", numbered), projects);
        let headed = "Summary\n* The rota is live.\n\nThis week\n\nHarbor map (PIC: Sam Lee US)\n\n* Update: Four sheets are drawn.\n* Status: At risk : due 10/14.\n\nPilot rota (Owner: Dan Reyes)\n\n* Update: Live.\n\nLater\n\n* Harbor map: print it.";
        assert_eq!(drawn("", headed), projects);
        // A point of their own beside it is not under it.
        assert_eq!(
            drawn("Status", "- Harbor map (owner: Dan)\n- Winter pilot rota"),
            ["Harbor map [Dan] > ", "Winter pilot rota > "]
        );
    }

    #[test]
    fn an_owner_is_known_by_the_whole_name_or_the_first() {
        for owner in ["Sam Lee", "sam lee", "Sam Lee US", "Sam"] {
            assert!(is_called(owner, "Sam Lee"), "{owner}");
        }
        for owner in ["Sam Leeds", "Dan Lee", "Lee", "Sam Lee and Dan", ""] {
            assert!(!is_called(owner, "Sam Lee"), "{owner}");
        }
        assert!(!is_called("Sam", ""));
    }

    #[test]
    fn an_owner_is_known_by_an_address_made_of_both_names() {
        for address in [
            "dan.reyes@",
            "danreyes@",
            "danr@",
            "dareyes@",
            "reyesdan@",
            "Dan_Reyes@",
        ] {
            assert!(is_address_of("Dan Reyes US", address), "{address}");
        }
        for address in [
            "dreyes@", "dan@", "reyes@", "doreyes@", "danl@", "u123", "danreyes",
        ] {
            assert!(!is_address_of("Dan Reyes US", address), "{address}");
        }
        assert!(!is_address_of("Dan", "dan@"));
    }

    #[test]
    fn a_day_that_was_ahead_and_has_passed_is_found() {
        let on = |text: &str, now: &str| {
            let said = Time::parse("2026-10-06T10:00:00Z").unwrap();
            let now = Time::parse(now).unwrap();
            passed(text, said, now, &TimeZone::UTC).map(|d| d.to_string())
        };
        let late = "2026-10-30T10:00:00Z";
        for text in [
            "On track for 10/14.",
            "The map (10/14) is drawn",
            "due October 14",
            "due 14 Oct, approved 10/2",
            "ETA: 2026-10-14",
        ] {
            assert_eq!(on(text, late).as_deref(), Some("2026-10-14"), "{text}");
            assert_eq!(on(text, "2026-10-14T10:00:00Z"), None, "{text}");
        }
        for text in [
            // It had passed when it was said.
            "Approved on 10/2",
            "10/14 tables moved",
            "Live for 24/7 use",
            "Due 10/14, then 11/15 is due November 15",
            "Nothing dated",
        ] {
            assert_eq!(on(text, late), None, "{text}");
        }
    }

    #[test]
    fn the_outer_points_of_a_report_are_what_they_work_on() {
        let report = "Hi all,\n\n• Harbor migration: 3 of 5 tables moved\n    ◦ The key rotation is next\n• Pilot rota for the winter\n\nBlockers\n• Waiting for the new crane\n\nPTO:\n• None";
        assert_eq!(
            items("Weekly update", report),
            [
                "Harbor migration: 3 of 5 tables moved",
                "Pilot rota for the winter"
            ]
        );
        assert!(doing("Weekly update", report).unwrap().report);
        // The same list under words that tell of no report is a list of anything.
        assert_eq!(items("Lunch", "Bring:\n- soup\n- bread"), [""; 0]);
        // One point is no list, and a list of questions tells of no work.
        assert_eq!(items("Status", "- Harbor migration"), [""; 0]);
        assert_eq!(
            items("Status", "- Is the crane back?\n- Who has the key?"),
            [""; 0]
        );
    }

    #[test]
    fn a_sentence_counts_only_when_it_tells_of_their_own_work() {
        assert_eq!(
            items(
                "",
                "Sorry for the wait. I’m working on the harbor plan. Thanks!"
            ),
            ["I’m working on the harbor plan."]
        );
        assert_eq!(items("", "我正在做码头计划。"), ["我正在做码头计划。"]);
        for other in [
            "Are you working on the harbor plan?",
            "Working on it?",
            "Omar is working on the harbor plan.",
            "I'm not working on the harbor plan.",
        ] {
            assert_eq!(items("", other), [""; 0], "{other}");
        }
    }

    #[test]
    fn numbers_and_signs_that_start_a_line_are_no_points() {
        for line in ["3.5 days", "-3 degrees", "**bold**", "2026 plan", "-"] {
            assert_eq!(point(line), None, "{line}");
        }
        assert_eq!(point("  2) Pilot rota"), Some((2, "Pilot rota")));
        let long = "word ".repeat(60);
        assert!(clip(&long).ends_with("word…") && clip(&long).chars().count() <= LONGEST + 1);
        // Whole sentences, and never the start of one.
        let more = format!(
            "Drew the map (e.g. sheet 2). {}.",
            "word ".repeat(40).trim()
        );
        assert_eq!(clip(&more), "Drew the map (e.g. sheet 2).");
    }
}
