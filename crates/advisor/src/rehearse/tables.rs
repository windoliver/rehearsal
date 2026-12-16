//! Rehearsal's own tables (`rehearse_*`). They hold ids, times, frames, seeds, the cache
//! keys of persona replies and the activation each was sampled under, and the words you
//! wrote. A reply's words are not kept here: they stay in the gateway's cache under their
//! key, and are read from there only once the gate allows them.

use kernel::engine::Frame;
use kernel::nouns::{EntityId, Time};
use store::Db;
use store::rusqlite::{self, OptionalExtension, Row, params};

use super::{Channel, Draw, Error, Rehearsal, Turn};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS rehearse_rehearsals (
    id TEXT PRIMARY KEY,
    person TEXT NOT NULL,
    situation TEXT,
    choice TEXT,
    channel TEXT NOT NULL CHECK (channel IN ('message', 'email')),
    seed INTEGER NOT NULL,
    forked_from TEXT REFERENCES rehearse_rehearsals (id),
    forked_at INTEGER,
    made_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS rehearse_turns (
    rehearsal TEXT NOT NULL REFERENCES rehearse_rehearsals (id),
    n INTEGER NOT NULL CHECK (n >= 0),
    draft TEXT NOT NULL,
    channel TEXT NOT NULL CHECK (channel IN ('message', 'email')),
    at INTEGER NOT NULL,
    frame TEXT NOT NULL CHECK (json_valid(frame)),
    PRIMARY KEY (rehearsal, n)
) STRICT;

CREATE TABLE IF NOT EXISTS rehearse_draws (
    rehearsal TEXT NOT NULL,
    n INTEGER NOT NULL,
    draw INTEGER NOT NULL CHECK (draw >= 0),
    person TEXT NOT NULL,
    activation INTEGER NOT NULL,
    seeds TEXT NOT NULL CHECK (json_valid(seeds)),
    keys TEXT NOT NULL CHECK (json_valid(keys)),
    label TEXT NOT NULL CHECK (json_valid(label)),
    at INTEGER NOT NULL,
    PRIMARY KEY (rehearsal, n, draw),
    FOREIGN KEY (rehearsal, n) REFERENCES rehearse_turns (rehearsal, n)
) STRICT;

-- The ask a rehearsal answers (issue #270): an item's id, never its words.
CREATE TABLE IF NOT EXISTS rehearse_asks (
    rehearsal TEXT PRIMARY KEY REFERENCES rehearse_rehearsals (id),
    item TEXT NOT NULL
) STRICT;
";

pub(super) fn make(db: &Db) -> Result<(), Error> {
    let have: bool = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 4 FROM sqlite_schema WHERE type = 'table' AND name IN
             ('rehearse_rehearsals', 'rehearse_turns', 'rehearse_draws', 'rehearse_asks')",
            [],
            |r| r.get(0),
        )
    })?;
    if !have {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

fn bad_json(what: &str, e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::InvalidColumnType(
        0,
        format!("{what} does not read back: {e}"),
        rusqlite::types::Type::Text,
    )
}

fn channel(text: &str) -> rusqlite::Result<Channel> {
    Channel::parse(text).ok_or_else(|| {
        rusqlite::Error::InvalidColumnType(
            0,
            format!("channel {text}"),
            rusqlite::types::Type::Text,
        )
    })
}

fn rehearsal_row(r: &Row) -> rusqlite::Result<Rehearsal> {
    Ok(Rehearsal {
        id: r.get(0)?,
        person: EntityId::new(r.get::<_, String>(1)?),
        situation: r.get(2)?,
        choice: r
            .get::<_, Option<String>>(3)?
            .map(kernel::nouns::ChoiceTemplateId::new),
        channel: channel(&r.get::<_, String>(4)?)?,
        seed: r.get::<_, i64>(5)? as u64,
        forked_from: r.get(6)?,
        forked_at: r.get::<_, Option<i64>>(7)?.map(|n| n as u32),
        made_at: Time(r.get(8)?),
        ask: r.get(9)?,
    })
}

pub(super) fn insert(db: &Db, r: &Rehearsal) -> Result<(), Error> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO rehearse_rehearsals
                 (id, person, situation, choice, channel, seed, forked_from, forked_at, made_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                r.id,
                r.person.as_str(),
                r.situation,
                r.choice.as_ref().map(|c| c.as_str()),
                r.channel.name(),
                r.seed as i64,
                r.forked_from,
                r.forked_at.map(i64::from),
                r.made_at.0,
            ],
        )?;
        if let Some(item) = &r.ask {
            tx.execute(
                "INSERT INTO rehearse_asks (rehearsal, item) VALUES (?1, ?2)",
                params![r.id, item],
            )?;
        }
        Ok(())
    })?;
    Ok(())
}

pub(super) fn one(db: &Db, id: &str) -> Result<Option<Rehearsal>, Error> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT r.id, r.person, r.situation, r.choice, r.channel, r.seed, r.forked_from,
                    r.forked_at, r.made_at, a.item
             FROM rehearse_rehearsals r LEFT JOIN rehearse_asks a ON a.rehearsal = r.id
             WHERE r.id = ?1",
            [id],
            rehearsal_row,
        )
        .optional()
    })?)
}

pub(super) fn exists(db: &Db, id: &str) -> Result<bool, Error> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) > 0 FROM rehearse_rehearsals WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
    })?)
}

pub(super) fn turns(db: &Db, id: &str) -> Result<Vec<Turn>, Error> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT n, draft, channel, at, frame FROM rehearse_turns
             WHERE rehearsal = ?1 ORDER BY n",
        )?;
        let rows = q.query_map([id], |r| {
            let frame: String = r.get(4)?;
            Ok(Turn {
                n: r.get::<_, i64>(0)? as u32,
                draft: r.get(1)?,
                channel: channel(&r.get::<_, String>(2)?)?,
                at: Time(r.get(3)?),
                frame: serde_json::from_str::<Frame>(&frame).map_err(|e| bad_json("a frame", e))?,
            })
        })?;
        rows.collect()
    })?)
}

/// Add the next turn: its number is one past the last, decided inside the write.
pub(super) fn add_turn(
    db: &Db,
    id: &str,
    draft: &str,
    channel: Channel,
    at: Time,
    frame: impl FnOnce(u32) -> Frame,
) -> Result<Turn, Error> {
    Ok(db.write_sql(|tx| {
        let n: i64 = tx.query_row(
            "SELECT coalesce(max(n) + 1, 1) FROM rehearse_turns WHERE rehearsal = ?1",
            [id],
            |r| r.get(0),
        )?;
        let frame = frame(n as u32);
        let text = serde_json::to_string(&frame).expect("a frame serializes");
        tx.execute(
            "INSERT INTO rehearse_turns (rehearsal, n, draft, channel, at, frame)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, n, draft, channel.name(), at.0, text],
        )?;
        Ok(Turn {
            n: n as u32,
            draft: draft.to_owned(),
            channel,
            at,
            frame,
        })
    })?)
}

pub(super) fn draws(db: &Db, id: &str) -> Result<Vec<Draw>, Error> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT n, draw, person, activation, seeds, keys, label, at FROM rehearse_draws
             WHERE rehearsal = ?1 ORDER BY n, draw",
        )?;
        let rows = q.query_map([id], |r| {
            let seeds: String = r.get(4)?;
            let keys: String = r.get(5)?;
            let label: String = r.get(6)?;
            Ok(Draw {
                n: r.get::<_, i64>(0)? as u32,
                draw: r.get::<_, i64>(1)? as u32,
                person: EntityId::new(r.get::<_, String>(2)?),
                activation: r.get(3)?,
                seeds: serde_json::from_str(&seeds).map_err(|e| bad_json("seeds", e))?,
                keys: serde_json::from_str(&keys).map_err(|e| bad_json("keys", e))?,
                label: serde_json::from_str(&label).map_err(|e| bad_json("a label", e))?,
                at: Time(r.get(7)?),
            })
        })?;
        rows.collect()
    })?)
}

pub(super) fn insert_draw(db: &Db, id: &str, d: &Draw) -> Result<(), Error> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO rehearse_draws
                 (rehearsal, n, draw, person, activation, seeds, keys, label, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                d.n,
                d.draw,
                d.person.as_str(),
                d.activation,
                serde_json::to_string(&d.seeds).expect("seeds serialize"),
                serde_json::to_string(&d.keys).expect("keys serialize"),
                serde_json::to_string(&d.label).expect("a label serializes"),
                d.at.0,
            ],
        )
    })?;
    Ok(())
}

/// Copy a rehearsal's turns up to and including `last`, with every draw of each, into a
/// fork: the same drafts, frames, seeds and cache keys, under the activations they were
/// sampled under.
pub(super) fn copy_prefix(db: &Db, from: &str, to: &str, last: u32) -> Result<(), Error> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO rehearse_turns (rehearsal, n, draft, channel, at, frame)
             SELECT ?2, n, draft, channel, at, frame FROM rehearse_turns
             WHERE rehearsal = ?1 AND n <= ?3",
            params![from, to, last],
        )?;
        tx.execute(
            "INSERT INTO rehearse_draws
                 (rehearsal, n, draw, person, activation, seeds, keys, label, at)
             SELECT ?2, n, draw, person, activation, seeds, keys, label, at FROM rehearse_draws
             WHERE rehearsal = ?1 AND n <= ?3",
            params![from, to, last],
        )
    })?;
    Ok(())
}
