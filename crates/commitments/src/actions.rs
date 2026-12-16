//! Your actions on items (Builds 3 and 8): confirm, dismiss, and correct the owner or
//! the date. Each is stored as an observed event from the source "you, in the app"
//! (design §08 "Dismissals and answers"), and the item follows from it. An action
//! already in the log and not yet on its item is applied when actions are next read, so
//! the items can be rebuilt from the log.

use std::collections::BTreeMap;

use kernel::api::{LogId, Row, Store};
use kernel::ledger::digest;
use kernel::nouns::{Event, EventId, EventType, Time, Value};
use scoring::observe::handle;
use store::rusqlite::{self, Connection, OptionalExtension, params};

use crate::extract::{People, parse_due};
use crate::item::{self, Item, Mark, Party, State};
use crate::{APP_SOURCE, Commitments, CommitmentsError, Result, kept};

pub const CONFIRMED: &str = "commitments/confirmed";
pub const DISMISSED: &str = "commitments/dismissed";
pub const CORRECTED: &str = "commitments/corrected";

/// A correction: who owes it, or when it is due.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Correction {
    /// "you", or the person's handle or name.
    pub owner: Option<String>,
    /// YYYY-MM-DD.
    pub due: Option<String>,
}

fn text(e: &Event, field: &str) -> Option<String> {
    e.fields
        .get(field)
        .and_then(Value::as_text)
        .map(str::to_owned)
}

fn owner_of(said: &str, people: &dyn People) -> Party {
    let h = handle(said);
    if h == "you" || h == "me" {
        return Party::You;
    }
    Party::Person {
        entity: people.entity(&h),
        handle: h,
    }
}

impl Commitments<'_> {
    /// Confirm an item in "maybe": it is open. An item whose owner has no name needs
    /// one: `owner` names them.
    pub fn confirm(
        &self,
        id: &str,
        owner: Option<&str>,
        people: &dyn People,
        now: Time,
    ) -> Result<Item> {
        let item = self.live(id)?;
        if item.state != State::Maybe {
            return Err(CommitmentsError::Refused(format!(
                "{id} is not in \"maybe\"; it is {}",
                item.state.name()
            )));
        }
        let named = owner.map(|o| owner_of(o, people));
        if named.as_ref().unwrap_or(&item.owner).is_unnamed() {
            return Err(CommitmentsError::Refused(format!(
                "{id} has an unnamed owner: say who it is to confirm it"
            )));
        }
        let mut fields = BTreeMap::new();
        if let Some(o) = owner {
            fields.insert("owner".into(), Value::Text(o.into()));
        }
        self.act(CONFIRMED, id, fields, people, now)
    }

    /// Dismiss an item: it was not a promise.
    pub fn dismiss(&self, id: &str, people: &dyn People, now: Time) -> Result<Item> {
        self.live(id)?;
        self.act(DISMISSED, id, BTreeMap::new(), people, now)
    }

    /// Correct an item's owner or date.
    pub fn correct(
        &self,
        id: &str,
        correction: &Correction,
        people: &dyn People,
        now: Time,
    ) -> Result<Item> {
        self.live(id)?;
        let mut fields = BTreeMap::new();
        if let Some(o) = &correction.owner {
            if handle(o).is_empty() {
                return Err(CommitmentsError::Refused("an owner needs a name".into()));
            }
            fields.insert("owner".into(), Value::Text(o.clone()));
        }
        if let Some(d) = &correction.due {
            if parse_due(d).is_none() {
                return Err(CommitmentsError::Refused(format!(
                    "`{d}` is not a date written as YYYY-MM-DD"
                )));
            }
            fields.insert("due".into(), Value::Text(d.clone()));
        }
        if fields.is_empty() {
            return Err(CommitmentsError::Refused(
                "a correction names an owner, a date, or both".into(),
            ));
        }
        self.act(CORRECTED, id, fields, people, now)
    }

    fn live(&self, id: &str) -> Result<Item> {
        let found = self.db.read_sql(|c| item::one(c, id))?;
        match found {
            Some(i) if i.state.live() => Ok(i),
            Some(i) => Err(CommitmentsError::Refused(format!(
                "{id} has ended: it is {}",
                i.state.name()
            ))),
            None => Err(CommitmentsError::NotFound(id.to_owned())),
        }
    }

    /// Store an action as an observed event from "you, in the app", then apply it.
    fn act(
        &self,
        kind: &str,
        id: &str,
        mut fields: BTreeMap<String, Value>,
        people: &dyn People,
        now: Time,
    ) -> Result<Item> {
        fields.insert("source".into(), Value::Text(APP_SOURCE.into()));
        fields.insert("item".into(), Value::Text(id.into()));
        let mut event = Event {
            id: EventId::new(""),
            kind: EventType::new(kind),
            at: now,
            recorded_at: now,
            entities: Vec::new(),
            fields,
            content_key: None,
            supersedes: None,
            deleted: false,
            erased: false,
        };
        event.id = EventId::new(format!("app-{}", &digest(&event)[..20]));
        // The observed log never goes back in time: an action is recorded no earlier
        // than the last thing stored.
        let mut tries = 0;
        loop {
            let last: i64 = self.db.read_sql(|c| {
                c.query_row(
                    "SELECT max(coalesce((SELECT max(recorded_at) FROM observed), 0),
                                coalesce((SELECT max(recorded_at) FROM cursors), 0))",
                    [],
                    |r| r.get(0),
                )
            })?;
            let at = Time(now.0.max(last));
            event.recorded_at = at;
            match self
                .db
                .append(LogId::Observed, at, &[Row::Event(event.clone())], None)
            {
                Ok(_) => break,
                Err(_) if tries < 2 => tries += 1,
                Err(e) => return Err(e.into()),
            }
        }
        self.db
            .write_sql(|tx| apply_action(tx, &event, people, now))?;
        self.db
            .read_sql(|c| item::one(c, id))?
            .ok_or_else(|| CommitmentsError::NotFound(id.to_owned()))
    }

    /// Apply every action in the observed log not yet applied to its item.
    pub fn catch_up(&self, people: &dyn People, now: Time) -> Result<usize> {
        let pending: Vec<(String, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT o.id, o.fields FROM observed o
                 WHERE o.type IN (?1, ?2, ?3)
                   AND NOT EXISTS (SELECT 1 FROM commitments_marks m WHERE m.record = o.id)
                 ORDER BY o.seq",
            )?;
            let rows = q.query_map([CONFIRMED, DISMISSED, CORRECTED], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            rows.collect()
        })?;
        let mut n = 0;
        for (id, _) in pending {
            let event: Option<Event> = self.db.read_sql(|c| {
                c.query_row(
                    "SELECT id, type, at, recorded_at, fields FROM observed WHERE id = ?1",
                    [&id],
                    |r| {
                        let fields: String = r.get(4)?;
                        Ok(Event {
                            id: EventId::new(r.get::<_, String>(0)?),
                            kind: EventType::new(r.get::<_, String>(1)?),
                            at: Time(r.get(2)?),
                            recorded_at: Time(r.get(3)?),
                            entities: Vec::new(),
                            fields: serde_json::from_str(&fields).unwrap_or_default(),
                            content_key: None,
                            supersedes: None,
                            deleted: false,
                            erased: false,
                        })
                    },
                )
                .optional()
            })?;
            if let Some(e) = event {
                self.db.write_sql(|tx| apply_action(tx, &e, people, now))?;
                n += 1;
            }
        }
        Ok(n)
    }
}

/// Make an item follow one of your actions. An action on an item that has since ended
/// changes nothing but is kept as a mark.
fn apply_action(
    tx: &Connection,
    e: &Event,
    people: &dyn People,
    now: Time,
) -> rusqlite::Result<()> {
    let Some(id) = text(e, "item") else {
        return Ok(());
    };
    let Some(found) = item::one(tx, &id)? else {
        return Ok(());
    };
    let owner = text(e, "owner").map(|o| owner_of(&o, people));
    let due = text(e, "due").and_then(|d| parse_due(&d));
    let live = found.state.live();
    let mark = Mark::new(
        e.kind.as_str().trim_start_matches("commitments/"),
        e.at,
        Some(&e.id),
        "you",
    )
    .with_due(due);
    item::put_mark(tx, &id, &mark, now)?;
    if !live {
        return Ok(());
    }
    if let Some(o) = &owner {
        let (k, v, ent) = o.columns();
        tx.execute(
            "UPDATE commitments_items SET owner_kind = ?2, owner = ?3, owner_entity = ?4
             WHERE id = ?1",
            params![id, k, v, ent],
        )?;
    }
    if let Some(d) = due {
        tx.execute(
            "UPDATE commitments_items SET due = ?2, review_at = NULL WHERE id = ?1",
            params![id, d.0],
        )?;
    }
    match e.kind.as_str() {
        CONFIRMED if found.state == State::Maybe => {
            tx.execute(
                "UPDATE commitments_items SET state = 'open', answered = 'confirmed'
                 WHERE id = ?1",
                [&id],
            )?;
        }
        DISMISSED => {
            tx.execute(
                "UPDATE commitments_items SET state = 'dismissed', answered = 'dismissed',
                     ended_at = ?2 WHERE id = ?1",
                params![id, e.at.0],
            )?;
        }
        _ => {}
    }
    // An open item with a date carries the owner's kept-by-date forecast, unless the date
    // was read from an ask's text.
    let Some(now_item) = item::one(tx, &id)? else {
        return Ok(());
    };
    if now_item.state == State::Open && now_item.due.is_some() && !now_item.due_from_text {
        let changed = owner.is_some() || due.is_some() || now_item.p_kept.is_none();
        if changed {
            let p = kept::probability(tx, &now_item.owner.key(), now)?;
            tx.execute(
                "UPDATE commitments_items SET p_kept = ?2 WHERE id = ?1",
                params![id, p],
            )?;
        }
    }
    Ok(())
}
