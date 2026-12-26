//! The days somebody says they are away: "OOO Mar 9 - Mar 12 & Mar 20", "I'm on leave,
//! back on 4 May", "下周休假". A plain rule reads it from their own words. It wants the
//! days next to the word for being away, and about themselves: "Omar is out of office on
//! Friday" says nothing of the one who writes it.

use jiff::ToSpan;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kernel::nouns::Time;

use super::asks::rule::sentences;
use super::due::{MONTHS, day_at, day_of_month, month};
use crate::delivery::clock;

/// Days in a row that somebody says they are away, both included, and where they say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Away {
    pub from: Date,
    pub until: Date,
    pub said: String,
}

/// Ways to say it, in lower case.
pub const AWAY: &[&str] = &[
    "ooo",
    "ooto",
    "pto",
    "out of office",
    "out of the office",
    "vacation",
    "on leave",
    "annual leave",
    "sick leave",
    "parental leave",
    "on holiday",
    "time off",
    "day off",
    "i'm off",
    "i am off",
    "i'll be off",
    "i will be off",
    "i'm out",
    "i am out",
    "i'll be out",
    "i will be out",
];
/// The same in Chinese, each read as "ooo".
pub const CHINESE_AWAY: &[&str] = &["年假", "休假", "请假"];
/// Words that go with those.
const CHINESE: &[(&str, &str)] = &[
    ("今天", "today"),
    ("明天", "tomorrow"),
    ("下周", "next week"),
    ("这周", "this week"),
    ("本周", "this week"),
    ("我", "i"),
    ("到", "to"),
    ("至", "to"),
];
/// Words that may stand between it and the days, or before both.
const FILLER: &[&str] = &[
    "on",
    "the",
    "this",
    "for",
    "from",
    "starting",
    "starts",
    "and",
    "also",
    "again",
    "currently",
    "taking",
    "take",
    "a",
    "of",
    "be",
    "been",
    "is",
    "are",
    "am",
    "will",
    "going",
    "still",
    "in",
    "with",
    "no",
    "access",
    "email",
    "note",
    "reminder",
    "fyi",
    "heads",
    "up",
    "update",
    "status",
    "schedule",
    "plan",
    "week",
    "next",
    "automatic",
    "auto",
    "reply",
    ":",
    "-",
    "to",
    "until",
    "till",
    "through",
    "thru",
];
/// Whom it is about, when these words stand before it.
const MINE: &[&str] = &[
    "i", "i'm", "i'll", "i've", "my", "me", "we", "we're", "we'll", "our",
];
/// It is not so, or no longer.
const NOT: &[&str] = &["not", "never", "cancelled", "canceled", "won't", "isn't"];
/// The last day follows these.
const TO: &[&str] = &["-", "to", "until", "till", "through", "thru"];
/// And with these, only the last day is named.
const UNTIL: &[&str] = &["until", "till", "through", "thru"];
/// A day after one of these only bounds what is done: "before 23 November".
const BOUNDS: &[&str] = &[
    "before", "by", "until", "till", "after", "since", "past", "due",
];
/// And these may stand between the two: "by the end of next week".
const BETWEEN: &[&str] = &["on", "the", "of", "end", "start", "early", "late"];
/// The first day that they are there again follows these.
const BACK: &[&str] = &["back", "return", "returning", "returns"];

/// The mark of a list's entry, and space.
const LIST: &[char] = &[' ', '\t', '\u{a0}', '*', '•', '·', '-'];
/// Stands for the dot of a month's short name.
const DOT: char = '\u{2024}';

/// The first days away that `words` tell of and that have not passed on `now`. `names` are
/// the names of the one who wrote them, as in "Maya OOO Friday".
pub fn away(words: &str, names: &str, said: Time, now: Time, zone: &TimeZone) -> Option<Away> {
    let lower = words.to_lowercase().replace('’', "'");
    if !AWAY
        .iter()
        .chain(CHINESE_AWAY)
        .any(|way| lower.contains(way))
    {
        return None;
    }
    let (said, today) = (clock::date(zone, said), clock::date(zone, now));
    let names = plain(names);
    // "Dec. 28" ends no sentence.
    let short = MONTHS.iter().flat_map(|names| &names[1..]);
    let words = short.fold(words.to_owned(), |text, m| {
        let m = m[..1].to_uppercase() + &m[1..];
        text.replace(&format!("{m}. "), &format!("{m}{DOT} "))
    });
    // The days named, and those up to the day that they are back.
    let (mut named, mut till) = (Vec::new(), Vec::new());
    for sentence in sentences(&words).iter().flat_map(|s| s.split([';', '；'])) {
        if sentence.ends_with(['?', '？']) {
            continue;
        }
        // Whether the last part said it, so that days alone go on with it.
        let mut on = false;
        for part in plain(sentence).split(|w| is(w, &[",", "&", "(", ")"])) {
            let (days, others) = days(part, said);
            let say = say(part);
            on = match say {
                Some((at, _)) => mine(&part[..at], &names) && !part.iter().any(|w| is(w, NOT)),
                None => on && others.is_empty(),
            };
            // Nothing unknown stands between the word and the days.
            let near = |from: usize| {
                say.is_none_or(|(start, end)| {
                    let between = if from >= end { end..from } else { 0..start };
                    let unknown = |at: &usize| between.contains(at) && !is(&part[*at], MINE);
                    !others.iter().any(unknown)
                })
            };
            for d in days
                .into_iter()
                .filter(|d| on && near(d.at) && d.until >= today)
            {
                let days = Away {
                    from: d.from,
                    until: d.until,
                    said: sentence.trim_matches(LIST).replace(DOT, "."),
                };
                (if d.back { &mut till } else { &mut named }).push(days);
            }
        }
    }
    let first = |days: Vec<Away>| days.into_iter().min_by_key(|days| days.from);
    first(named).or_else(|| first(till))
}

/// The days on which `words` say something is done, each stretch with its last day: "hold
/// the fair on 23-26 November". A day that only bounds it is none: "before 23
/// November" and "wait until Friday" name the days before.
pub fn named(words: &str, said: Time, zone: &TimeZone) -> Vec<(Date, Date)> {
    let (words, said) = (plain(words), clock::date(zone, said));
    let (mut found, mut at) = (Vec::new(), 0);
    while at < words.len() {
        let Some((from, until, next)) = stretch(&words, at, said) else {
            at += 1;
            continue;
        };
        let before = words[..at].iter().rev().find(|w| !is(w, BETWEEN));
        if until >= from && !before.is_some_and(|w| is(w, BOUNDS)) {
            found.push((from, until));
        }
        at = next;
    }
    found
}

fn is(word: &str, of: &[&str]) -> bool {
    of.contains(&word)
}

/// The words of a text, in lower case, with a dash, a comma and the like as words of their
/// own: "Mar9-Mar12" is five.
pub(super) fn plain(text: &str) -> Vec<String> {
    let mut text = text.to_lowercase().replace('’', "'");
    // 12月28日 is december 28.
    for (n, names) in MONTHS.iter().enumerate().rev() {
        text = text.replace(&format!("{}月", n + 1), &format!(" {} ", names[0]));
    }
    text = text.replace(['日', '号'], " ");
    for way in CHINESE_AWAY {
        text = text.replace(way, " ooo ");
    }
    for (chinese, words) in CHINESE {
        text = text.replace(chinese, &format!(" {words} "));
    }
    let letter = |c: char| c.is_alphabetic() || c == '\'';
    let mut out: Vec<String> = Vec::new();
    let mut last = ' ';
    for c in text.chars() {
        let c = match c {
            '–' | '—' | '~' | '～' => '-',
            '，' | '、' => ',',
            '：' => ':',
            c => c,
        };
        let goes_on = letter(c) && letter(last) || c.is_ascii_digit() && last.is_ascii_digit();
        match out.last_mut() {
            Some(word) if goes_on => word.push(c),
            _ if c.is_alphanumeric() || "-,&:()/".contains(c) => out.push(c.to_string()),
            _ => {}
        }
        last = c;
    }
    // "28th" is the number.
    out.retain(|w| !is(w, &["st", "nd", "rd", "th"]));
    out
}

/// Where a part says that somebody is away.
fn say(part: &[String]) -> Option<(usize, usize)> {
    AWAY.iter().find_map(|phrase| {
        let phrase: Vec<&str> = phrase.split(' ').collect();
        let at = part.windows(phrase.len()).position(|w| w == phrase)?;
        Some((at, at + phrase.len()))
    })
}

/// Whether the words before it leave it with the one who writes.
fn mine(before: &[String], names: &[String]) -> bool {
    let last = before.iter().rev().find(|w| !is(w, FILLER));
    last.is_none_or(|w| {
        is(w, MINE) || names.contains(w) || w.parse::<i16>().is_ok() || month(w).is_some()
    })
}

/// Days that a part names.
struct Named {
    /// Its word that names the first.
    at: usize,
    from: Date,
    until: Date,
    /// Only the day they are back is named.
    back: bool,
}

/// The days a part names, and where its other words are.
fn days(part: &[String], said: Date) -> (Vec<Named>, Vec<usize>) {
    let (mut days, mut others) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < part.len() {
        let Some((mut from, mut until, next)) = stretch(part, at, said) else {
            if !is(&part[at], FILLER) && !is(&part[at], BACK) {
                others.push(at);
            }
            at += 1;
            continue;
        };
        let before = part[..at]
            .iter()
            .rev()
            .find(|w| !is(w, &["on", "the", "in", "to"]));
        let back = before.is_some_and(|w| is(w, BACK));
        if back {
            until = from.yesterday().unwrap_or(from);
        }
        if back || at > 0 && is(&part[at - 1], UNTIL) {
            from = said;
        }
        if until >= from {
            days.push(Named {
                at,
                from,
                until,
                back,
            });
        }
        at = next;
    }
    (days, others)
}

/// The first and the last day named from here on, and where the words go on.
fn stretch(part: &[String], at: usize, said: Date) -> Option<(Date, Date, usize)> {
    let word = |at: usize| part.get(at).map(String::as_str);
    if word(at + 1) == Some("week") && is(word(at)?, &["this", "next"]) {
        let monday = i64::from(said.weekday().to_monday_zero_offset());
        let day = |n: i64| said.checked_add(n.days()).ok();
        return match word(at) {
            Some("next") => Some((day(7 - monday)?, day(13 - monday)?, at + 2)),
            _ => Some((said, day(6 - monday)?, at + 2)),
        };
    }
    // "23-26 November"
    if let Some(first) = word(at).and_then(day_of_month)
        && word(at + 1).is_some_and(|w| is(w, TO))
        && word(at + 2).and_then(day_of_month).is_some()
        && word(at + 3).and_then(month).is_some()
    {
        let (until, end) = day(part, at + 2, said)?;
        let from = Date::new(until.year(), until.month(), first).ok()?;
        return Some((from, until, end));
    }
    let (from, next) = day(part, at, said)?;
    if word(next).is_some_and(|w| is(w, TO)) {
        if let Some((until, end)) = day(part, next + 1, said) {
            return Some((from, until, end));
        }
        // "Mar 4 - 7"
        if let Some(d) = word(next + 1).and_then(day_of_month) {
            let until = Date::new(from.year(), from.month(), d).ok()?;
            return Some((from, until, next + 2));
        }
    }
    Some((from, from, next))
}

/// One day, and where the words go on.
pub(super) fn day(part: &[String], at: usize, said: Date) -> Option<(Date, usize)> {
    let word = |at: usize| part.get(at).map(String::as_str);
    let number = |at: usize| word(at).and_then(|w| w.parse::<i16>().ok());
    // 2027-03-04
    if let (Some(y), Some("-"), Some(m), Some("-"), Some(d)) = (
        number(at),
        word(at + 1),
        number(at + 2),
        word(at + 3),
        number(at + 4),
    ) && y >= 1000
    {
        let day = Date::new(y, i8::try_from(m).ok()?, i8::try_from(d).ok()?).ok()?;
        return Some((day, at + 5));
    }
    // 12/28, or 28/12: the one nearer to the day it was said.
    if let (Some(a), Some("/"), Some(b)) = (number(at), word(at + 1), number(at + 2)) {
        let named = |m: i16, d: i16| {
            let names = MONTHS.get(usize::try_from(m).ok()?.checked_sub(1)?)?;
            day_at(&[names[0].to_owned(), d.to_string()], said)
        };
        let both = [named(a, b), named(b, a)].into_iter().flatten();
        let day = both.min_by_key(|d| (*d - said).get_days().abs())?;
        return Some((day, at + 3));
    }
    let day = day_at(part.get(at..)?, said)?;
    let dated = month(word(at)?).is_some() || day_of_month(word(at)?).is_some();
    let year = dated && number(at + 2).is_some_and(|y| y >= 1000);
    Some((day, at + if dated { 2 } else { 1 } + usize::from(year)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written on Monday 7 December 2026 and read on the Wednesday.
    fn read(words: &str) -> Option<(String, String)> {
        let at = |t| Time::parse(t).unwrap();
        let (said, now) = (at("2026-12-07T18:00:00Z"), at("2026-12-09T18:00:00Z"));
        let days = away(words, "Maya Lin", said, now, &TimeZone::UTC)?;
        assert!(words.contains(&days.said), "{days:?}");
        Some((days.from.to_string(), days.until.to_string()))
    }

    fn days(from: &str, until: &str) -> Option<(String, String)> {
        Some((from.into(), until.into()))
    }

    #[test]
    fn the_days_next_to_the_word_for_being_away_are_read() {
        for words in [
            "OOTO Dec14-Dec17 & Jan 12",
            "I'm on vacation from 14 December to 17 December.",
            "I’ll be out of office Dec. 14 – 17. Omar covers for me from Jan 9.",
            "Maya OOO 12/14-12/17",
            "Heads up: I will be OOO 2026-12-14 to 2026-12-17",
            "Dec 14 - 17: on leave",
            "12月14日到17日休假",
            "Automatic reply: Out of office Dec 14 - 17",
            "I am out of office 14-17 December",
            "OOO 14 to 17 Dec 2026",
        ] {
            assert_eq!(read(words), days("2026-12-14", "2026-12-17"), "{words}");
        }
        assert_eq!(read("OOO Thursday"), days("2026-12-10", "2026-12-10"));
        assert_eq!(read("I am off next week"), days("2026-12-14", "2026-12-20"));
        assert_eq!(read("下周我请假"), days("2026-12-14", "2026-12-20"));
    }

    #[test]
    fn the_last_day_or_the_day_they_are_back_is_enough() {
        let until = |day| days("2026-12-07", day);
        assert_eq!(read("I'm on leave until 11 January."), until("2027-01-11"));
        for words in [
            "I'm out of the office with no access to email and will return on January 11.",
            "On vacation, back on Jan 11",
        ] {
            assert_eq!(read(words), until("2027-01-10"), "{words}");
        }
        // The days themselves say more than the day after them.
        let both = "OOO Dec 14 - Jan 10 (back on Jan 11)";
        assert_eq!(read(both), days("2026-12-14", "2027-01-10"));
    }

    #[test]
    fn the_words_that_say_it_are_kept_without_the_mark_of_a_list() {
        let at = |t| Time::parse(t).unwrap();
        let (said, now) = (at("2026-12-07T18:00:00Z"), at("2026-12-09T18:00:00Z"));
        let report = "Plans:\n  *   OOTO Dec. 14 - Jan 10\n  *   Survey the quay";
        let days = away(report, "Maya Lin", said, now, &TimeZone::UTC).unwrap();
        assert_eq!(days.said, "OOTO Dec. 14 - Jan 10");
    }

    #[test]
    fn of_several_stretches_the_next_that_has_not_passed_counts() {
        let report = "The map is done. OOO Dec 11 - Jan 10. At the Harbor office Jan 11 - 14. \
                      OOO Jan 15";
        assert_eq!(read(report), days("2026-12-11", "2027-01-10"));
        let single = "OOTO Dec 7, Dec 8 and Dec 16";
        assert_eq!(read(single), days("2026-12-16", "2026-12-16"));
        assert_eq!(read("OOO today"), None);
        assert_eq!(read("OOO Nov 30 - Dec 4"), None);
    }

    #[test]
    fn the_days_an_option_names_are_read_and_a_day_that_bounds_it_is_not() {
        let said = Time::parse("2026-11-20T18:00:00Z").unwrap();
        let read = |words: &str| -> Vec<(String, String)> {
            let named = named(words, said, &TimeZone::UTC).into_iter();
            named.map(|(a, b)| (a.to_string(), b.to_string())).collect()
        };
        let days = |a: &str, b: &str| vec![(a.to_owned(), b.to_owned())];
        for words in [
            "Hold the fair on 23-26 November",
            "Hold the fair on 23 to 26 November",
            "Meet Nov 23 – Nov 26",
            "Meet Nov 23-26",
        ] {
            assert_eq!(read(words), days("2026-11-23", "2026-11-26"), "{words}");
        }
        assert_eq!(
            read("Meet on 25 November"),
            days("2026-11-25", "2026-11-25")
        );
        assert_eq!(read("Call tomorrow"), days("2026-11-21", "2026-11-21"));
        assert_eq!(read("Meet next week"), days("2026-11-23", "2026-11-29"));
        assert_eq!(read("Meet on 9 February"), days("2027-02-09", "2027-02-09"));
        for words in [
            "Settle it before 23 November",
            "Wait until Tuesday",
            "Ask for it by the end of next week",
            "Meet after the 3rd February",
            "Tell the ferry crew",
            "Send 23 crates",
        ] {
            assert_eq!(read(words), Vec::new(), "{words}");
        }
    }

    #[test]
    fn days_that_are_not_theirs_or_not_away_are_not_read() {
        for words in [
            "Omar is out of office on Friday",
            "Omar will be OOO Dec 14",
            "Omar: OOO Dec 14",
            "OOO: Omar Dec 10",
            "RE: OOO Dec 14",
            "Enjoy your vacation next week!",
            "Are you OOO next week?",
            "I'm not OOO on Friday",
            "The new version will be out Dec 14",
            "Let's kick off on Dec 14",
            "I'm on vacation",
            "OOTO notes from the review, due Dec 14",
            "Back from vacation. We ship on Dec 14",
        ] {
            assert_eq!(read(words), None, "{words}");
        }
    }
}
