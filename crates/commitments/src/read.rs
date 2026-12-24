//! Reading later records for open items (Build 9). Whether a promise was kept settles by
//! rule where a record shows it: a promise only to write back is kept when its owner
//! writes in the conversation, and not by an automatic reply (issue 234). A conversation
//! is a thread with those above it and below it. Otherwise the judge of 3.3 reads each
//! later message of the conversation against the rubric this package writes. With no
//! rubric, or one the judge will not read with, nothing is read: the judge never guesses.

use std::collections::BTreeMap;

use judge::{Rubric, Verdict};
use kernel::nouns::{Event, Time};
use serde::Serialize;
use store::rusqlite::params;

use crate::item::{self, Item, Mark, ShowsAs, State};
use crate::records::{self, Conversations, Record, for_item, promise_of, sent_to, wrote};
use crate::{Commitments, Result};

/// The judge and the rubric it reads later records against.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub rubric: &'a Rubric,
    pub verdict: &'a dyn Verdict,
}

/// What a pass of reading did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Read {
    pub by_rule: usize,
    pub by_judge: usize,
    /// Records the judge could not read: no rubric, a stopped one, or no verdict.
    pub unread: usize,
    pub done: usize,
    pub released: usize,
}

/// The later records an item's outcome would show in, up to `until`: the messages of
/// its conversation, or for an item with no thread, those between its owner and the
/// person it was promised to. For an item you owe that is more than writing back, your
/// decisions in coding-agent sessions are among them too (issue 135). Records that state
/// it are not.
pub(crate) fn later(
    c: &Commitments<'_>,
    joined: &Conversations,
    item: &Item,
    until: Time,
) -> Result<Vec<Record>> {
    let mut found = match &item.thread {
        Some(t) => records::in_conversation(c.db, joined, t, item.found_at, until)?,
        None => records::exchanged(c.db, &item.owner, &item.to, item.found_at, until)?,
    };
    if item.owner.is_you() && item.shows_as != ShowsAs::Reply {
        for r in records::decisions(c.db, item.found_at, until)? {
            if !found.iter().any(|f| f.id() == r.id()) {
                found.push(r);
            }
        }
        found.sort_by_key(|r| (r.at(), r.seq));
    }
    let mentions: Vec<String> = c.db.read_sql(|c| {
        let mut q = c.prepare("SELECT record FROM commitments_mentions WHERE item = ?1")?;
        let rows = q.query_map([&item.id], |r| r.get(0))?;
        rows.collect()
    })?;
    Ok(found
        .into_iter()
        .filter(|r| !mentions.iter().any(|m| m == r.id().as_str()))
        .collect())
}

/// A promise only to write back is done when its owner writes.
fn writes_back(item: &Item, r: &Record) -> bool {
    item.shows_as == ShowsAs::Reply
        && wrote(r, &item.owner)
        && (item.thread.is_some() || sent_to(r, &item.to))
}

impl Commitments<'_> {
    /// Read the later records of every open item that have not been read for it, by rule
    /// first and then, if a rubric is given, by the judge.
    pub fn read(&self, reader: Option<Reader<'_>>, now: Time) -> Result<Read> {
        let mut done = Read::default();
        let open = self
            .db
            .read_sql(|c| item::query(c, "i.state = 'open'", &[]))?;
        let automated = records::automated(self.db)?;
        let joined = match open.is_empty() {
            true => Conversations::default(),
            false => Conversations::read(self.db)?,
        };
        for item in open {
            let until = item.end().map_or(now, |end| end.min(now));
            // Each record read for the item, and whether the rule passed over it as an
            // automatic reply.
            let read: BTreeMap<String, bool> = self.db.read_sql(|c| {
                let mut q = c.prepare(
                    "SELECT record, outcome = 'neither' AND by = 'rule'
                     FROM commitments_readings WHERE item = ?1",
                )?;
                let rows = q.query_map([&item.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect()
            })?;
            let promise = records::one(self.db, &item.record)?;
            for r in later(self, &joined, &item, until)? {
                let machine = automated.is(&r.event);
                // You have since said its sender is a person: it is read again.
                let again = |passed_over: &bool| *passed_over && !machine;
                if read.get(r.id().as_str()).is_some_and(|p| !again(p)) {
                    continue;
                }
                let (outcome, by) = if writes_back(&item, &r) {
                    done.by_rule += 1;
                    (if machine { "neither" } else { "done" }.to_owned(), "rule")
                } else if let Some(reader) = reader {
                    let reply = Event {
                        id: for_item(r.id(), &item.id),
                        ..r.event.clone()
                    };
                    let asked = promise.as_ref().map(|p| Event {
                        id: promise_of(&item.record, &item.id),
                        ..p.event.clone()
                    });
                    match reader
                        .verdict
                        .verdict(reader.rubric, &reply, asked.as_ref(), now)
                    {
                        Some(o) if ["done", "released", "neither"].contains(&o.as_str()) => {
                            done.by_judge += 1;
                            (o, "judge")
                        }
                        _ => {
                            done.unread += 1;
                            continue;
                        }
                    }
                } else {
                    done.unread += 1;
                    continue;
                };
                let ends = self.keep_reading(&item, &r, &outcome, by, now)?;
                match (ends, outcome.as_str()) {
                    (true, "done") => done.done += 1,
                    (true, "released") => done.released += 1,
                    _ => {}
                }
                if ends {
                    break;
                }
            }
        }
        Ok(done)
    }

    /// Keep one reading, and end the item if it shows it done or let go. True if it
    /// ended the item.
    fn keep_reading(
        &self,
        item: &Item,
        r: &Record,
        outcome: &str,
        by: &str,
        now: Time,
    ) -> Result<bool> {
        let release_ends = !self.wording.move_as_new;
        Ok(self.db.write_sql(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO commitments_readings (item, record, at, outcome, by)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![item.id, r.id().as_str(), r.at().0, outcome, by],
            )?;
            let ends = match outcome {
                "done" => {
                    let kept = item
                        .due
                        .filter(|_| !item.due_from_text)
                        .map(|due| r.at() <= due);
                    item::end(tx, &item.id, State::Done, kept, r.at())?;
                    true
                }
                "released" if release_ends => {
                    item::end(tx, &item.id, State::Released, None, r.at())?;
                    true
                }
                _ => false,
            };
            if ends {
                let mark = Mark::new(outcome, r.at(), Some(r.id()), by);
                item::put_mark(tx, &item.id, &mark, now)?;
            }
            Ok(ends)
        })?)
    }

    /// Whether every later record of an item up to `until` has been read for it.
    pub(crate) fn all_read(&self, item: &Item, until: Time) -> Result<bool> {
        let later = later(self, &Conversations::read(self.db)?, item, until)?;
        let read: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare("SELECT record FROM commitments_readings WHERE item = ?1")?;
            let rows = q.query_map([&item.id], |r| r.get(0))?;
            rows.collect()
        })?;
        Ok(later.iter().all(|r| {
            read.iter().any(|id| id == r.id().as_str())
                || (item.shows_as == ShowsAs::Reply && !wrote(r, &item.owner))
        }))
    }
}
