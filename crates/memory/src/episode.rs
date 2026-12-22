//! Episodes (Build 1; design §04 "Episode", §07 "Episodes · immutable rows"): a thread,
//! meeting or stretch of related records, stored verbatim with its importance. An episode
//! is never changed: the same episode again is no change, and the same id with anything
//! else is refused. A thread that goes on later is a new episode in the same thread. The
//! one exception is a credential in a line stored before ingest masked them
//! ([`crate::mask_lines`]).
//!
//! Each episode is full-text indexed and has a vector, for retrieval.

use kernel::nouns::{EntityId, EventId, SourceId, Time};
use serde::{Deserialize, Serialize};
use store::rusqlite::{OptionalExtension, Transaction, params};

use crate::{Memory, MemoryError, Result, embed};

/// One record of an episode, verbatim.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub record: EventId,
    pub source: SourceId,
    /// When it happened.
    pub at: Time,
    /// Who wrote it: an entity id, or `me`.
    pub from: String,
    /// Its text as the record holds it, without an earlier message it quotes.
    pub text: String,
}

/// A stretch of related records, and who it is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub id: String,
    /// The thread it belongs to: records from two threads are independent.
    pub thread: String,
    /// The people it is about (you are not listed).
    pub about: Vec<EntityId>,
    /// Its records, in time order.
    pub lines: Vec<Line>,
    /// How much it matters, from 0 to 1.
    pub importance: f64,
}

impl Episode {
    /// Its text, as search reads it.
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn problems(&self) -> Option<String> {
        if self.id.is_empty() || self.thread.is_empty() {
            return Some("an episode has an id and a thread".into());
        }
        if self.about.is_empty() {
            return Some(format!("episode {} is about no one", self.id));
        }
        if self.lines.is_empty() {
            return Some(format!("episode {} holds no record", self.id));
        }
        if !(0.0..=1.0).contains(&self.importance) {
            return Some(format!(
                "the importance of {} is a share from 0 to 1",
                self.id
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        if let Some(l) = self.lines.iter().find(|l| !seen.insert(&l.record)) {
            return Some(format!(
                "record {} is in episode {} twice",
                l.record, self.id
            ));
        }
        None
    }
}

/// The search key of an episode.
pub(crate) fn item(id: &str) -> String {
    format!("episode/{id}")
}

/// Index a text for full-text and vector search under `item`.
pub(crate) fn index(tx: &Transaction, item: &str, text: &str) -> store::rusqlite::Result<()> {
    tx.execute("DELETE FROM memory_search WHERE item = ?1", [item])?;
    tx.execute(
        "INSERT INTO memory_search (item, text) VALUES (?1, ?2)",
        params![item, text],
    )?;
    tx.execute(
        "INSERT INTO memory_vectors (item, model, dims, embedding) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (item, model) DO UPDATE SET dims = excluded.dims, embedding = excluded.embedding",
        params![
            item,
            embed::MODEL,
            embed::DIMS as i64,
            embed::to_bytes(&embed::embed(text))
        ],
    )?;
    Ok(())
}

impl Memory<'_> {
    /// Store an episode verbatim. True when it is new; false when the same episode is
    /// already held.
    pub fn store_episode(&self, episode: &Episode, now: Time) -> Result<bool> {
        let w = self.lock();
        let _g = w.hold();
        self.store_episode_held(episode, now)
    }

    pub(crate) fn store_episode_held(&self, episode: &Episode, now: Time) -> Result<bool> {
        if let Some(why) = episode.problems() {
            return Err(MemoryError::Invalid(why));
        }
        if let Some((held, _)) = self.episode(&episode.id)? {
            return if held == *episode {
                Ok(false)
            } else {
                Err(MemoryError::Refused(format!(
                    "episode {} is stored, and an episode is never changed",
                    episode.id
                )))
            };
        }
        let started = episode.lines.iter().map(|l| l.at).min().expect("lines");
        let ended = episode.lines.iter().map(|l| l.at).max().expect("lines");
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO memory_episodes (id, thread, importance, started_at, ended_at, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![episode.id, episode.thread, episode.importance, started.0, ended.0, now.0],
            )?;
            for (n, who) in episode.about.iter().enumerate() {
                tx.execute(
                    "INSERT OR IGNORE INTO memory_people (episode, entity, n) VALUES (?1, ?2, ?3)",
                    params![episode.id, who.as_str(), n as i64],
                )?;
            }
            for (n, l) in episode.lines.iter().enumerate() {
                tx.execute(
                    "INSERT INTO memory_lines (episode, n, record, source, at, author, text)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        episode.id,
                        n as i64,
                        l.record.as_str(),
                        l.source.as_str(),
                        l.at.0,
                        l.from,
                        l.text
                    ],
                )?;
            }
            index(tx, &item(&episode.id), &episode.text())
        })?;
        Ok(true)
    }

    /// An episode as stored, and when it was stored.
    pub fn episode(&self, id: &str) -> Result<Option<(Episode, Time)>> {
        let head: Option<(String, f64, i64)> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT thread, importance, recorded_at FROM memory_episodes WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
        })?;
        let Some((thread, importance, recorded)) = head else {
            return Ok(None);
        };
        let (about, lines) = self.db.read_sql(|c| {
            let mut q = c.prepare("SELECT entity FROM memory_people WHERE episode = ?1 ORDER BY n")?;
            let about: Vec<String> = q.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
            let mut q = c.prepare(
                "SELECT record, source, at, author, text FROM memory_lines WHERE episode = ?1 ORDER BY n",
            )?;
            let lines: Vec<Line> = q
                .query_map([id], |r| {
                    Ok(Line {
                        record: EventId::new(r.get::<_, String>(0)?),
                        source: SourceId::new(r.get::<_, String>(1)?),
                        at: Time(r.get(2)?),
                        from: r.get(3)?,
                        text: r.get(4)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            Ok((about, lines))
        })?;
        Ok(Some((
            Episode {
                id: id.to_owned(),
                thread,
                about: about.into_iter().map(EntityId::new).collect(),
                lines,
                importance,
            },
            Time(recorded),
        )))
    }

    /// The newest message `who` wrote before `before`, of those stored by then.
    pub fn last_written(&self, who: &EntityId, before: Time) -> Result<Option<Line>> {
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT l.record, l.source, l.at, l.author, l.text
                 FROM memory_people p JOIN memory_episodes e ON e.id = p.episode
                 JOIN memory_lines l ON l.episode = e.id
                 WHERE p.entity = ?1 AND l.author = ?1 AND l.at < ?2 AND e.recorded_at <= ?2
                 ORDER BY l.at DESC, l.record LIMIT 1",
                params![who.as_str(), before.0],
                |r| {
                    Ok(Line {
                        record: EventId::new(r.get::<_, String>(0)?),
                        source: SourceId::new(r.get::<_, String>(1)?),
                        at: Time(r.get(2)?),
                        from: r.get(3)?,
                        text: r.get(4)?,
                    })
                },
            )
            .optional()
        })?)
    }

    /// The stored line of a record in an episode about `who`, with its episode and thread.
    pub(crate) fn line_about(
        &self,
        record: &EventId,
        who: &EntityId,
    ) -> Result<Option<(Line, String, String)>> {
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT l.record, l.source, l.at, l.author, l.text, e.id, e.thread
                 FROM memory_lines l JOIN memory_episodes e ON e.id = l.episode
                 JOIN memory_people p ON p.episode = e.id
                 WHERE l.record = ?1 AND p.entity = ?2 ORDER BY e.recorded_at, l.n LIMIT 1",
                params![record.as_str(), who.as_str()],
                |r| {
                    Ok((
                        Line {
                            record: EventId::new(r.get::<_, String>(0)?),
                            source: SourceId::new(r.get::<_, String>(1)?),
                            at: Time(r.get(2)?),
                            from: r.get(3)?,
                            text: r.get(4)?,
                        },
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
        })?)
    }

    /// The people anything is stored about.
    pub(crate) fn people(&self) -> Result<Vec<EntityId>> {
        let ids: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT entity FROM memory_people UNION SELECT about FROM memory_claims
                 UNION SELECT entity FROM memory_cards ORDER BY 1",
            )?;
            q.query_map([], |r| r.get(0))?.collect()
        })?;
        Ok(ids.into_iter().map(EntityId::new).collect())
    }
}
