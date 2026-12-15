//! The view models of the Ledger and Sources screens, filled from the store (package
//! 2.4, sentence 3). Each is the JSON document its screen reads, in the shape of
//! `web/src/view/<screen>.ts`; the tests check every one against `web/schema/`.
//!
//! - [`ledger::view`]: forecasts newest first, what was said beside what happened, the
//!   score beside the best baseline, calibration error, correction rows, void rows with
//!   their reason; [`ledger::csv`] is the same rows for export.
//! - [`sources::view`]: each source's status, scope, records and last sync, a mark on a
//!   source that has gone stale, the never-read list, and where the data lives.
//!
//! Text from a source is data: no record's content appears in either view, only names,
//! counts and times.

use kernel::nouns::Time;
use serde::Serialize;

pub mod format;
pub mod ledger;
pub mod sources;

/// A panel and its data. A view is built whole or not at all, so panels are ready.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Panel<T> {
    Ready {
        #[serde(skip_serializing_if = "Option::is_none")]
        caveat: Option<Caveat>,
        data: T,
    },
}

impl<T> Panel<T> {
    pub fn ready(data: T) -> Panel<T> {
        Panel::Ready { caveat: None, data }
    }

    pub fn data(&self) -> &T {
        match self {
            Panel::Ready { data, .. } => data,
        }
    }
}

/// Data that is partial or stale says so in words.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Caveat {
    pub kind: &'static str,
    pub text: String,
}

/// Words with times in them: `Line` in `web/src/view/common.ts`. A screen writes each time
/// in its reader's zone, so it is sent the time and not words for it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Words {
    Plain(String),
    Parts(Vec<Part>),
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Part {
    Text(String),
    /// A date and time.
    At {
        at: Time,
    },
    /// The day alone.
    On {
        on: Time,
    },
}

impl From<&str> for Words {
    fn from(text: &str) -> Words {
        Words::Plain(text.into())
    }
}

impl From<String> for Words {
    fn from(text: String) -> Words {
        Words::Plain(text)
    }
}

impl From<&str> for Part {
    fn from(text: &str) -> Part {
        Part::Text(text.into())
    }
}

impl From<String> for Part {
    fn from(text: String) -> Part {
        Part::Text(text)
    }
}

/// A badge: a word or two, with a tone.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StateBadge {
    pub text: String,
    pub tone: &'static str,
}

/// A label and its value.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Figure {
    pub label: String,
    pub value: Words,
}

/// One line of `settings.toml` that governs a screen.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SettingLine {
    pub key: String,
    pub line: usize,
    pub value: String,
}

/// The lines of `settings.toml` whose dotted key `wanted` accepts, with their line
/// numbers counted from 1 and their values as written.
pub fn setting_lines(text: &str, wanted: impl Fn(&str) -> bool) -> Vec<SettingLine> {
    let mut table = String::new();
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let bare = line.trim();
        if bare.starts_with('#') || bare.is_empty() {
            continue;
        }
        if let Some(name) = bare.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            table = name.trim().to_owned();
            continue;
        }
        let Some((key, value)) = bare.split_once('=') else {
            continue;
        };
        let key = if table.is_empty() {
            key.trim().to_owned()
        } else {
            format!("{table}.{}", key.trim())
        };
        let value = value
            .split(" #")
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if wanted(&key) && !value.is_empty() {
            out.push(SettingLine {
                key,
                line: i + 1,
                value,
            });
        }
    }
    out
}
