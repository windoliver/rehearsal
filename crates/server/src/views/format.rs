//! How times, counts and scores are written on the screens and in the terminal. Times
//! are in the machine's time zone.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kernel::nouns::{Span, Time};

/// A moment, such as `Wed 4 Mar 14:00`, with the year when it is not `now`'s.
pub fn moment(t: Time, now: Time) -> String {
    moment_in(t, now, &TimeZone::system())
}

pub fn moment_in(t: Time, now: Time, zone: &TimeZone) -> String {
    let (Ok(at), Ok(today)) = (Timestamp::from_second(t.0), Timestamp::from_second(now.0)) else {
        return t.to_string();
    };
    let at = at.to_zoned(zone.clone());
    let today = today.to_zoned(zone.clone());
    if at.year() == today.year() {
        at.strftime("%a %-d %b %H:%M").to_string()
    } else {
        at.strftime("%a %-d %b %Y %H:%M").to_string()
    }
}

/// A day, such as `Tue 17 Mar`, with the year when it is not `now`'s, as a status note
/// writes it.
pub fn day(t: Time, now: Time) -> String {
    let zone = TimeZone::system();
    let (Ok(at), Ok(today)) = (Timestamp::from_second(t.0), Timestamp::from_second(now.0)) else {
        return t.to_string();
    };
    let at = at.to_zoned(zone.clone());
    if at.year() == today.to_zoned(zone).year() {
        at.strftime("%a %-d %b").to_string()
    } else {
        at.strftime("%a %-d %b %Y").to_string()
    }
}

/// How long ago, such as `just now`, `4 min ago`, `3 h ago` or `6 days ago`.
pub fn ago(t: Time, now: Time) -> String {
    let s = now.0 - t.0;
    match s {
        s if s < 60 => "just now".into(),
        s if s < 3_600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3_600),
        s if s < 2 * 86_400 => "1 day ago".into(),
        s => format!("{} days ago", s / 86_400),
    }
}

/// A length of time, such as `1 h 12 m`, `40 m` or `2 days 3 h`.
pub fn span(d: Span) -> String {
    let s = d.0.max(0);
    let (days, hours, minutes) = (s / 86_400, s % 86_400 / 3_600, s % 3_600 / 60);
    match (days, hours, minutes) {
        (0, 0, m) => format!("{m} m"),
        (0, h, 0) => format!("{h} h"),
        (0, h, m) => format!("{h} h {m} m"),
        (1, 0, _) => "1 day".into(),
        (1, h, _) => format!("1 day {h} h"),
        (d, 0, _) => format!("{d} days"),
        (d, h, _) => format!("{d} days {h} h"),
    }
}

/// A count with thousands marked: `9,480`.
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A probability as a percentage, to a tenth where it has one: `62%`, `62.5%`.
pub fn percent(p: f64) -> f64 {
    (p * 1_000.0).round() / 10.0
}

/// A score to `places` decimals: `0.29`.
pub fn score(s: f64, places: usize) -> String {
    format!("{s:.places$}")
}

/// A size in bytes, such as `412 MB`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1_000.0 && unit < UNITS.len() - 1 {
        v /= 1_000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} bytes")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[unit])
    } else {
        format!("{v:.0} {}", UNITS[unit])
    }
}

/// A name as written for a person: the first letter made capital.
pub fn capital(text: &str) -> String {
    let mut c = text.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_spans_and_sizes_read_as_written_on_the_screens() {
        assert_eq!(count(9_480), "9,480");
        assert_eq!(count(123), "123");
        assert_eq!(count(1_234_567), "1,234,567");
        assert_eq!(span(Span(72 * 60)), "1 h 12 m");
        assert_eq!(span(Span(40 * 60)), "40 m");
        assert_eq!(span(Span(2 * 86_400 + 3 * 3_600)), "2 days 3 h");
        assert_eq!(bytes(412_000_000), "412 MB");
        assert_eq!(bytes(1_500), "1.5 KB");
        assert_eq!(percent(0.625), 62.5);
        assert_eq!(percent(0.62), 62.0);
        assert_eq!(ago(Time(0), Time(4 * 60)), "4 min ago");
        assert_eq!(ago(Time(0), Time(6 * 86_400 + 5)), "6 days ago");
    }

    #[test]
    fn a_moment_is_written_in_the_zone_given() {
        let utc = TimeZone::UTC;
        let t = Time::parse("2026-03-04T14:00:00Z").unwrap();
        assert_eq!(moment_in(t, t, &utc), "Wed 4 Mar 14:00");
        let later = Time::parse("2027-01-02T00:00:00Z").unwrap();
        assert_eq!(moment_in(t, later, &utc), "Wed 4 Mar 2026 14:00");
    }
}
