//! Your own card (issue #133): how you write, built only from messages you sent, so a
//! first draft can sound like you. Its lines say your usual length, how you open and
//! close, the language you write in and the phrase you ask with, each with the records
//! it was read from ([`measure`]). A line for one reader is stated only when your
//! messages to them show a difference.
//!
//! - It is read in code from the episode lines you wrote (author `me`), as of a time:
//!   nothing dated at or after it, nothing stored after it, and no record since erased or
//!   deleted. No model reads your messages for it.
//! - You can edit or remove any line. An edit is a dated row of your words beside the
//!   line as read; the line keeps its records. A removed line is left out.
//! - A first draft reads it through [`VoiceCard::for_draft`] only once [`ENOUGH`] of
//!   your messages are stored; until then the draft says why it is not in your voice.
//! - It never feeds a forecast: it writes only its own table, `memory_voice_edits`, and
//!   no belief, card version, episode or ledger row. The persona of the person you write
//!   to reads none of it.

mod language;
mod measure;

use std::collections::{BTreeMap, BTreeSet};

use gateway::{Content, Label, Rule, Settings};
use kernel::nouns::{EntityId, EventId, SourceId, Time};
use serde::Serialize;
use store::rusqlite::params;

pub use measure::{BY_READER, SHOWN};

use crate::{Memory, MemoryError, Result};
use measure::{Built, Read, lines_of};

/// Fewer messages you sent than this, and a first draft does not use your card.
pub const ENOUGH: usize = 5;

/// The longest edit of a line, in bytes.
pub const MAX_EDIT: usize = 500;

/// What a line measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    Length,
    Opening,
    Closing,
    Language,
    Request,
}

impl Measure {
    /// Every measure, in the order the card shows them.
    pub const ALL: [Measure; 5] = [
        Measure::Length,
        Measure::Opening,
        Measure::Closing,
        Measure::Language,
        Measure::Request,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Measure::Length => "length",
            Measure::Opening => "opening",
            Measure::Closing => "closing",
            Measure::Language => "language",
            Measure::Request => "request",
        }
    }
}

/// A record a line was read from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cited {
    pub record: EventId,
    pub source: SourceId,
    pub at: Time,
}

/// One line of your card.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VoiceLine {
    /// What names the line for an edit: the measure, and `:<reader>` for one reader's.
    pub key: String,
    pub measure: Measure,
    /// The one person it is about, for a difference by reader.
    pub reader: Option<EntityId>,
    /// The line as it stands: your edit, or as read.
    pub text: String,
    /// The line as read from your messages.
    pub built: String,
    pub edited: bool,
    /// Messages showing it, of those read for it.
    pub shown: usize,
    pub of: usize,
    /// The records showing it.
    pub records: Vec<Cited>,
}

/// Your card as of a time.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VoiceCard {
    pub as_of: Time,
    /// Messages you sent, read for it.
    pub sent: usize,
    /// Whether a first draft uses it: [`ENOUGH`] messages or more.
    pub enough: bool,
    pub needed: usize,
    /// Its lines, without the ones you removed.
    pub lines: Vec<VoiceLine>,
    /// The keys of the lines you removed.
    pub removed: Vec<String>,
}

/// What a first draft gets from your card.
#[derive(Clone, Debug, PartialEq)]
pub enum ForDraft {
    /// The lines it reads, and the same as prompt content: your edits as your own words,
    /// the rest labelled by the sources of the records they were read from.
    Used {
        lines: Vec<VoiceLine>,
        contents: Vec<Content>,
    },
    /// Not used; the draft says this.
    NotUsed { note: String },
}

fn key_of(measure: Measure, reader: Option<&EntityId>) -> String {
    match reader {
        Some(r) => format!("{}:{r}", measure.name()),
        None => measure.name().to_owned(),
    }
}

impl VoiceCard {
    /// What a first draft to `reader` reads: for each measure, the line for that reader
    /// if there is one, else the general line. Nothing, with the reason, while fewer than
    /// [`ENOUGH`] of your messages are stored or no line is left.
    pub fn for_draft(&self, reader: Option<&EntityId>, settings: &Settings) -> ForDraft {
        if !self.enough {
            let stored = match self.sent {
                0 => "none of your sent messages is stored yet".to_owned(),
                1 => "only 1 of your sent messages is stored".to_owned(),
                n => format!("only {n} of your sent messages are stored"),
            };
            return ForDraft::NotUsed {
                note: format!(
                    "Not written in your voice: {stored}, and {} are needed.",
                    self.needed
                ),
            };
        }
        let lines: Vec<VoiceLine> = Measure::ALL
            .iter()
            .filter_map(|&m| {
                let find = |who: Option<&EntityId>| {
                    self.lines
                        .iter()
                        .find(|l| l.measure == m && l.reader.as_ref() == who)
                };
                reader.and_then(|r| find(Some(r))).or_else(|| find(None))
            })
            .cloned()
            .collect();
        if lines.is_empty() {
            return ForDraft::NotUsed {
                note: "Not written in your voice: your card has no line left to use.".into(),
            };
        }
        // No date and no count here: the same lines are the same prompt, so asking again
        // reads the first draft's words from the cache.
        let mut contents = vec![Content::own("How you write, read from messages you sent:")];
        contents.extend(lines.iter().map(|l| {
            if l.edited {
                Content::own(l.text.clone())
            } else {
                Content::derived(l.text.clone(), &label(l, settings))
            }
        }));
        ForDraft::Used { lines, contents }
    }
}

/// The label of a line read from records: the strictest rule of their sources, and the
/// sources. A source the settings do not name is work data.
fn label(line: &VoiceLine, settings: &Settings) -> Label {
    let sources: BTreeSet<&SourceId> = line.records.iter().map(|c| &c.source).collect();
    let rule = if sources
        .iter()
        .any(|s| settings.sources.get(*s).is_none_or(|s| s.work))
    {
        Rule::Work
    } else {
        Rule::Personal
    };
    serde_json::from_value(serde_json::json!({ "rule": rule, "sources": sources }))
        .expect("a label is a rule and sources")
}

impl Memory<'_> {
    /// The messages you sent, as of a time: lines you wrote in episodes stored by then,
    /// dated before it, whose record is not erased or deleted. One per record; its reader
    /// is the one person its episodes are about, if they are about one person alone.
    fn sent(&self, as_of: Time) -> Result<Vec<Read>> {
        let rows: Vec<(String, String, i64, String, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT l.record, min(l.source), min(l.at), min(l.text),
                        json_group_array(DISTINCT p.entity)
                 FROM memory_lines l
                 JOIN memory_episodes e ON e.id = l.episode
                 JOIN memory_people p ON p.episode = l.episode
                 LEFT JOIN observed o ON o.id = l.record
                 WHERE l.author = 'me' AND l.at < ?1 AND e.recorded_at <= ?1
                   AND (o.id IS NULL OR (NOT o.erased AND NOT o.deleted))
                 GROUP BY l.record ORDER BY min(l.at), l.record",
            )?;
            q.query_map([as_of.0], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect()
        })?;
        rows.into_iter()
            .map(|(record, source, at, text, readers)| {
                let readers: Vec<String> = serde_json::from_str(&readers)
                    .map_err(|e| MemoryError::Store(format!("the readers of {record}: {e}")))?;
                let reader = match readers.as_slice() {
                    [one] => Some(EntityId::new(one.clone())),
                    _ => None,
                };
                Ok(Read::new(
                    EventId::new(record),
                    SourceId::new(source),
                    Time(at),
                    reader,
                    &text,
                ))
            })
            .collect()
    }

    /// Your edits by line, as of a time: your words, or `None` for a line you removed.
    fn voice_edits(&self, as_of: Time) -> Result<BTreeMap<String, Option<String>>> {
        let rows: Vec<(String, Option<String>)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT line, text FROM memory_voice_edits WHERE recorded_at <= ?1 ORDER BY n",
            )?;
            q.query_map([as_of.0], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })?;
        Ok(rows.into_iter().collect())
    }

    fn built(&self, as_of: Time) -> Result<(usize, Vec<Built>)> {
        let sent = self.sent(as_of)?;
        Ok((sent.len(), lines_of(&sent)))
    }

    /// Your card as of a time: the lines your sent messages show, with your edits.
    pub fn voice(&self, as_of: Time) -> Result<VoiceCard> {
        let (sent, built) = self.built(as_of)?;
        let edits = self.voice_edits(as_of)?;
        let mut lines = Vec::new();
        let mut removed = Vec::new();
        for b in built {
            let key = key_of(b.measure, b.reader.as_ref());
            match edits.get(&key) {
                Some(None) => removed.push(key),
                edit => lines.push(VoiceLine {
                    text: edit.cloned().flatten().unwrap_or_else(|| b.text.clone()),
                    edited: edit.is_some(),
                    key,
                    measure: b.measure,
                    reader: b.reader,
                    built: b.text,
                    shown: b.shown,
                    of: b.of,
                    records: b.records,
                }),
            }
        }
        Ok(VoiceCard {
            as_of,
            sent,
            enough: sent >= ENOUGH,
            needed: ENOUGH,
            lines,
            removed,
        })
    }

    /// The line your messages show under this key now, or why there is none.
    fn line_to_edit(&self, key: &str, now: Time) -> Result<Built> {
        let (_, built) = self.built(now)?;
        built
            .into_iter()
            .find(|b| key_of(b.measure, b.reader.as_ref()) == key)
            .ok_or_else(|| MemoryError::Invalid(format!("your card has no line {key}")))
    }

    fn put_edit(&self, line: &Built, key: &str, text: Option<&str>, now: Time) -> Result<()> {
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO memory_voice_edits (line, reader, text, recorded_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![key, line.reader.as_ref().map(EntityId::as_str), text, now.0],
            )
        })?;
        Ok(())
    }

    /// Put your words in place of a line. The line keeps the records it was read from.
    pub fn edit_voice(&self, key: &str, text: &str, now: Time) -> Result<VoiceLine> {
        let text = text.trim();
        if text.is_empty() {
            return Err(MemoryError::Invalid("an edit needs your words".into()));
        }
        if text.contains(['\n', '\r']) {
            return Err(MemoryError::Invalid(
                "a line of your card is one line".into(),
            ));
        }
        if text.len() > MAX_EDIT {
            return Err(MemoryError::Invalid(format!(
                "a line of your card is at most {MAX_EDIT} bytes"
            )));
        }
        let w = self.lock();
        let _g = w.hold();
        let line = self.line_to_edit(key, now)?;
        self.put_edit(&line, key, Some(text), now)?;
        self.voice(now)?
            .lines
            .into_iter()
            .find(|l| l.key == key)
            .ok_or_else(|| MemoryError::Store(format!("the edit of {key} was not read back")))
    }

    /// Leave a line out of your card.
    pub fn remove_voice(&self, key: &str, now: Time) -> Result<()> {
        let w = self.lock();
        let _g = w.hold();
        let line = self.line_to_edit(key, now)?;
        self.put_edit(&line, key, None, now)
    }
}
