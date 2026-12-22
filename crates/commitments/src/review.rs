//! The daily pass over live items (Builds 3, 5 and 6; `[ActionItem]` "every item
//! ends"). An item in "maybe" leaves after 14 days. An open item with a date that no
//! record has closed ends after its date plus 3 days of grace: broken once the source
//! where it would show was read past that and every later record was read. It waits for
//! that at most 3 days more, then ends unobserved; so does an item nothing could read.
//! An item with no date ends unobserved at its review date, 14 days after it was made or
//! 7 for an ask in a chat, and is never counted in a kept rate.

use kernel::nouns::Time;
use serde::Serialize;

use crate::item::{self, Item, Mark, ShowsAs, State};
use crate::read::Reader;
use crate::{Commitments, GRACE, MAYBE_FOR, Result, records};

/// What a pass of review did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Reviewed {
    pub read: crate::read::Read,
    pub expired: usize,
    pub broken: usize,
    pub unobserved: usize,
}

impl Commitments<'_> {
    /// Read what can be read, then end every live item whose time is up. `reader` is the
    /// judge with this package's rubric, or none when there is no judge to read with.
    pub fn review(&self, reader: Option<Reader<'_>>, now: Time) -> Result<Reviewed> {
        let mut done = Reviewed {
            read: self.read(reader, now)?,
            ..Reviewed::default()
        };
        let live = self
            .db
            .read_sql(|c| item::query(c, "i.state IN ('maybe', 'open')", &[]))?;
        for item in live {
            let ended = match item.state {
                State::Maybe if now >= item.listed_at.plus(MAYBE_FOR) => {
                    Some((State::Expired, item.listed_at.plus(MAYBE_FOR)))
                }
                State::Open if !self.wording.no_end => match item.end() {
                    Some(end) if now > end => match self.outcome(&item, end, reader)? {
                        Some(state) => Some((state, end)),
                        None if now > end.plus(GRACE) => Some((State::Unobserved, end)),
                        None => None,
                    },
                    _ => None,
                },
                _ => None,
            };
            let Some((state, at)) = ended else {
                continue;
            };
            match state {
                State::Expired => done.expired += 1,
                State::Broken => done.broken += 1,
                _ => done.unobserved += 1,
            }
            self.db.write_sql(|tx| {
                item::end(tx, &item.id, state, None, at)?;
                item::put_mark(
                    tx,
                    &item.id,
                    &Mark::new(state.name(), at, None, "clock"),
                    now,
                )
            })?;
        }
        Ok(done)
    }

    /// How an open item ends when no record closed it by `end`, or None while it waits.
    /// Broken only if it had a date, something could read what its records hold (the
    /// rule, or the judge with a rubric), its source was read past `end`, and every
    /// later record was read. With no date, or nothing to read with, unobserved: no one
    /// guesses. So is an ask whose date was read from its text: you promised nothing.
    fn outcome(&self, item: &Item, end: Time, reader: Option<Reader<'_>>) -> Result<Option<State>> {
        let readable = item.shows_as == ShowsAs::Reply || reader.is_some();
        if item.due.is_none() || item.due_from_text || !readable {
            return Ok(Some(State::Unobserved));
        }
        let read_past = records::watermark(self.db, &item.source)?.is_some_and(|w| w >= end);
        Ok((read_past && self.all_read(item, end)?).then_some(State::Broken))
    }
}
