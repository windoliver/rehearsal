//! Who and what may be read (design §04 "Source", §08 defaults "Scope", §10 "Other
//! people's messages"; package 2.1, sentences 7, 12 and 13).
//!
//! A source is one connected account or import folder. It has two marks:
//!
//! - **work**: off until you enable it. Marking a source as work later turns it off again.
//! - **sensitive**: never read by hand-off, the route where a coding agent with tools reads
//!   message bodies on the app's behalf.
//!
//! Its scope is an allow-list with a never-read list in front of it, per person and per
//! channel. [`SourceScope::judge`] applies the block rules first, and they always win; then
//! the allow-list. With no allow-list, nothing is read. In a mixed thread only allowed
//! authors are read: another author's message is [`Verdict::OutOfScope`], and ingest marks
//! the gap.
//!
//! What a record's people and channel are, from the envelope of §10: its author is
//! `sender_id` (an event's organiser is stored there too); its other people are the
//! `recipients` and `attendees`; its channel is `thread_id`, or `account` for a
//! transaction. A chat message also names the channel its thread is in, `channel_id`
//! (#130), and a channel rule matches either. A record from someone else is allowed by
//! its author or its channel; a record you sent, by its channel or by any of its
//! recipients.
//!
//! The book is kept in two tables of this crate's own in the data folder, made when it
//! opens: `privacy_sources` and `privacy_rules`.

#![forbid(unsafe_code)]

pub mod confirm;
pub mod erase;
pub mod exports;
pub mod keys;
pub mod wipe;

use std::fmt;

use kernel::api::StoreError;
use kernel::nouns::{Event, SourceId, Time, Value};
use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

/// A source's marks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    /// Off until you enable it.
    pub work: bool,
    /// Never read by hand-off.
    pub sensitive: bool,
}

/// What a rule is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    /// A handle: an address, a phone number, a name as a source writes it.
    Person,
    /// A thread, chat or channel id, or a transaction's account.
    Channel,
    /// Everything in the source.
    All,
}

impl On {
    fn as_str(self) -> &'static str {
        match self {
            On::Person => "person",
            On::Channel => "channel",
            On::All => "all",
        }
    }

    pub fn parse(text: &str) -> Option<On> {
        match text {
            "person" => Some(On::Person),
            "channel" => Some(On::Channel),
            "all" => Some(On::All),
            _ => None,
        }
    }
}

/// One allow or block rule.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Rule {
    pub on: On,
    /// The handle or channel, as a handle: lower case, runs of space made one. Empty for
    /// [`On::All`].
    pub value: String,
}

impl Rule {
    pub fn new(on: On, value: &str) -> Rule {
        Rule {
            on,
            value: if on == On::All {
                String::new()
            } else {
                handle(value)
            },
        }
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.on {
            On::All => f.write_str("all"),
            on => write!(f, "{} {}", on.as_str(), self.value),
        }
    }
}

/// Whether a rule lets a record in or keeps it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    Block,
}

impl Effect {
    fn as_str(self) -> &'static str {
        match self {
            Effect::Allow => "allow",
            Effect::Block => "block",
        }
    }
}

/// How a source is being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// By the app itself: a file you add, or a connector.
    Direct,
    /// By a coding agent that read it through its own connector and handed the records in.
    Handoff,
}

/// What scope says of one record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Read,
    /// Not on the allow-list. In a thread that has allowed authors, this is the gap.
    OutOfScope,
    /// On the never-read list.
    Blocked,
}

/// One source as the book holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceScope {
    pub source: SourceId,
    pub marks: Marks,
    pub enabled: bool,
    pub allow: Vec<Rule>,
    pub block: Vec<Rule>,
    pub added_at: Time,
}

/// An address, a name or an id as a handle: lower case, runs of space made one.
pub fn handle(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn text<'e>(e: &'e Event, field: &str) -> Option<&'e str> {
    e.fields
        .get(field)
        .and_then(Value::as_text)
        .filter(|s| !s.is_empty())
}

/// A JSON list of handles stored as text, or the `to` and `cc` of a recipients object.
fn handles_in(e: &Event, field: &str) -> Vec<String> {
    let Some(raw) = text(e, field) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let lists: Vec<&serde_json::Value> = match &json {
        serde_json::Value::Array(_) => vec![&json],
        serde_json::Value::Object(o) => ["to", "cc"].iter().filter_map(|k| o.get(*k)).collect(),
        _ => Vec::new(),
    };
    lists
        .into_iter()
        .filter_map(serde_json::Value::as_array)
        .flatten()
        .filter_map(|v| v.as_str().map(handle))
        .filter(|h| !h.is_empty())
        .collect()
}

/// The record's author, if it names one.
pub fn author(e: &Event) -> Option<String> {
    text(e, "sender_id").map(handle)
}

/// The record's other people: recipients and attendees.
pub fn others(e: &Event) -> Vec<String> {
    let mut out = handles_in(e, "recipients");
    out.extend(handles_in(e, "attendees"));
    out
}

/// The record's channel: its thread, chat or channel, a transaction's account, or the
/// repository, folder or space that a document is in.
pub fn channel(e: &Event) -> Option<String> {
    text(e, "thread_id")
        .or_else(|| text(e, "account"))
        .or_else(|| text(e, "container"))
        .map(handle)
}

fn from_self(e: &Event) -> bool {
    e.fields.get("is_from_self") == Some(&Value::Bool(true)) || called_by_you(e)
}

/// A meeting that the owner of the calendar it is on organises.
fn called_by_you(e: &Event) -> bool {
    let seen = text(e, "seen_via").and_then(|t| serde_json::from_str(t).ok());
    let seen: Vec<serde_json::Value> = seen.unwrap_or_default();
    let mut accounts = seen.iter().filter_map(|l| l["account_id"].as_str());
    e.kind.as_str() == "event"
        && author(e).is_some_and(|organiser| accounts.any(|a| handle(a) == organiser))
}

impl SourceScope {
    /// A whole archive includes unparsed items as well as the records we
    /// recognise. Only an unrestricted source can keep the original bytes.
    pub fn may_keep_archive(&self) -> bool {
        self.enabled && self.block.is_empty() && self.allow.iter().any(|r| r.on == On::All)
    }

    /// Block rules first, and they always win; then the allow-list.
    pub fn judge(&self, record: &Event) -> Verdict {
        let author = author(record);
        let others = others(record);
        let channel = channel(record);
        let chat = text(record, "channel_id").map(handle);
        let matches = |rule: &Rule, people: &[&String]| match rule.on {
            On::All => true,
            On::Channel => [&channel, &chat]
                .iter()
                .any(|c| c.as_deref() == Some(rule.value.as_str())),
            On::Person => people.iter().any(|p| **p == rule.value),
        };
        let everyone: Vec<&String> = author.iter().chain(&others).collect();
        if self.block.iter().any(|r| matches(r, &everyone)) {
            return Verdict::Blocked;
        }
        // Who can let it in: its author, or, for what you sent, the people it went to.
        let admitted: Vec<&String> = if from_self(record) {
            others.iter().collect()
        } else {
            author.iter().collect()
        };
        if self.allow.iter().any(|r| matches(r, &admitted)) {
            Verdict::Read
        } else {
            Verdict::OutOfScope
        }
    }

    /// Whether the source may be read by this route at all.
    pub fn may_read(&self, route: Route) -> Result<(), String> {
        if !self.enabled {
            return Err(if self.marks.work {
                format!(
                    "{} is a work source and is off until you enable it: rehearsal scope enable {}",
                    self.source, self.source
                )
            } else {
                format!(
                    "{} is off; turn it on with rehearsal scope enable {}",
                    self.source, self.source
                )
            });
        }
        if route == Route::Handoff && self.marks.sensitive {
            return Err(format!(
                "{} is marked sensitive and is never read by hand-off",
                self.source
            ));
        }
        Ok(())
    }
}

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS privacy_sources (
    source TEXT PRIMARY KEY CHECK (source <> ''),
    work INTEGER NOT NULL CHECK (work IN (0, 1)),
    sensitive INTEGER NOT NULL CHECK (sensitive IN (0, 1)),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    added_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS privacy_rules (
    source TEXT NOT NULL REFERENCES privacy_sources (source),
    effect TEXT NOT NULL CHECK (effect IN ('allow', 'block')),
    rule_on TEXT NOT NULL CHECK (rule_on IN ('person', 'channel', 'all')),
    value TEXT NOT NULL,
    PRIMARY KEY (source, effect, rule_on, value)
) STRICT;
";

/// The scope book of one data folder.
pub struct Book<'a> {
    db: &'a Db,
}

impl<'a> Book<'a> {
    /// The book, its tables made if they are missing.
    pub fn open(db: &'a Db) -> Result<Book<'a>, StoreError> {
        db.write_sql(|tx| tx.execute_batch(TABLES))?;
        Ok(Book { db })
    }

    /// Read the current rules without initializing or changing an older store.
    pub fn stored(db: &'a Db) -> Result<Vec<SourceScope>, StoreError> {
        if !db.read_sql(|c| c.table_exists(None, "privacy_sources"))? {
            return Ok(Vec::new());
        }
        Book { db }.list()
    }

    /// Add a source with its marks. A work source starts off; any other starts on. A
    /// source already in the book is left as it is.
    pub fn add(&self, source: &SourceId, marks: Marks, now: Time) -> Result<(), StoreError> {
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO privacy_sources (source, work, sensitive, enabled, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (source) DO NOTHING",
                params![
                    source.as_str(),
                    marks.work,
                    marks.sensitive,
                    !marks.work,
                    now.0
                ],
            )?;
            Ok(())
        })
    }

    /// The first export opts a new source into the whole file. Make that
    /// choice atomically, so a concurrent scope edit cannot be widened.
    pub fn add_export(&self, source: &SourceId, now: Time) -> Result<bool, StoreError> {
        self.db.write_sql(|tx| {
            let added = tx.execute(
                "INSERT INTO privacy_sources (source, work, sensitive, enabled, added_at)
                 VALUES (?1, 0, 0, 1, ?2) ON CONFLICT (source) DO NOTHING",
                params![source.as_str(), now.0],
            )?;
            if added == 0 {
                return Ok(false);
            }
            tx.execute(
                "INSERT INTO privacy_rules (source, effect, rule_on, value) VALUES (?1, 'allow', 'all', '')",
                [source.as_str()],
            )?;
            Ok(true)
        })
    }

    /// Change a source's marks. Marking it as work turns it off until you enable it.
    pub fn mark(&self, source: &SourceId, marks: Marks) -> Result<(), StoreError> {
        self.change(source, |tx| {
            tx.execute(
                "UPDATE privacy_sources SET work = ?2, sensitive = ?3,
                   enabled = CASE WHEN ?2 AND NOT work THEN 0 ELSE enabled END
                 WHERE source = ?1",
                params![source.as_str(), marks.work, marks.sensitive],
            )
        })
    }

    /// Turn a source on or off.
    pub fn enable(&self, source: &SourceId, on: bool) -> Result<(), StoreError> {
        self.change(source, |tx| {
            tx.execute(
                "UPDATE privacy_sources SET enabled = ?2 WHERE source = ?1",
                params![source.as_str(), on],
            )
        })
    }

    pub fn allow(&self, source: &SourceId, rule: &Rule) -> Result<(), StoreError> {
        self.put(source, Effect::Allow, rule)
    }

    pub fn block(&self, source: &SourceId, rule: &Rule) -> Result<(), StoreError> {
        self.put(source, Effect::Block, rule)
    }

    /// Take one allow or block rule away.
    pub fn remove(&self, source: &SourceId, effect: Effect, rule: &Rule) -> Result<(), StoreError> {
        self.change(source, |tx| {
            tx.execute(
                "DELETE FROM privacy_rules
                 WHERE source = ?1 AND effect = ?2 AND rule_on = ?3 AND value = ?4",
                params![
                    source.as_str(),
                    effect.as_str(),
                    rule.on.as_str(),
                    rule.value
                ],
            )
        })
    }

    fn put(&self, source: &SourceId, effect: Effect, rule: &Rule) -> Result<(), StoreError> {
        let rule = Rule::new(rule.on, &rule.value);
        if rule.on != On::All && rule.value.is_empty() {
            return Err(StoreError(format!(
                "a {} rule names someone",
                rule.on.as_str()
            )));
        }
        self.change(source, |tx| {
            tx.execute(
                "INSERT OR IGNORE INTO privacy_rules (source, effect, rule_on, value)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    source.as_str(),
                    effect.as_str(),
                    rule.on.as_str(),
                    rule.value
                ],
            )
        })
    }

    /// Run a change on a source the book holds.
    fn change(
        &self,
        source: &SourceId,
        f: impl FnOnce(&rusqlite::Transaction) -> rusqlite::Result<usize>,
    ) -> Result<(), StoreError> {
        let known = self.db.write_sql(|tx| {
            let known: bool = tx.query_row(
                "SELECT count(*) > 0 FROM privacy_sources WHERE source = ?1",
                [source.as_str()],
                |r| r.get(0),
            )?;
            if known {
                f(tx)?;
            }
            Ok(known)
        })?;
        if known {
            Ok(())
        } else {
            Err(StoreError(format!(
                "there is no source {source}; add it first"
            )))
        }
    }

    /// One source, with its rules.
    pub fn get(&self, source: &SourceId) -> Result<Option<SourceScope>, StoreError> {
        let row = self.db.read_sql(|c| {
            c.query_row(
                "SELECT work, sensitive, enabled, added_at FROM privacy_sources WHERE source = ?1",
                [source.as_str()],
                |r| {
                    Ok((
                        r.get::<_, bool>(0)?,
                        r.get::<_, bool>(1)?,
                        r.get::<_, bool>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()
        })?;
        let Some((work, sensitive, enabled, added_at)) = row else {
            return Ok(None);
        };
        let rules: Vec<(String, String, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT effect, rule_on, value FROM privacy_rules WHERE source = ?1
                 ORDER BY effect, rule_on, value",
            )?;
            let rows = q.query_map([source.as_str()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        })?;
        let mut scope = SourceScope {
            source: source.clone(),
            marks: Marks { work, sensitive },
            enabled,
            allow: Vec::new(),
            block: Vec::new(),
            added_at: Time(added_at),
        };
        for (effect, on, value) in rules {
            let Some(on) = On::parse(&on) else { continue };
            let rule = Rule { on, value };
            if effect == "block" {
                scope.block.push(rule);
            } else {
                scope.allow.push(rule);
            }
        }
        Ok(Some(scope))
    }

    /// Make one change, as `rehearsal scope` asks for it, and return the source after it.
    pub fn apply(&self, change: &Change, now: Time) -> Result<SourceScope, StoreError> {
        let source = match change {
            Change::Add {
                source,
                work,
                sensitive,
            } => {
                self.add(
                    source,
                    Marks {
                        work: *work,
                        sensitive: *sensitive,
                    },
                    now,
                )?;
                source
            }
            Change::Allow { source, on, value } => {
                self.allow(source, &Rule::new(*on, value))?;
                source
            }
            Change::Block { source, on, value } => {
                self.block(source, &Rule::new(*on, value))?;
                source
            }
            Change::Remove {
                source,
                effect,
                on,
                value,
            } => {
                self.remove(source, *effect, &Rule::new(*on, value))?;
                source
            }
            Change::Mark {
                source,
                work,
                sensitive,
            } => {
                self.mark(
                    source,
                    Marks {
                        work: *work,
                        sensitive: *sensitive,
                    },
                )?;
                source
            }
            Change::Enable { source } => {
                self.enable(source, true)?;
                source
            }
            Change::Disable { source } => {
                self.enable(source, false)?;
                source
            }
        };
        self.get(source)?
            .ok_or_else(|| StoreError(format!("there is no source {source}; add it first")))
    }

    /// Every source, by name.
    pub fn list(&self) -> Result<Vec<SourceScope>, StoreError> {
        let names: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare("SELECT source FROM privacy_sources ORDER BY source")?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect()
        })?;
        let mut out = Vec::new();
        for name in names {
            if let Some(scope) = self.get(&SourceId::new(name))? {
                out.push(scope);
            }
        }
        Ok(out)
    }
}

/// One change to the book, as `rehearsal scope` and `POST /scope` carry it:
/// `{"action": "block", "source": "mail", "on": "person", "value": "bob@example.net"}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Change {
    Add {
        source: SourceId,
        #[serde(default)]
        work: bool,
        #[serde(default)]
        sensitive: bool,
    },
    Allow {
        source: SourceId,
        on: On,
        #[serde(default)]
        value: String,
    },
    Block {
        source: SourceId,
        on: On,
        #[serde(default)]
        value: String,
    },
    Remove {
        source: SourceId,
        effect: Effect,
        on: On,
        #[serde(default)]
        value: String,
    },
    Mark {
        source: SourceId,
        #[serde(default)]
        work: bool,
        #[serde(default)]
        sensitive: bool,
    },
    Enable {
        source: SourceId,
    },
    Disable {
        source: SourceId,
    },
}
