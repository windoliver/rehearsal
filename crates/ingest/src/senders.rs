//! Machine senders (issue #128, sentence 3): how many records were marked automated, by
//! sender, and your overrule of a sender either way.
//!
//! Ingest marks a message `automated` when its headers, its sender's address, a bot id or
//! the agent say a machine sent it ([`sources::files::automated`]). An overrule is yours:
//! a sender you say is a machine has every message read as automated, and one you say is
//! a person has none, whatever the marks say. It changes no record, so taking it back
//! leaves the marks as ingest made them. Every change is a new version; none is
//! rewritten.

use std::collections::BTreeMap;

use kernel::nouns::Time;
use serde::Serialize;
use sources::files::{automated, envelope::handle};
use store::Db;
use store::rusqlite::params;

use crate::{IngestError, Result, tables};

/// One sender, as Sources shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sender {
    /// The sender's handle.
    pub sender: String,
    /// The current messages from this sender.
    pub records: usize,
    /// Of them, how many ingest marked automated.
    pub marked: usize,
    /// Why ingest marked them: each reason once, the most common first.
    pub why: Vec<String>,
    /// Your overrule: `Some(true)` a machine, `Some(false)` a person.
    pub overrule: Option<bool>,
}

impl Sender {
    /// How many of its records are read as automated now.
    pub fn automated(&self) -> usize {
        match self.overrule {
            Some(true) => self.records,
            Some(false) => 0,
            None => self.marked,
        }
    }
}

/// The overrules of one data folder.
pub struct Senders<'a> {
    db: &'a Db,
}

impl<'a> Senders<'a> {
    /// The overrules over `db`, making the tables if they are missing.
    pub fn open(db: &'a Db) -> Result<Senders<'a>> {
        tables::make(db)?;
        Ok(Senders { db })
    }

    /// Say a sender is a machine (`Some(true)`) or a person (`Some(false)`), or take your
    /// word back (`None`) so the marks ingest made stand.
    pub fn overrule(&self, sender: &str, automated: Option<bool>, now: Time) -> Result<()> {
        let sender = handle(sender);
        if sender.is_empty() {
            return Err(IngestError::Invalid("name a sender".into()));
        }
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO ingest_senders (sender, version, automated, recorded_at)
                 SELECT ?1, coalesce(max(version), 0) + 1, ?2, ?3
                 FROM ingest_senders WHERE sender = ?1",
                params![sender, automated, now.0],
            )
        })?;
        Ok(())
    }

    /// Each sender you overruled, and whether you said it is a machine.
    pub fn overrules(&self) -> Result<BTreeMap<String, bool>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT s.sender, s.automated FROM ingest_senders s
                 WHERE s.automated IS NOT NULL
                   AND s.version = (SELECT max(version) FROM ingest_senders WHERE sender = s.sender)",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })?)
    }

    /// Every sender with a record ingest marked automated, and every sender you
    /// overruled: most records read as automated first. Someone who writes to you, and
    /// whose mail program answered while they were away, is not among them.
    pub fn list(&self) -> Result<Vec<Sender>> {
        let rows: Vec<(Option<String>, bool, Option<String>)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT json_extract(o.fields, '$.sender_id'),
                        coalesce(json_extract(o.fields, '$.automated'), 0) = 1,
                        json_extract(o.fields, '$.automated_by')
                 FROM observed o
                 WHERE o.type = 'message' AND o.deleted = 0 AND o.erased = 0
                   AND NOT EXISTS (SELECT 1 FROM observed n WHERE n.supersedes = o.id)",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect()
        })?;
        let overrules = self.overrules()?;
        let mut senders: BTreeMap<String, (usize, usize, BTreeMap<String, usize>)> =
            BTreeMap::new();
        for (sender, marked, why) in rows {
            let sender = handle(sender.as_deref().unwrap_or_default());
            if sender.is_empty() {
                continue;
            }
            let s = senders.entry(sender).or_default();
            s.0 += 1;
            if marked {
                s.1 += 1;
                *s.2.entry(why.unwrap_or_default()).or_default() += 1;
            }
        }
        let mut out: Vec<Sender> = senders
            .into_iter()
            .filter(|(sender, (records, marked, why))| {
                let away = marked < records && why.keys().all(|w| automated::is_answer(w));
                *marked > 0 && !away || overrules.contains_key(sender)
            })
            .map(|(sender, (records, marked, why))| {
                let mut why: Vec<(String, usize)> =
                    why.into_iter().filter(|(w, _)| !w.is_empty()).collect();
                why.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                Sender {
                    overrule: overrules.get(&sender).copied(),
                    sender,
                    records,
                    marked,
                    why: why.into_iter().map(|(w, _)| w).collect(),
                }
            })
            .collect();
        // A sender you overruled before any record from it arrived.
        for (sender, automated) in &overrules {
            if !out.iter().any(|s| &s.sender == sender) {
                out.push(Sender {
                    sender: sender.clone(),
                    records: 0,
                    marked: 0,
                    why: Vec::new(),
                    overrule: Some(*automated),
                });
            }
        }
        out.sort_by(|a, b| {
            b.automated()
                .cmp(&a.automated())
                .then_with(|| a.sender.cmp(&b.sender))
        });
        Ok(out)
    }
}
