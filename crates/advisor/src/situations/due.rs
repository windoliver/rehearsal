//! The day a decision you describe is due, when your words name one (issue 260): "by
//! Friday", "before 4 January", "until tomorrow". Read from the words alone, with no
//! model. Words that name no day leave the deadline to the default the pack states.

use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use kernel::nouns::Time;

use crate::delivery::clock;

/// Words a deadline follows.
const BY: &[&str] = &["by", "before", "until", "till", "due"];
/// Words that may stand between them and the day: "by the end of Friday", "due on Monday".
const FILLER: &[&str] = &["this", "on", "the", "end", "of"];

const WEEKDAYS: [(Weekday, &[&str]); 7] = [
    (Weekday::Monday, &["monday", "mon"]),
    (Weekday::Tuesday, &["tuesday", "tue", "tues"]),
    (Weekday::Wednesday, &["wednesday", "wed"]),
    (Weekday::Thursday, &["thursday", "thu", "thur", "thurs"]),
    (Weekday::Friday, &["friday", "fri"]),
    (Weekday::Saturday, &["saturday", "sat"]),
    (Weekday::Sunday, &["sunday", "sun"]),
];

const MONTHS: [&[&str]; 12] = [
    &["january", "jan"],
    &["february", "feb"],
    &["march", "mar"],
    &["april", "apr"],
    &["may"],
    &["june", "jun"],
    &["july", "jul"],
    &["august", "aug"],
    &["september", "sep", "sept"],
    &["october", "oct"],
    &["november", "nov"],
    &["december", "dec"],
];

/// The last second of the day your words name after "by", "before", "until", "till" or
/// "due", in `zone`. A weekday is the next one, today included. A date with no year is
/// the one nearest today. A day already past names no deadline.
pub fn named_day(words: &str, zone: &TimeZone, now: Time) -> Option<Time> {
    let today = clock::date(zone, now);
    let words: Vec<String> = words
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let day = words
        .iter()
        .enumerate()
        .filter(|(_, w)| BY.contains(&w.as_str()))
        .find_map(|(i, _)| {
            let rest = &words[i + 1..];
            let skip = rest
                .iter()
                .take_while(|w| FILLER.contains(&w.as_str()))
                .count();
            day_at(&rest[skip..], today)
        })?;
    (day >= today).then(|| Time(clock::start_of_next(zone, day).0 - 1))
}

/// The day these words start with, read on `today`.
fn day_at(words: &[String], today: Date) -> Option<Date> {
    let first = words.first()?.as_str();
    match first {
        "today" | "tonight" => return Some(today),
        "tomorrow" => return today.tomorrow().ok(),
        _ => {}
    }
    if let Some((weekday, _)) = WEEKDAYS.iter().find(|(_, names)| names.contains(&first)) {
        return today.nth_weekday(1, *weekday).ok().map(|next| {
            if today.weekday() == *weekday {
                today
            } else {
                next
            }
        });
    }
    // "4 January [2027]" or "January 4 [2027]".
    let (day, month, year) = match (day_of_month(first), words.get(1).and_then(|w| month(w))) {
        (Some(d), Some(m)) => (d, m, words.get(2)),
        _ => (
            words.get(1).and_then(|w| day_of_month(w))?,
            month(first)?,
            words.get(2),
        ),
    };
    if let Some(year) = year
        .and_then(|y| y.parse::<i16>().ok())
        .filter(|y| *y >= 1000)
    {
        return Date::new(year, month, day).ok();
    }
    // The nearest of last year's, this year's and next year's.
    (-1..=1)
        .filter_map(|n| Date::new(today.year() + n, month, day).ok())
        .min_by_key(|d| (*d - today).get_days().abs())
}

/// "4", or "4th".
fn day_of_month(word: &str) -> Option<i8> {
    let digits = word
        .strip_suffix("st")
        .or_else(|| word.strip_suffix("nd"))
        .or_else(|| word.strip_suffix("rd"))
        .or_else(|| word.strip_suffix("th"))
        .unwrap_or(word);
    digits.parse::<i8>().ok().filter(|d| (1..=31).contains(d))
}

/// January is 1.
fn month(word: &str) -> Option<i8> {
    MONTHS
        .iter()
        .position(|names| names.contains(&word))
        .and_then(|i| i8::try_from(i + 1).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tuesday 15 December 2026, mid-morning in UTC.
    fn now() -> Time {
        Time::parse("2026-12-15T10:00:00Z").unwrap()
    }

    fn by(words: &str) -> Option<String> {
        named_day(words, &TimeZone::UTC, now()).map(|t| t.to_string())
    }

    fn end_of(day: &str) -> Option<String> {
        Some(
            Time::parse(&format!("{day}T23:59:59Z"))
                .unwrap()
                .to_string(),
        )
    }

    #[test]
    fn a_day_after_by_before_until_or_due_is_read() {
        assert_eq!(by("Maya needs it by Friday."), end_of("2026-12-18"));
        assert_eq!(by("before Mon"), end_of("2026-12-21"));
        assert_eq!(by("hold it until tomorrow"), end_of("2026-12-16"));
        assert_eq!(by("by the end of Thursday"), end_of("2026-12-17"));
        assert_eq!(by("The review is due on Wednesday"), end_of("2026-12-16"));
        assert_eq!(by("by today"), end_of("2026-12-15"));
        // Today's weekday is today.
        assert_eq!(by("by Tuesday"), end_of("2026-12-15"));
    }

    #[test]
    fn a_date_is_the_nearest_one_and_a_past_one_names_nothing() {
        assert_eq!(by("by 18 December"), end_of("2026-12-18"));
        assert_eq!(by("by Dec 18th"), end_of("2026-12-18"));
        assert_eq!(by("before 4 January"), end_of("2027-01-04"));
        assert_eq!(by("until Jan 4, 2027"), end_of("2027-01-04"));
        assert_eq!(by("by 14 December"), None);
        assert_eq!(by("by 3 March 2026"), None);
        assert_eq!(by("by 31 February"), None);
    }

    #[test]
    fn a_day_with_no_deadline_word_or_a_vague_one_is_not_read() {
        assert_eq!(by("Should I keep its scope and let its date pass?"), None);
        assert_eq!(by("Maya wrote on Friday that the date moved"), None);
        assert_eq!(by("Move the launch to 4 January?"), None);
        assert_eq!(by("by next week"), None);
        assert_eq!(by("by next Friday"), None);
        assert_eq!(by("by March"), None);
    }

    #[test]
    fn the_day_ends_where_you_are() {
        let zone = TimeZone::get("Pacific/Auckland").unwrap();
        // 23:00 on Tuesday in UTC is 12:00 on Wednesday in Auckland.
        let late = Time::parse("2026-12-15T23:00:00Z").unwrap();
        assert_eq!(
            named_day("by tomorrow", &zone, late).map(|t| t.to_string()),
            // Thursday ends there at 11:00 UTC.
            Some(Time::parse("2026-12-17T10:59:59Z").unwrap().to_string()),
        );
    }
}
