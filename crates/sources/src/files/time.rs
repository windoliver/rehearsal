//! Times as files write them, turned into the kernel's UTC seconds.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use kernel::nouns::Time;

use crate::live::zones;

/// A wall-clock time in a named zone (IANA, such as `Europe/London`). A time that falls
/// in a gap or a fold is read the way the zone's rules read it most often: the earlier
/// of two, or the later side of a gap.
pub fn local(
    year: i16,
    month: i8,
    day: i8,
    hour: i8,
    minute: i8,
    second: i8,
    zone: &str,
) -> Result<Time, String> {
    let tz = TimeZone::get(zone).map_err(|_| format!("`{zone}` is not a time zone"))?;
    let dt = civil(year, month, day, hour, minute, second)?;
    let ts = tz
        .to_ambiguous_zoned(dt)
        .compatible()
        .map_err(|e| format!("{dt} in {zone}: {e}"))?;
    Ok(Time(ts.timestamp().as_second()))
}

/// A wall-clock time at a fixed offset from UTC, in seconds east.
pub fn offset(
    year: i16,
    month: i8,
    day: i8,
    hour: i8,
    minute: i8,
    second: i8,
    east: i32,
) -> Result<Time, String> {
    Ok(Time(
        utc(year, month, day, hour, minute, second)?.0 - i64::from(east),
    ))
}

pub fn utc(
    year: i16,
    month: i8,
    day: i8,
    hour: i8,
    minute: i8,
    second: i8,
) -> Result<Time, String> {
    let dt = civil(year, month, day, hour, minute, second)?;
    let ts = dt
        .to_zoned(TimeZone::UTC)
        .map_err(|e| format!("{dt}: {e}"))?;
    Ok(Time(ts.timestamp().as_second()))
}

fn civil(
    year: i16,
    month: i8,
    day: i8,
    hour: i8,
    minute: i8,
    second: i8,
) -> Result<DateTime, String> {
    // A leap second is read as the last second of its minute.
    let second = second.min(59);
    DateTime::new(year, month, day, hour, minute, second, 0).map_err(|_| {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} is not a time")
    })
}

/// A zone that exists, or why not.
pub fn check_zone(zone: &str) -> Result<(), String> {
    TimeZone::get(zone)
        .map(|_| ())
        .map_err(|_| format!("`{zone}` is not a time zone"))
}

/// Seconds since 1970 in UTC, as a time.
pub fn unix(seconds: i64) -> Result<Time, String> {
    let t = Time(seconds);
    if t < Time::EARLIEST || t > Time::LATEST {
        return Err(format!("{seconds} is not a time"));
    }
    Ok(t)
}

/// `YYYY-MM-DDTHH:MMZ`: a time to the minute.
pub fn minute(t: Time) -> String {
    let s = t.to_string();
    format!("{}Z", &s[..16])
}

/// `YYYY-MM-DD`: the UTC date of a time.
pub fn date(t: Time) -> String {
    t.to_string()[..10].to_owned()
}

/// Parse a time with a strftime-style format (`%Y-%m-%d %H:%M`). A format with no time
/// of day gives midnight. With no offset in the text, the time is read in `zone`.
pub fn with_format(text: &str, format: &str, zone: &str) -> Result<Time, String> {
    let bad = |e: jiff::Error| format!("`{text}` does not read as `{format}`: {e}");
    let tm = jiff::fmt::strtime::BrokenDownTime::parse(format, text).map_err(bad)?;
    if let Ok(ts) = tm.to_timestamp() {
        return Ok(Time(ts.as_second()));
    }
    let date = tm.to_date().map_err(bad)?;
    let time = if tm.hour().is_some() {
        tm.to_time().map_err(bad)?
    } else {
        jiff::civil::Time::midnight()
    };
    local(
        date.year(),
        date.month(),
        date.day(),
        time.hour(),
        time.minute(),
        time.second(),
        zone,
    )
}

/// A time as a connector writes it: with a `Z` or an offset, or by the clock of `zone`, which
/// is an IANA name or one of Microsoft's.
pub fn written(text: &str, zone: Option<&str>) -> Result<Time, String> {
    if let Ok(t) = text.parse::<jiff::Timestamp>() {
        return Ok(Time(t.as_second()));
    }
    let t: DateTime = text
        .parse()
        .map_err(|_| format!("`{text}` is not a time"))?;
    let zone = zone.ok_or_else(|| format!("`{text}` has no offset and no `time_zone`"))?;
    let named = zones::iana(zone).ok_or_else(|| format!("`{zone}` is not a time zone"))?;
    local(
        t.year(),
        t.month(),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        named,
    )
}

/// The date a text names, as written (`YYYY-MM-DD`), whatever the zone: a statement's
/// date is the bank's date.
pub fn date_as_written(text: &str, format: &str) -> Result<String, String> {
    let bad = |e: jiff::Error| format!("`{text}` does not read as `{format}`: {e}");
    let tm = jiff::fmt::strtime::BrokenDownTime::parse(format, text).map_err(bad)?;
    let d = tm.to_date().map_err(bad)?;
    Ok(format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_and_offsets_land_on_utc() {
        let t = local(2026, 12, 10, 9, 30, 0, "America/New_York").unwrap();
        assert_eq!(t.to_string(), "2026-12-10T14:30:00Z");
        let t = local(2026, 7, 10, 9, 30, 0, "Europe/London").unwrap();
        assert_eq!(t.to_string(), "2026-07-10T08:30:00Z");
        let t = offset(2026, 12, 8, 12, 2, 40, 3600).unwrap();
        assert_eq!(t.to_string(), "2026-12-08T11:02:40Z");
        assert_eq!(minute(t), "2026-12-08T11:02Z");
        assert_eq!(date(t), "2026-12-08");
        assert!(local(2026, 2, 30, 0, 0, 0, "UTC").is_err());
        assert!(local(2026, 2, 1, 0, 0, 0, "Mars/Olympus").is_err());
        let t = with_format("08/12/2026", "%d/%m/%Y", "Europe/London").unwrap();
        assert_eq!(t.to_string(), "2026-12-08T00:00:00Z");
        let t = with_format("2026-03-02 08:00", "%Y-%m-%d %H:%M", "UTC").unwrap();
        assert_eq!(t.to_string(), "2026-03-02T08:00:00Z");
        assert!(with_format("2026-13-02", "%Y-%m-%d", "UTC").is_err());
        let t = with_format("08/12/2026", "%d/%m/%Y", "Europe/Berlin").unwrap();
        assert_eq!(t.to_string(), "2026-12-07T23:00:00Z");
        assert_eq!(
            date_as_written("08/12/2026", "%d/%m/%Y").unwrap(),
            "2026-12-08"
        );
    }
}
