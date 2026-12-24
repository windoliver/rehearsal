//! What somebody says they are working on: the points of a report of theirs, or a sentence
//! such as "I'm working on the harbor plan". A plain rule reads it from their own words and
//! copies them. What they ask, and what others do, is left out: nothing is worked out.

use super::asks::rule::sentences;

/// How many points of one message are kept, and the characters of each.
pub const MOST: usize = 5;
const CLIP: usize = 160;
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
    pub items: Vec<String>,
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

fn reports(text: &str) -> bool {
    let lower = text.to_lowercase();
    REPORT.iter().any(|w| holds(&lower, w)) || CHINESE_REPORT.iter().any(|w| text.contains(w))
}

/// A line of its own above points: short, and no sentence.
fn heading(line: &str) -> bool {
    line.ends_with([':', '：'])
        || (line.split_whitespace().count() <= 5 && !line.ends_with(['.', '?', '!', ',']))
}

fn clip(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.trim_matches('*').trim();
    if text.chars().count() <= CLIP {
        return text.to_owned();
    }
    let cut: String = text.chars().take(CLIP).collect();
    let whole = cut.rsplit_once(' ').map_or(&*cut, |(whole, _)| whole);
    format!("{whole}…")
}

/// The points of a report, those that stand furthest out.
fn listed(subject: &str, words: &str) -> Vec<String> {
    let mut found: Vec<(usize, &str)> = Vec::new();
    let mut told = reports(subject);
    let mut apart = false;
    let mut first = true;
    for line in words.lines().filter(|l| !l.trim().is_empty()) {
        if let Some((within, said)) = point(line) {
            let bare = said.trim_end_matches('.').to_lowercase();
            if !apart && !said.ends_with(['?', '？']) && !NOTHING.contains(&&*bare) {
                found.push((within, said));
            }
            continue;
        }
        let line = line.trim();
        let head = heading(line);
        if head || first {
            told |= reports(line);
        }
        // Words between two lists end the part that is not theirs only when they name another.
        if head {
            let lower = line.to_lowercase();
            apart = APART.iter().any(|w| holds(&lower, w));
        }
        first = false;
    }
    let out = found.iter().map(|(within, _)| *within).min().unwrap_or(0);
    found.retain(|(within, _)| *within == out);
    if !told || found.len() < POINTS {
        return Vec::new();
    }
    found
        .into_iter()
        .take(MOST)
        .map(|(_, said)| clip(said))
        .collect()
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
        .map(|s| clip(s))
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
        doing(subject, words).map(|d| d.items).unwrap_or_default()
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
        assert!(clip(&long).ends_with("word…") && clip(&long).chars().count() <= CLIP + 1);
    }
}
