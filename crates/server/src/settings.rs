//! Settings: `settings.toml` in the data folder (design §09, row "Settings"; §11, `set`).
//! It holds the daily limit, batch times, the weekly review's time, endpoints per source,
//! budget, working hours, notifications, how long each source's records are kept
//! (package 6.3), and whether your own guesses are scored (#257). There is no settings screen: the file is
//! edited by hand or with `rehearsal set <key> <value>`, and the server reads it at start
//! and whenever it changes.
//!
//! Every key is known here. A file with a key this list does not have is refused, with
//! the key named, and the server keeps the last good settings. `set` writes one key,
//! keeps every other line and comment, and refuses a key it does not know without
//! touching the file.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Serialize, Serializer};
use toml_edit::{Array, DocumentMut, Item, Value};

use crate::folder::{SETTINGS_FILE, write_private};

/// The file written for you at the first start. It reads back as [`Settings::default`].
pub const DEFAULT_FILE: &str = r#"# Rehearsal settings. Edit by hand, or with `rehearsal set <key> <value>`.
# The server reads this file when it starts and again whenever it changes.

[advisor]
# New situations a day. Anything due within a day comes anyway.
daily_limit = 3
# When nudges and check-ins are delivered, in this machine's time zone.
batch_times = ["08:30", "13:00", "17:30"]
# The weekly review: a day and a time, such as "mon 09:00", or "off".
review = "mon 09:00"

[notifications]
# A local notification for anything due soon. Off unless you turn it on.
enabled = false
due_within_hours = 24

[working_hours]
# Yours, used when a recipient's calendar does not give theirs.
days = ["mon", "tue", "wed", "thu", "fri"]
start = "09:00"
end = "18:00"

[budget]
# Spending on hosted model calls, in US dollars.
daily_usd = 2.00
per_job_usd = 0.80

[endpoints]
# The model endpoint for each source. A work source defaults to a local model.
default = "local"
work = "local"
"#;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub handoff_unattended: bool,
    /// #257: Compare asks your own guess before it shows the shares, and Ledger scores
    /// it. Off unless you turn it on.
    pub own_guesses: bool,
    pub advisor: Advisor,
    pub notifications: Notifications,
    pub working_hours: WorkingHours,
    pub budget: Budget,
    /// The model endpoint for each source, by the source's name.
    pub endpoints: BTreeMap<String, String>,
    /// Package 6.3: how many days each source's records are kept, by the source's name.
    /// A source not listed keeps everything.
    pub retention: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Advisor {
    pub daily_limit: u32,
    pub batch_times: Vec<ClockTime>,
    pub review: Review,
}

/// When the weekly review runs: a day and a time, or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Review {
    Off,
    At { day: Weekday, time: ClockTime },
}

impl Review {
    /// `mon 09:00`, or `off`.
    pub fn parse(text: &str) -> Result<Review, String> {
        let text = text.trim();
        if text == "off" {
            return Ok(Review::Off);
        }
        let bad = || format!("`{text}` is not a day and a time such as \"mon 09:00\", or \"off\"");
        let (day, time) = text.split_once(' ').ok_or_else(bad)?;
        Ok(Review::At {
            day: Weekday::parse(day.trim()).map_err(|_| bad())?,
            time: ClockTime::parse(time.trim()).map_err(|_| bad())?,
        })
    }
}

impl fmt::Display for Review {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Review::Off => f.write_str("off"),
            Review::At { day, time } => write!(f, "{} {time}", day.name()),
        }
    }
}

impl Serialize for Review {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notifications {
    pub enabled: bool,
    pub due_within_hours: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkingHours {
    pub days: Vec<Weekday>,
    pub start: ClockTime,
    pub end: ClockTime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Budget {
    pub daily_usd: Usd,
    pub per_job_usd: Usd,
}

impl Default for Settings {
    fn default() -> Settings {
        let hm = ClockTime::hm;
        Settings {
            handoff_unattended: false,
            own_guesses: false,
            advisor: Advisor {
                daily_limit: 3,
                batch_times: vec![hm(8, 30), hm(13, 0), hm(17, 30)],
                review: Review::At {
                    day: Weekday::Mon,
                    time: hm(9, 0),
                },
            },
            notifications: Notifications {
                enabled: false,
                due_within_hours: 24,
            },
            working_hours: WorkingHours {
                days: vec![
                    Weekday::Mon,
                    Weekday::Tue,
                    Weekday::Wed,
                    Weekday::Thu,
                    Weekday::Fri,
                ],
                start: hm(9, 0),
                end: hm(18, 0),
            },
            budget: Budget {
                daily_usd: Usd::cents(200),
                per_job_usd: Usd::cents(80),
            },
            endpoints: [("default", "local"), ("work", "local")]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            retention: BTreeMap::new(),
        }
    }
}

/// A time of day, to the minute: `09:00`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClockTime(u16);

impl ClockTime {
    pub fn hm(hour: u16, minute: u16) -> ClockTime {
        assert!(
            hour < 24 && minute < 60,
            "{hour}:{minute} is not a time of day"
        );
        ClockTime(hour * 60 + minute)
    }

    pub fn parse(text: &str) -> Result<ClockTime, String> {
        let bad = || format!("`{text}` is not a time of day written as HH:MM");
        let (h, m) = text.split_once(':').ok_or_else(bad)?;
        if h.len() != 2 || m.len() != 2 {
            return Err(bad());
        }
        let (h, m): (u16, u16) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
        if h >= 24 || m >= 60 {
            return Err(bad());
        }
        Ok(ClockTime(h * 60 + m))
    }

    /// Minutes after midnight.
    pub fn minutes(self) -> u32 {
        u32::from(self.0)
    }
}

impl fmt::Display for ClockTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.0 / 60, self.0 % 60)
    }
}

impl Serialize for ClockTime {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    const ALL: [(&str, Weekday); 7] = [
        ("mon", Weekday::Mon),
        ("tue", Weekday::Tue),
        ("wed", Weekday::Wed),
        ("thu", Weekday::Thu),
        ("fri", Weekday::Fri),
        ("sat", Weekday::Sat),
        ("sun", Weekday::Sun),
    ];

    pub fn parse(text: &str) -> Result<Weekday, String> {
        Weekday::ALL
            .iter()
            .find(|(name, _)| *name == text)
            .map(|(_, day)| *day)
            .ok_or_else(|| format!("`{text}` is not a day: mon, tue, wed, thu, fri, sat or sun"))
    }

    /// Monday is 0.
    pub fn monday_zero(self) -> usize {
        Weekday::ALL
            .iter()
            .position(|(_, day)| *day == self)
            .expect("every day is listed")
    }

    fn name(self) -> &'static str {
        Weekday::ALL
            .iter()
            .find(|(_, day)| *day == self)
            .map(|(name, _)| *name)
            .expect("every day has a name")
    }
}

/// An amount in US dollars, to the cent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Usd(u64);

impl Usd {
    pub fn cents(cents: u64) -> Usd {
        Usd(cents)
    }

    pub fn as_cents(self) -> u64 {
        self.0
    }

    fn from_number(n: f64) -> Result<Usd, String> {
        let cents = n * 100.0;
        if !cents.is_finite() || cents < 0.0 {
            return Err("is not an amount of zero or more".into());
        }
        if (cents - cents.round()).abs() > 1e-6 {
            return Err("has more than two decimals".into());
        }
        Ok(Usd(cents.round() as u64))
    }

    fn parse(text: &str) -> Result<Usd, String> {
        let bad = || format!("`{text}` is not an amount in dollars such as 2.50");
        let (whole, part) = text.split_once('.').unwrap_or((text, ""));
        if whole.is_empty()
            || part.len() > 2
            || !whole
                .bytes()
                .chain(part.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return Err(bad());
        }
        let whole: u64 = whole.parse().map_err(|_| bad())?;
        let part: u64 = format!("{part:0<2}").parse().map_err(|_| bad())?;
        Ok(Usd(whole * 100 + part))
    }
}

impl fmt::Display for Usd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:02}", self.0 / 100, self.0 % 100)
    }
}

impl Serialize for Usd {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

/// What a key holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Count,
    Switch,
    Times,
    Time,
    Days,
    Review,
    Dollars,
    Endpoint,
    /// A number of days, such as `90d`, or `off`.
    Period,
}

/// Every key, by section. The `endpoints` section takes any source's name.
const KEYS: &[(&str, &str, Kind)] = &[
    ("advisor", "daily_limit", Kind::Count),
    ("advisor", "batch_times", Kind::Times),
    ("advisor", "review", Kind::Review),
    ("handoff", "unattended", Kind::Switch),
    ("ledger", "own_guesses", Kind::Switch),
    ("notifications", "enabled", Kind::Switch),
    ("notifications", "due_within_hours", Kind::Count),
    ("working_hours", "days", Kind::Days),
    ("working_hours", "start", Kind::Time),
    ("working_hours", "end", Kind::Time),
    ("budget", "daily_usd", Kind::Dollars),
    ("budget", "per_job_usd", Kind::Dollars),
];

const ENDPOINTS: &str = "endpoints";
/// Package 6.3: a source's retention period. Like `endpoints`, it takes any source's name.
const RETENTION: &str = "retention";

fn is_section(name: &str) -> bool {
    name == ENDPOINTS || name == RETENTION || KEYS.iter().any(|(section, _, _)| *section == name)
}

fn kind_of(section: &str, key: &str) -> Option<Kind> {
    if section == ENDPOINTS {
        return is_source_name(key).then_some(Kind::Endpoint);
    }
    if section == RETENTION {
        return is_source_name(key).then_some(Kind::Period);
    }
    KEYS.iter()
        .find(|(s, k, _)| *s == section && *k == key)
        .map(|(_, _, kind)| *kind)
}

fn is_source_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Every key, as `set` takes it.
pub fn known_keys() -> Vec<String> {
    let mut keys: Vec<String> = KEYS.iter().map(|(s, k, _)| format!("{s}.{k}")).collect();
    keys.push(format!("{ENDPOINTS}.<source>"));
    keys.push(format!("{RETENTION}.<source>"));
    keys
}

/// Read settings from the text of `settings.toml`. What the file leaves out keeps its
/// default. The error names the key, or the line that does not parse.
pub fn parse(text: &str) -> Result<Settings, String> {
    let doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("settings.toml does not parse: {e}"))?;
    let mut settings = Settings::default();
    for (section, item) in doc.iter() {
        let Some(table) = item.as_table_like() else {
            return Err(format!(
                "settings.toml: `{section}` is outside any section; each setting goes under \
                 one, such as [advisor]"
            ));
        };
        if !is_section(section) {
            return Err(format!("settings.toml: unknown section `{section}`"));
        }
        for (key, item) in table.iter() {
            let name = format!("{section}.{key}");
            let kind = kind_of(section, key)
                .ok_or_else(|| format!("settings.toml: unknown key `{name}`"))?;
            let value = item
                .as_value()
                .ok_or_else(|| format!("settings.toml: `{name}` is a section, not a value"))?;
            apply(&mut settings, section, key, kind, value)
                .map_err(|why| format!("settings.toml: `{name}` {why}"))?;
        }
    }
    Ok(settings)
}

/// Read `settings.toml` in this data folder. With no file, the defaults.
pub fn read(root: &Path) -> Result<Settings, String> {
    match fs::read_to_string(root.join(SETTINGS_FILE)) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("settings.toml could not be read: {e}")),
    }
}

/// Write the default file if there is none.
pub(crate) fn ensure_file(root: &Path) -> io::Result<()> {
    let path = root.join(SETTINGS_FILE);
    if path.exists() {
        return Ok(());
    }
    write_private(&path, DEFAULT_FILE.as_bytes())
}

fn apply(s: &mut Settings, section: &str, key: &str, kind: Kind, v: &Value) -> Result<(), String> {
    match (section, key) {
        ("advisor", "daily_limit") => s.advisor.daily_limit = count(v)?,
        ("advisor", "batch_times") => s.advisor.batch_times = times(v)?,
        ("advisor", "review") => s.advisor.review = review(v)?,
        ("handoff", "unattended") => s.handoff_unattended = switch(v)?,
        ("ledger", "own_guesses") => s.own_guesses = switch(v)?,
        ("notifications", "enabled") => s.notifications.enabled = switch(v)?,
        ("notifications", "due_within_hours") => s.notifications.due_within_hours = count(v)?,
        ("working_hours", "days") => s.working_hours.days = days(v)?,
        ("working_hours", "start") => s.working_hours.start = time(v)?,
        ("working_hours", "end") => s.working_hours.end = time(v)?,
        ("budget", "daily_usd") => s.budget.daily_usd = dollars(v)?,
        ("budget", "per_job_usd") => s.budget.per_job_usd = dollars(v)?,
        (ENDPOINTS, source) => {
            debug_assert_eq!(kind, Kind::Endpoint);
            s.endpoints.insert(source.to_owned(), endpoint(v)?);
        }
        (RETENTION, source) => {
            debug_assert_eq!(kind, Kind::Period);
            if let Some(days) = period(v)? {
                s.retention.insert(source.to_owned(), days);
            }
        }
        _ => unreachable!("every known key is applied"),
    }
    Ok(())
}

fn count(v: &Value) -> Result<u32, String> {
    v.as_integer()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| format!("must be a whole number of zero or more, not {}", shown(v)))
}

fn switch(v: &Value) -> Result<bool, String> {
    v.as_bool()
        .ok_or_else(|| format!("must be true or false, not {}", shown(v)))
}

fn time(v: &Value) -> Result<ClockTime, String> {
    let text = v
        .as_str()
        .ok_or_else(|| format!("must be a time such as \"09:00\", not {}", shown(v)))?;
    ClockTime::parse(text).map_err(|e| format!("must be a time of day: {e}"))
}

fn review(v: &Value) -> Result<Review, String> {
    let text = v.as_str().ok_or_else(|| {
        format!(
            "must be a day and a time such as \"mon 09:00\", or \"off\", not {}",
            shown(v)
        )
    })?;
    Review::parse(text).map_err(|e| format!("must be a day and a time, or off: {e}"))
}

fn strings(v: &Value) -> Result<Vec<&str>, String> {
    v.as_array()
        .ok_or_else(|| format!("must be a list in [brackets], not {}", shown(v)))?
        .iter()
        .map(|item| {
            item.as_str()
                .ok_or_else(|| format!("must list quoted words, not {}", shown(item)))
        })
        .collect()
}

fn times(v: &Value) -> Result<Vec<ClockTime>, String> {
    strings(v)?
        .into_iter()
        .map(|t| ClockTime::parse(t).map_err(|e| format!("must list times of day: {e}")))
        .collect()
}

fn days(v: &Value) -> Result<Vec<Weekday>, String> {
    strings(v)?
        .into_iter()
        .map(|d| Weekday::parse(d).map_err(|e| format!("must list days: {e}")))
        .collect()
}

fn dollars(v: &Value) -> Result<Usd, String> {
    let n = match (v.as_integer(), v.as_float()) {
        (Some(n), _) => n as f64,
        (_, Some(n)) => n,
        _ => return Err(format!("must be an amount such as 2.50, not {}", shown(v))),
    };
    Usd::from_number(n)
}

fn endpoint(v: &Value) -> Result<String, String> {
    match v.as_str() {
        Some(name) if !name.trim().is_empty() => Ok(name.to_owned()),
        _ => Err(format!(
            "must name an endpoint, such as \"local\", not {}",
            shown(v)
        )),
    }
}

/// Days, from `"90d"`, or `None` for `"off"`.
fn period(v: &Value) -> Result<Option<u32>, String> {
    let bad = || {
        format!(
            "must be a number of days such as \"90d\", or \"off\", not {}",
            shown(v)
        )
    };
    let text = v.as_str().ok_or_else(bad)?.trim();
    if text == "off" {
        return Ok(None);
    }
    match text.strip_suffix('d').and_then(|n| n.parse::<u32>().ok()) {
        Some(days) if days > 0 => Ok(Some(days)),
        _ => Err(bad()),
    }
}

fn shown(v: &Value) -> String {
    v.clone().decorated("", "").to_string()
}

/// Why `set` changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    /// No such setting.
    UnknownKey(String),
    /// The setting cannot take this value.
    BadValue { key: String, why: String },
    /// The file could not be read or written, or has an error of its own.
    File(String),
}

impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SetError::UnknownKey(key) => write!(
                f,
                "there is no setting `{key}`; nothing was changed. The settings are: {}.",
                known_keys().join(", ")
            ),
            SetError::BadValue { key, why } => {
                write!(f, "`{key}` {why}; nothing was changed.")
            }
            SetError::File(why) => write!(f, "{why}; nothing was changed."),
        }
    }
}

impl std::error::Error for SetError {}

/// Write one key of `settings.toml` in this data folder, keeping every other line. A
/// key that is not known, or a value it cannot take, changes nothing.
pub fn set(root: &Path, key: &str, value: &str) -> Result<(), SetError> {
    let unknown = || SetError::UnknownKey(key.to_owned());
    let (section, name) = key.split_once('.').ok_or_else(unknown)?;
    let kind = kind_of(section, name).ok_or_else(unknown)?;
    let mut new = value_of(kind, value).map_err(|why| SetError::BadValue {
        key: key.to_owned(),
        why,
    })?;

    let path = root.join(SETTINGS_FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => DEFAULT_FILE.to_owned(),
        Err(e) => {
            return Err(SetError::File(format!(
                "settings.toml could not be read: {e}"
            )));
        }
    };
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| SetError::File(format!("settings.toml does not parse: {e}")))?;
    if !doc.contains_key(section) {
        doc[section] = toml_edit::table();
    }
    let table = doc[section]
        .as_table_like_mut()
        .ok_or_else(|| SetError::File(format!("settings.toml: `{section}` is not a section")))?;
    if let Some(old) = table.get(name).and_then(Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    table.insert(name, Item::Value(new));

    let written = doc.to_string();
    parse(&written).map_err(SetError::File)?;
    fs::create_dir_all(root)
        .and_then(|()| write_private(&path, written.as_bytes()))
        .map_err(|e| SetError::File(format!("settings.toml could not be written: {e}")))
}

/// The value `set` writes for `text`. Lists are written comma-separated: `09:00,13:00`.
fn value_of(kind: Kind, text: &str) -> Result<Value, String> {
    let text = text.trim();
    let list = || text.split(',').map(str::trim).filter(|t| !t.is_empty());
    Ok(match kind {
        Kind::Count => {
            let n: u32 = text
                .parse()
                .map_err(|_| format!("must be a whole number of zero or more, not `{text}`"))?;
            Value::from(i64::from(n))
        }
        Kind::Switch => Value::from(match text {
            "on" | "true" | "yes" => true,
            "off" | "false" | "no" => false,
            _ => return Err(format!("must be on or off, not `{text}`")),
        }),
        Kind::Time => Value::from(ClockTime::parse(text)?.to_string()),
        Kind::Review => Value::from(Review::parse(text)?.to_string()),
        Kind::Times => {
            let mut array = Array::new();
            for t in list() {
                array.push(ClockTime::parse(t)?.to_string());
            }
            Value::Array(array)
        }
        Kind::Days => {
            let mut array = Array::new();
            for d in list() {
                array.push(Weekday::parse(d)?.name());
            }
            Value::Array(array)
        }
        Kind::Dollars => Value::from(Usd::parse(text)?.as_cents() as f64 / 100.0),
        Kind::Period => {
            let v = Value::from(text);
            period(&v)?;
            v
        }
        Kind::Endpoint => {
            if text.is_empty() || text.chars().any(char::is_control) {
                return Err(format!(
                    "must name an endpoint, such as local, not `{text}`"
                ));
            }
            Value::from(text)
        }
    })
}
