//! Forgetting a person (design §08 "Erasure"; done when 4): erasing them removes their
//! episodes, beliefs, card versions and vectors, from the database and every snapshot.
//! The store erases its own rows first (the belief log keeps content-free markers); then
//! the library's tables lose every row about the person: the episodes about them or
//! holding their words, their claims and the steps, links and reasons beside them, their
//! cards, goals, proposals and flags, your edits of your own card's lines about them,
//! and their text in the search index and vectors.
//! Deleted content is overwritten (`secure_delete`) and the index is merged afterwards.
//!
//! The command that asks for this is package 6.3's.

use kernel::nouns::EntityId;
use store::Target;
use store::rusqlite::{Connection, Transaction};

use crate::episode::item;
use crate::tables::{LAST, VOICE_EDITS};
use crate::text::list;
use crate::{Memory, MemoryError, Result};

/// What erasing a person removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Erased {
    pub episodes: usize,
    pub beliefs: usize,
    pub cards: usize,
    pub vectors: usize,
    pub goals: usize,
    /// Snapshots the library's rows were erased from.
    pub snapshots: usize,
    /// What the store erased.
    pub store: store::Erased,
}

const IN1: &str = "IN (SELECT value FROM json_each(?1))";

fn erase_rows(tx: &Transaction, who: &str) -> store::rusqlite::Result<Erased> {
    let strings = |sql: &str| -> store::rusqlite::Result<Vec<String>> {
        let mut q = tx.prepare(sql)?;
        q.query_map([who], |r| r.get(0))?.collect()
    };
    let episode_ids = strings(
        "SELECT episode FROM memory_people WHERE entity = ?1
         UNION SELECT episode FROM memory_lines WHERE author = ?1",
    )?;
    let belief_ids = strings("SELECT belief FROM memory_claims WHERE about = ?1")?;
    let items: Vec<String> = episode_ids
        .iter()
        .map(|e| item(e))
        .chain(belief_ids.iter().cloned())
        .collect();
    let (eps, bs, its) = (list(&episode_ids), list(&belief_ids), list(&items));
    let vectors = tx.execute(
        &format!("DELETE FROM memory_vectors WHERE item {IN1}"),
        [&its],
    )?;
    tx.execute(
        &format!("DELETE FROM memory_search WHERE item {IN1}"),
        [&its],
    )?;
    tx.execute(&format!("DELETE FROM memory_uses WHERE item {IN1}"), [&its])?;
    tx.execute(
        "DELETE FROM memory_links WHERE belief IN (SELECT value FROM json_each(?1))
         OR episode IN (SELECT value FROM json_each(?2))",
        [&bs, &eps],
    )?;
    for table in [
        "memory_outcomes",
        "memory_steps",
        "memory_changes",
        "memory_citations",
    ] {
        tx.execute(&format!("DELETE FROM {table} WHERE belief {IN1}"), [&bs])?;
    }
    let beliefs = tx.execute("DELETE FROM memory_claims WHERE about = ?1", [who])?;
    tx.execute(
        &format!("DELETE FROM memory_lines WHERE episode {IN1}"),
        [&eps],
    )?;
    tx.execute(
        &format!("DELETE FROM memory_people WHERE episode {IN1}"),
        [&eps],
    )?;
    let episodes = tx.execute(
        &format!("DELETE FROM memory_episodes WHERE id {IN1}"),
        [&eps],
    )?;
    let cards = tx.execute("DELETE FROM memory_cards WHERE entity = ?1", [who])?;
    let goals = tx.execute("DELETE FROM memory_goals WHERE entity = ?1", [who])?;
    tx.execute("DELETE FROM memory_proposals WHERE entity = ?1", [who])?;
    tx.execute("DELETE FROM memory_flags WHERE entity = ?1", [who])?;
    // Your edits of your card's lines about them. A snapshot from before the table has
    // none.
    let voice: bool = tx.query_row(
        "SELECT count(*) = 1 FROM sqlite_schema WHERE name = ?1",
        [VOICE_EDITS],
        |r| r.get(0),
    )?;
    if voice {
        tx.execute("DELETE FROM memory_voice_edits WHERE reader = ?1", [who])?;
    }
    // Merge the index, so no old segment keeps the text.
    tx.execute(
        "INSERT INTO memory_search (memory_search) VALUES ('optimize')",
        [],
    )?;
    Ok(Erased {
        episodes,
        beliefs,
        cards,
        vectors,
        goals,
        ..Erased::default()
    })
}

/// Erase the library's rows about a person in a snapshot file, opened with the folder's
/// key when it is encrypted (package 6.3). True when it held any.
fn erase_snapshot(
    mut conn: Connection,
    who: &str,
) -> std::result::Result<bool, store::rusqlite::Error> {
    let have: bool = conn.query_row(
        "SELECT count(*) = 1 FROM sqlite_schema WHERE name = ?1",
        [LAST],
        |r| r.get(0),
    )?;
    if !have {
        return Ok(false);
    }
    let tx = conn.transaction()?;
    let done = erase_rows(&tx, who)?;
    tx.commit()?;
    Ok(done != Erased::default())
}

impl Memory<'_> {
    /// Forget a person: everything held about them, here and in every snapshot.
    pub fn erase(&self, who: &EntityId) -> Result<Erased> {
        let w = self.lock();
        let _g = w.hold();
        let _held = self.db.hold_snapshots();
        let store = self.db.erase(&Target::Entity(who.clone()))?;
        let mut snapshots = 0;
        for path in self.db.snapshots()? {
            let conn = self.db.open_copy(&path)?;
            let held = erase_snapshot(conn, who.as_str())
                .map_err(|e| MemoryError::Store(format!("{}: {e}", path.display())))?;
            snapshots += usize::from(held);
        }
        let done = self.db.write_sql(|tx| erase_rows(tx, who.as_str()))?;
        Ok(Erased {
            snapshots,
            store,
            ..done
        })
    }
}
