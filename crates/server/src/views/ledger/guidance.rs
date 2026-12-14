//! Reply guidance for the live Forecasts panel. The browser gets only these
//! states, never handles, message text, scope rules or pack loader errors.

use std::collections::BTreeSet;

use kernel::nouns::{EntityId, Time};
use scoring::observe::{Handles, MESSAGE, REPLY};
use serde::Serialize;
use sources::files::envelope::Recipients;
use store::Db;

use super::History;
use crate::wire;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Guidance {
    Empty { messages: Messages, setup: Setup },
    Historical,
    AwaitingReply,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Messages {
    None,
    Unrecognized,
    Sent,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    NoPack,
    NoRecipient,
    Available,
    Unknown,
}

pub(super) fn for_page(
    db: &Db,
    now: Time,
    history: &History,
    groups: &[usize],
) -> Result<Option<Guidance>, String> {
    let ledger = &history.ledger;
    if !history.live.is_empty() {
        let waiting = groups.iter().any(|&i| {
            let f = &ledger.forecasts()[i];
            f.question.observer.as_deref() == Some(REPLY) && ledger.current(&f.id).is_none()
        });
        return Ok(waiting.then_some(Guidance::AwaitingReply));
    }
    // Only backtests are excluded from history.live. Dates alone cannot tell
    // whether an import actually opened a historical forecast.
    if !ledger.forecasts().is_empty() {
        return Ok(Some(Guidance::Historical));
    }
    empty(db, now).map(Some)
}

fn empty(db: &Db, now: Time) -> Result<Guidance, String> {
    // Use the same loaded rules, kinds and handle ownership as the sync, so an
    // archived pack counts as none. They describe today's setup, which may have
    // changed since import.
    let found = wire::Loop::read(db).ok();
    let mut setup = Setup::Unknown;
    let mut targets = BTreeSet::new();
    let mut handles = Handles::default();
    if let Some(wire::Loop { world, rules, .. }) = &found {
        let kinds: BTreeSet<_> = rules
            .iter()
            .filter(|r| r.on.as_str() == MESSAGE)
            .map(|r| &world.schema.questions[&r.opens].about)
            .collect();
        if kinds.is_empty() {
            setup = Setup::NoPack;
        } else {
            setup = Setup::Available;
            handles = Handles::of_world(world);
            targets.extend(
                world
                    .entities
                    .values()
                    .filter(|e| kinds.contains(&e.kind))
                    .map(|e| &e.id),
            );
        }
    }

    // Mail and chat share the message envelope. Never guess the channel
    // from a source name. Only inspect current, retained observed records.
    db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT json_type(m.fields, '$.is_from_self') IS 'true',
                    CAST(json_extract(m.fields, '$.recipients') AS TEXT), m.entities
             FROM observed m
             WHERE m.type = ?1 AND m.recorded_at <= ?2 AND m.erased = 0 AND m.deleted = 0
               AND NOT EXISTS (SELECT 1 FROM observed v
                               WHERE v.supersedes = m.id AND v.recorded_at <= ?2)",
        )?;
        let mut rows = q.query((MESSAGE, now.0))?;
        let mut messages = Messages::None;
        let mut incomplete = false;
        while let Some(row) = rows.next()? {
            if messages == Messages::None {
                messages = Messages::Unrecognized;
            }
            if !row.get::<_, bool>(0)? {
                continue;
            }
            messages = Messages::Sent;
            if setup != Setup::Available {
                break;
            }
            let entities: Vec<EntityId> =
                serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or_default();
            let recipients = row
                .get::<_, Option<String>>(1)?
                .and_then(|raw| serde_json::from_str::<Recipients>(&raw).ok())
                .unwrap_or_default();
            let mut addresses = recipients
                .to
                .iter()
                .chain(&recipients.cc)
                .filter(|a| !a.trim().is_empty())
                .peekable();
            if entities.is_empty() && addresses.peek().is_none() {
                incomplete = true;
                continue;
            }
            if entities.iter().any(|id| targets.contains(id))
                || addresses
                    .filter_map(|a| handles.owner(a))
                    .any(|id| targets.contains(id))
            {
                return Ok(Guidance::Empty { messages, setup });
            }
        }
        if messages == Messages::Sent && setup == Setup::Available {
            setup = if incomplete {
                Setup::Unknown
            } else {
                Setup::NoRecipient
            };
        }
        Ok(Guidance::Empty { messages, setup })
    })
    .map_err(|e| e.0)
}
