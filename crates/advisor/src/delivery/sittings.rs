//! The sittings of the meetings on your calendar (#136): when each one starts, and a name
//! for it that stays the same while its record changes.
//!
//! - A repeating event is one record with its rule. It is expanded for a rule of days or
//!   weeks (`INTERVAL`, `BYDAY`, `COUNT`, `UNTIL`, `WKST`), in the time zone the event
//!   repeats in, or the machine's if its record names none.
//! - A sitting taken out of the rule (`exdates`) is off, also if it was moved before that.
//!   One changed or cancelled is a record of its own that names its series and the start it
//!   had (`series_id`, `original_start`): it stands in for that sitting, at its own time,
//!   or it is off. With its series cancelled or deleted, so is every sitting.
//! - A record with no `exdates` came from a source that does not say which sittings are
//!   off. It is read at its first start only, and so is a rule of another kind.
//! - A sitting is matched by its day in the series: such a rule has one sitting a day, and
//!   a source may name an exception by its day alone.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use kernel::nouns::{Event, Time, Value};
use serde::Deserialize;
use serde_json::Value as Json;
use store::Db;

use super::clock;
use super::meetings::{CALENDAR, called_off, on_calendar};
use crate::situations::Result;

type Fields = BTreeMap<String, Value>;

/// One sitting that is on.
pub(super) struct Sitting<'e> {
    /// The record it is read from: its series, or its own if it was changed.
    pub event: &'e Event,
    pub start: Time,
    /// The key of its check-in: its meeting, its day in the series, and its start.
    pub key: String,
}

/// The meetings on the calendar, as one run reads them.
pub(super) struct Calendar<'e> {
    meetings: Vec<Planned<'e>>,
}

/// A record that is a meeting, or a series of them.
struct Planned<'e> {
    event: &'e Event,
    /// The first version of the record, or of its series: every version has this one.
    name: String,
    start: Time,
    /// For a changed sitting, its day in its series.
    day: Option<Date>,
    repeats: Option<Repeats>,
}

struct Repeats {
    zone: TimeZone,
    /// The days it does not sit, or sits by a record of its own.
    off: BTreeSet<Date>,
    rule: Option<Rule>,
}

/// One route by which a record arrived (`seen_via`, §10).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
struct Route {
    source: String,
    account_id: String,
    native_id: String,
}

/// A changed or cancelled sitting's place: its series, and the start it had there.
struct Tie {
    series: Route,
    original: String,
}

fn text<'f>(fields: &'f Fields, name: &str) -> Option<&'f str> {
    fields.get(name).and_then(Value::as_text)
}

fn routes(fields: &Fields) -> Vec<Route> {
    text(fields, "seen_via")
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

fn tie(fields: &Fields) -> Option<Tie> {
    let route = routes(fields).into_iter().next()?;
    let (series, original) = match (text(fields, "series_id"), text(fields, "original_start")) {
        (Some(series), Some(original)) => (series, original),
        // Stored before those were kept. A calendar file's record and Google's are both
        // named by the series and then the start.
        _ => route
            .native_id
            .rsplit_once([' ', '_'])
            .filter(|(_, start)| when(start, &TimeZone::UTC).is_some())?,
    };
    Some(Tie {
        series: Route {
            native_id: series.to_owned(),
            ..route.clone()
        },
        original: original.to_owned(),
    })
}

fn repeats(e: &Event) -> bool {
    e.fields.contains_key("recurrence")
}

impl<'e> Calendar<'e> {
    /// Read the meetings in `events`, the observed log's latest versions at `now`.
    pub fn read(
        db: &Db,
        events: &'e [Event],
        now: Time,
        machine: &TimeZone,
    ) -> Result<Calendar<'e>> {
        let records: Vec<&Event> = events
            .iter()
            .filter(|e| e.kind.as_str() == CALENDAR && !e.deleted && !e.erased)
            .collect();
        let ties: BTreeMap<&str, Tie> = records
            .iter()
            .filter(|e| !repeats(e))
            .filter_map(|e| Some((e.id.as_str(), tie(&e.fields)?)))
            .collect();
        let deleted = if ties.is_empty() && !records.iter().any(|e| repeats(e)) {
            Vec::new()
        } else {
            deleted(db, now)?
        };
        let versions = Versions::read(
            db,
            records
                .iter()
                .filter(|e| repeats(e) || e.supersedes.is_some())
                .map(|e| e.id.as_str())
                .chain(deleted.iter().map(|(id, _)| id.as_str())),
        )?;

        // Each series, by every route it arrived by. `None`: the series is off.
        let mut series: BTreeMap<Route, Option<&Event>> = BTreeMap::new();
        let mut gone: Vec<Tie> = Vec::new();
        for (id, fields) in &deleted {
            match tie(fields) {
                Some(t) => gone.push(t),
                None => {
                    for route in versions.routes(id, fields) {
                        series.insert(route, None);
                    }
                }
            }
        }
        for e in records.iter().filter(|e| repeats(e)) {
            for route in versions.routes(e.id.as_str(), &e.fields) {
                series.insert(route, (!called_off(e)).then_some(*e));
            }
        }
        let mut exceptions: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for t in ties.values().chain(&gone) {
            if let Some(Some(s)) = series.get(&t.series) {
                exceptions
                    .entry(s.id.as_str())
                    .or_default()
                    .push(&t.original);
            }
        }

        let mut meetings = Vec::new();
        for event in records {
            let Some(m) = on_calendar(event) else {
                continue;
            };
            let mut planned = Planned {
                event,
                name: versions.first(event),
                start: m.start,
                day: None,
                repeats: None,
            };
            let held = ties
                .get(event.id.as_str())
                .and_then(|t| Some((t, series.get(&t.series)?)));
            match held {
                Some((_, None)) => continue,
                Some((t, Some(s))) => {
                    let zone = zone(s, machine);
                    planned.name = versions.first(s);
                    planned.day = day(&t.original, &zone);
                    if planned
                        .day
                        .is_some_and(|d| taken_out(s, &zone).is_some_and(|off| off.contains(&d)))
                    {
                        continue;
                    }
                }
                None if repeats(event) => {
                    let zone = zone(event, machine);
                    let known = taken_out(event, &zone);
                    let rule = known.as_ref().and_then(|_| {
                        Rule::read(
                            text(&event.fields, "recurrence")?,
                            clock::weekday(clock::date(&zone, m.start)),
                            &zone,
                        )
                    });
                    let mut off = known.unwrap_or_default();
                    let changed = exceptions.get(event.id.as_str()).into_iter().flatten();
                    off.extend(changed.filter_map(|t| day(t, &zone)));
                    planned.repeats = Some(Repeats { zone, off, rule });
                }
                None => {}
            }
            meetings.push(planned);
        }
        Ok(Calendar { meetings })
    }

    /// The sittings that start after `after` and no later than `to`.
    pub fn between(&self, after: Time, to: Time) -> Vec<Sitting<'e>> {
        let mut out = Vec::new();
        for m in &self.meetings {
            let starts: Vec<(Option<Date>, Time)> = match &m.repeats {
                None => vec![(m.day, m.start)],
                Some(r) => r
                    .starts(m.start, after, to)
                    .into_iter()
                    .map(|s| (Some(clock::date(&r.zone, s)), s))
                    .filter(|(d, _)| d.is_none_or(|d| !r.off.contains(&d)))
                    .collect(),
            };
            for (day, start) in starts {
                if after < start && start <= to {
                    out.push(Sitting {
                        event: m.event,
                        start,
                        key: match day {
                            Some(d) => format!("before_meeting:{}:{d}:{start}", m.name),
                            None => format!("before_meeting:{}:{start}", m.name),
                        },
                    });
                }
            }
        }
        out
    }

    /// Whether the sitting `key`, which starts at `start`, is still on.
    pub fn holds(&self, key: &str, start: Time) -> bool {
        self.between(Time(start.0 - 1), start)
            .iter()
            .any(|s| s.key == key)
    }
}

impl Repeats {
    /// The starts its rule gives on the days from `after` to `to`.
    fn starts(&self, first: Time, after: Time, to: Time) -> Vec<Time> {
        let Some(rule) = &self.rule else {
            return vec![first];
        };
        let start = local(&self.zone, first);
        let nth = |t: Time| clock::days_between(start.date(), clock::date(&self.zone, t));
        rule.days(nth(after), nth(to))
            .into_iter()
            .filter_map(|n| {
                let date = start
                    .date()
                    .checked_add(jiff::Span::new().try_days(n).ok()?)
                    .ok()?;
                let at = moment(date.to_datetime(start.time()), &self.zone)?;
                (n == 0 || rule.until.is_none_or(|u| at <= u)).then_some(at)
            })
            .collect()
    }
}

/// A rule of days or weeks (RFC 5545, `RRULE`).
struct Rule {
    /// The weekday of the first sitting, Monday 0.
    first: i64,
    weekly: bool,
    interval: i64,
    /// The weekdays it sits on, Monday first.
    on: [bool; 7],
    week_starts: i64,
    count: Option<u64>,
    until: Option<Time>,
}

const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

impl Rule {
    /// The rule in a record's `recurrence`: the text of one, or a calendar service's JSON,
    /// which is a list of lines or Microsoft's pattern. None if it holds anything this does
    /// not read.
    fn read(recurrence: &str, first: usize, zone: &TimeZone) -> Option<Rule> {
        let lines: Vec<String> = match recurrence.trim_start().chars().next() {
            Some('[') => serde_json::from_str(recurrence).ok()?,
            Some('{') => vec![of_pattern(&serde_json::from_str(recurrence).ok()?)?],
            _ => vec![format!("RRULE:{recurrence}")],
        };
        let mut rules = lines.iter().filter_map(|l| {
            let (name, rule) = l.split_once(':')?;
            name.eq_ignore_ascii_case("RRULE").then_some(rule)
        });
        let (Some(text), None) = (rules.next(), rules.next()) else {
            return None;
        };
        let text = text.to_ascii_uppercase();
        let weekday = |d: &str| WEEKDAYS.iter().position(|w| *w == d);
        let mut weekly = None;
        let mut on: Option<[bool; 7]> = None;
        let mut rule = Rule {
            first: first as i64,
            weekly: false,
            interval: 1,
            on: [false; 7],
            week_starts: 0,
            count: None,
            until: None,
        };
        for part in text.split(';').filter(|p| !p.is_empty()) {
            let (name, value) = part.split_once('=')?;
            match name {
                "FREQ" => {
                    weekly = Some(match value {
                        "DAILY" => false,
                        "WEEKLY" => true,
                        _ => return None,
                    });
                }
                "INTERVAL" => rule.interval = value.parse().ok().filter(|n| *n > 0)?,
                "BYDAY" => {
                    let days = on.insert([false; 7]);
                    for d in value.split(',') {
                        days[weekday(d)?] = true;
                    }
                }
                "WKST" => rule.week_starts = weekday(value)? as i64,
                "COUNT" => rule.count = Some(value.parse().ok()?),
                "UNTIL" => {
                    rule.until = Some(match when(value, zone)? {
                        When::Day(d) => Time(clock::start_of_next(zone, d).0 - 1),
                        When::At(t) => t,
                    });
                }
                _ => return None,
            }
        }
        rule.weekly = weekly?;
        rule.on = on.unwrap_or_else(|| {
            let mut days = [!rule.weekly; 7];
            days[first] = true;
            days
        });
        Some(rule)
    }

    /// The days it sits on from the `from`th to the `to`th after its first sitting, which
    /// is day 0 whatever the rule says. The end it sets with `UNTIL` is a time, and is
    /// not read here.
    fn days(&self, from: i64, to: i64) -> Vec<i64> {
        let week = |n: i64| (n + (self.first - self.week_starts).rem_euclid(7)) / 7;
        let sits = |n: i64| {
            let period = if self.weekly { week(n) } else { n };
            n == 0 || (period % self.interval == 0 && self.on[((self.first + n) % 7) as usize])
        };
        let mut left = self.count.unwrap_or(u64::MAX);
        // A rule that counts its sittings is counted from the first.
        let mut n = if self.count.is_some() { 0 } else { from.max(0) };
        let mut out = Vec::new();
        while n <= to && left > 0 {
            if sits(n) {
                left -= 1;
                if n >= from {
                    out.push(n);
                }
            }
            n += 1;
        }
        out
    }
}

/// The rule Microsoft writes as a pattern and a range, as a calendar file writes it. Its
/// weeks start on Sunday unless it says otherwise.
fn of_pattern(recurrence: &Json) -> Option<String> {
    let (pattern, range) = (&recurrence["pattern"], &recurrence["range"]);
    let weekday = |d: &Json| d.as_str()?.get(..2).map(str::to_owned);
    let every = pattern["interval"].as_u64()?;
    let days = match pattern["type"].as_str()? {
        "daily" => "FREQ=DAILY".to_owned(),
        "weekly" => {
            let on = pattern["daysOfWeek"].as_array()?.iter().map(weekday);
            let on: Vec<String> = on.collect::<Option<_>>()?;
            let week = weekday(&pattern["firstDayOfWeek"]).unwrap_or_else(|| "SU".into());
            format!("FREQ=WEEKLY;BYDAY={};WKST={week}", on.join(","))
        }
        _ => return None,
    };
    let end = match range["type"].as_str()? {
        "noEnd" => String::new(),
        "endDate" => format!(";UNTIL={}", range["endDate"].as_str()?),
        "numbered" => format!(";COUNT={}", range["numberOfOccurrences"].as_u64()?),
        _ => return None,
    };
    Some(format!("RRULE:{days};INTERVAL={every}{end}"))
}

// ---------------------------------------------------------------------------
// Times as calendars write them

enum When {
    Day(Date),
    At(Time),
}

/// A day or a time, as a record keeps it (`2026-03-30`, `2026-03-30T14:00:00Z`) or as a
/// calendar file writes it (`20260330`, `20260330T150000`, `20260330T140000Z`).
fn when(text: &str, zone: &TimeZone) -> Option<When> {
    const BASIC: &str = "%Y%m%dT%H%M%S";
    for format in ["%Y-%m-%d", "%Y%m%d"] {
        if let Ok(d) = Date::strptime(format, text) {
            return Some(When::Day(d));
        }
    }
    let at = match text.strip_suffix('Z') {
        Some(utc) => match DateTime::strptime(BASIC, utc) {
            Ok(t) => moment(t, &TimeZone::UTC)?,
            Err(_) => Time::parse(text).ok()?,
        },
        None => moment(DateTime::strptime(BASIC, text).ok()?, zone)?,
    };
    Some(When::At(at))
}

fn day(text: &str, zone: &TimeZone) -> Option<Date> {
    Some(match when(text, zone)? {
        When::Day(d) => d,
        When::At(t) => clock::date(zone, t),
    })
}

fn local(zone: &TimeZone, t: Time) -> DateTime {
    jiff::Timestamp::from_second(t.0)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned(zone.clone())
        .datetime()
}

fn moment(t: DateTime, zone: &TimeZone) -> Option<Time> {
    Some(Time(t.to_zoned(zone.clone()).ok()?.timestamp().as_second()))
}

/// The zone a series repeats in.
fn zone(e: &Event, machine: &TimeZone) -> TimeZone {
    text(&e.fields, "time_zone")
        .and_then(|name| TimeZone::get(name).ok())
        .unwrap_or_else(|| machine.clone())
}

/// The days taken out of a series' rule. None if its source does not say which are off.
fn taken_out(series: &Event, zone: &TimeZone) -> Option<BTreeSet<Date>> {
    let listed: Vec<String> = serde_json::from_str(text(&series.fields, "exdates")?).ok()?;
    listed.iter().map(|t| day(t, zone)).collect()
}

// ---------------------------------------------------------------------------
// What the log holds beside the latest versions

/// The calendar records whose latest version is a delete. One names the sitting or the
/// series it was, and nothing else.
fn deleted(db: &Db, now: Time) -> Result<Vec<(String, Fields)>> {
    let rows: Vec<(String, String)> = db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT o.id, o.fields FROM observed o
             WHERE o.type = ?1 AND o.deleted = 1 AND o.recorded_at <= ?2
             AND NOT EXISTS (SELECT 1 FROM observed n
                             WHERE n.supersedes = o.id AND n.recorded_at <= ?2)",
        )?;
        let rows = q.query_map((CALENDAR, now.0), |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    })?;
    Ok(rows
        .into_iter()
        .map(|(id, fields)| (id, serde_json::from_str(&fields).unwrap_or_default()))
        .collect())
}

/// For records at their latest version: the first version of each, and every route any
/// version of it arrived by.
struct Versions {
    first: BTreeMap<String, String>,
    routes: BTreeMap<String, Vec<Route>>,
}

impl Versions {
    fn read<'i>(db: &Db, ids: impl Iterator<Item = &'i str>) -> Result<Versions> {
        const VERSIONS: &str = "WITH RECURSIVE v(latest, id) AS (
               SELECT value, value FROM json_each(?1)
               UNION
               SELECT v.latest, o.supersedes FROM v JOIN observed o ON o.id = v.id
               WHERE o.supersedes IS NOT NULL) ";
        let mut found = Versions {
            first: BTreeMap::new(),
            routes: BTreeMap::new(),
        };
        let ids: Vec<&str> = ids.collect();
        if ids.is_empty() {
            return Ok(found);
        }
        let ids = serde_json::json!(ids).to_string();
        db.read_sql(|c| {
            let mut q = c.prepare(&format!(
                "{VERSIONS} SELECT v.latest, v.id FROM v JOIN observed o ON o.id = v.id
                 WHERE o.supersedes IS NULL"
            ))?;
            for row in q.query_map([&ids], |r| Ok((r.get(0)?, r.get(1)?)))? {
                let (latest, first) = row?;
                found.first.insert(latest, first);
            }
            // Ingest's own table: the routes a record was seen by after it was stored.
            if c.table_exists(None, "ingest_lines")? {
                let mut q = c.prepare(&format!(
                    "{VERSIONS} SELECT v.latest, l.source, l.account, l.native
                     FROM v JOIN ingest_lines l ON l.record = v.id"
                ))?;
                let rows = q.query_map([&ids], |r| {
                    Ok((
                        r.get(0)?,
                        Route {
                            source: r.get(1)?,
                            account_id: r.get(2)?,
                            native_id: r.get(3)?,
                        },
                    ))
                })?;
                for row in rows {
                    let (latest, route) = row?;
                    found.routes.entry(latest).or_default().push(route);
                }
            }
            Ok(())
        })?;
        Ok(found)
    }

    fn first(&self, e: &Event) -> String {
        self.first
            .get(e.id.as_str())
            .map_or_else(|| e.id.as_str().to_owned(), Clone::clone)
    }

    fn routes(&self, id: &str, fields: &Fields) -> Vec<Route> {
        let mut all = routes(fields);
        all.extend(self.routes.get(id).into_iter().flatten().cloned());
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dates a rule gives from `first`, over `days` days, in London at 15:00.
    fn dates(recurrence: &str, first: &str, days: i64) -> Option<Vec<String>> {
        let zone = TimeZone::get("Europe/London").unwrap();
        let start = clock::at(&zone, first.parse().unwrap(), 15 * 60);
        let repeats = Repeats {
            rule: Some(Rule::read(
                recurrence,
                clock::weekday(clock::date(&zone, start)),
                &zone,
            )?),
            off: BTreeSet::new(),
            zone,
        };
        let found = repeats.starts(start, start, start.plus(kernel::nouns::Span(days * 86_400)));
        Some(
            found
                .into_iter()
                .map(|s| {
                    clock::date(&repeats.zone, s)
                        .strftime("%a %m-%d")
                        .to_string()
                })
                .collect(),
        )
    }

    /// 2 March 2026 is a Monday. Each rule's sittings, worked out by hand.
    #[test]
    fn a_rule_of_days_or_weeks_gives_its_sittings() {
        for (rule, days, expected) in [
            ("FREQ=WEEKLY", 15, "Mon 03-02, Mon 03-09, Mon 03-16"),
            (
                "freq=daily;interval=3",
                7,
                "Mon 03-02, Thu 03-05, Sun 03-08",
            ),
            (
                "FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR",
                7,
                "Mon 03-02, Tue 03-03, Wed 03-04, Thu 03-05, Fri 03-06, Mon 03-09",
            ),
            (
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH",
                20,
                "Mon 03-02, Thu 03-05, Mon 03-16, Thu 03-19",
            ),
            // The count takes in every sitting from the first.
            (
                "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=3",
                60,
                "Mon 03-02, Wed 03-04, Mon 03-09",
            ),
            // An end is the last time that is still in: a time, a local time, a day.
            (
                "FREQ=WEEKLY;UNTIL=20260309T150000Z",
                60,
                "Mon 03-02, Mon 03-09",
            ),
            ("FREQ=WEEKLY;UNTIL=20260309T145959", 60, "Mon 03-02"),
            ("FREQ=WEEKLY;UNTIL=20260309", 60, "Mon 03-02, Mon 03-09"),
            // The first start is a sitting even off the rule's days, and is counted.
            ("FREQ=WEEKLY;BYDAY=TU;COUNT=2", 60, "Mon 03-02, Tue 03-03"),
            (
                r#"["EXDATE:20260309T150000Z","RRULE:FREQ=WEEKLY;COUNT=2"]"#,
                60,
                "Mon 03-02, Mon 03-09",
            ),
        ] {
            assert_eq!(
                dates(rule, "2026-03-02", days).expect(rule).join(", "),
                expected,
                "{rule}"
            );
        }
        // Every other week from Sunday 1 March: the week that starts on Monday ends that
        // day, and the one that starts on Sunday begins with it.
        for (week, expected) in [
            ("MO", "Sun 03-01, Tue 03-10, Sun 03-15"),
            ("SU", "Sun 03-01, Tue 03-03, Sun 03-15, Tue 03-17"),
        ] {
            let rule = format!("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,SU;WKST={week}");
            assert_eq!(
                dates(&rule, "2026-03-01", 17).unwrap().join(", "),
                expected,
                "{rule}"
            );
        }
    }

    /// Microsoft writes a rule as a pattern and a range. Its weeks start on Sunday unless
    /// it says otherwise, and its last day is still in.
    #[test]
    fn a_microsoft_pattern_of_days_or_weeks_gives_its_sittings() {
        let no_end = r#"{"type":"noEnd","startDate":"2026-03-02","endDate":"0001-01-01"}"#;
        for (pattern, range, first, days, expected) in [
            (
                r#"{"type":"daily","interval":3}"#,
                no_end,
                "2026-03-02",
                7,
                "Mon 03-02, Thu 03-05, Sun 03-08",
            ),
            (
                r#"{"type":"weekly","interval":2,"daysOfWeek":["tuesday","sunday"]}"#,
                no_end,
                "2026-03-01",
                17,
                "Sun 03-01, Tue 03-03, Sun 03-15, Tue 03-17",
            ),
            (
                r#"{"type":"weekly","interval":2,"daysOfWeek":["tuesday","sunday"],"firstDayOfWeek":"monday"}"#,
                no_end,
                "2026-03-01",
                17,
                "Sun 03-01, Tue 03-10, Sun 03-15",
            ),
            (
                r#"{"type":"weekly","interval":1,"daysOfWeek":["monday"]}"#,
                r#"{"type":"endDate","startDate":"2026-03-02","endDate":"2026-03-16"}"#,
                "2026-03-02",
                60,
                "Mon 03-02, Mon 03-09, Mon 03-16",
            ),
            (
                r#"{"type":"weekly","interval":1,"daysOfWeek":["monday"]}"#,
                r#"{"type":"numbered","startDate":"2026-03-02","numberOfOccurrences":2}"#,
                "2026-03-02",
                60,
                "Mon 03-02, Mon 03-09",
            ),
        ] {
            let rule = format!(r#"{{"pattern":{pattern},"range":{range}}}"#);
            assert_eq!(
                dates(&rule, first, days).expect(&rule).join(", "),
                expected,
                "{rule}"
            );
        }
    }

    #[test]
    fn a_rule_of_another_kind_is_not_read() {
        for rule in [
            "FREQ=MONTHLY",
            "FREQ=MONTHLY;BYDAY=1MO",
            "FREQ=WEEKLY;BYDAY=1MO",
            "FREQ=WEEKLY;BYSETPOS=1",
            "FREQ=WEEKLY;INTERVAL=0",
            "FREQ=WEEKLY;UNTIL=soon",
            "BYDAY=MO",
            r#"["RRULE:FREQ=WEEKLY","RRULE:FREQ=DAILY"]"#,
            r#"{"pattern":{"type":"weekly","interval":1},"range":{"type":"noEnd"}}"#,
            r#"{"pattern":{"type":"weekly","interval":1,"daysOfWeek":[]},"range":{"type":"noEnd"}}"#,
            r#"{"pattern":{"type":"daily","interval":1}}"#,
            r#"{"pattern":{"type":"daily","interval":1},"range":{"type":"endDate"}}"#,
            r#"{"pattern":{"type":"relativeMonthly","interval":1,"daysOfWeek":["monday"]},"range":{"type":"noEnd"}}"#,
            "",
        ] {
            assert!(dates(rule, "2026-03-02", 30).is_none(), "{rule}");
        }
    }
}
