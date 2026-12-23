//! What the agent's list of decisions holds back (issue 263). `list_situations` reads
//! Today with `door=terminal`, and what it gets can reach a hosted model. A decision, a
//! check-in or something that comes about someone kept on this machine, or raised by a
//! record that is, is counted and left on the page, as `items` does it. The page itself
//! shows everything.
use super::*;
use crate::intake_routes::access::Kept;
use advisor::delivery::checkins::CheckIn;
use advisor::situations::Situation;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::{Event, EventId};
use std::collections::HashMap;

pub(super) struct Held {
    kept: Kept,
    records: HashMap<String, Event>,
}

impl Held {
    pub(super) fn read(s: &Shared, w: &World) -> Result<Held> {
        let kept = Kept::stored(s, w.schema.clone())?;
        let log = s.db().read(
            LogId::Observed,
            &Cut {
                recorded_at: s.now(),
            },
        )?;
        let records = log
            .rows
            .into_iter()
            .filter_map(|r| match r {
                Row::Event(e) if !e.erased => Some((e.id.to_string(), e)),
                _ => None,
            })
            .collect();
        Ok(Held { kept, records })
    }

    /// Whether a decision stays here: by whom it is about, whom its choices ask, the
    /// record that raised it, or `closed`, the person who holds its result back.
    pub(super) fn situation(&self, sit: &Situation, closed: Option<&EntityId>) -> bool {
        let asked = sit.choices.iter().map(|c| c.subject(&sit.subject));
        let people = asked.chain([&sit.subject]).chain(closed);
        self.here(people.map(EntityId::as_str), &sit.raised_by)
    }

    /// Whether a check-in stays here. It can quote the decision it is about, what is open
    /// with each person in a meeting, or the week's forecasts.
    pub(super) fn check_in(&self, c: &CheckIn, all: &[Situation]) -> bool {
        let meeting = c.meeting.as_ref();
        let people = meeting.map_or(&[][..], |m| &m.people);
        let raise = meeting.map_or(&[][..], |m| &m.to_raise);
        let raise = raise.iter().chain(people.iter().flat_map(|p| &p.to_raise));
        let mut about = c.situation.iter().chain(raise.map(|r| &r.situation));
        if about.any(|id| {
            let sit = all.iter().find(|s| s.id == *id);
            sit.is_none_or(|s| self.situation(s, None))
        }) {
            return true;
        }
        let series = meeting.and_then(|m| m.series.as_ref());
        let entities = c.subject.iter().chain(series);
        let entities = entities.chain(people.iter().map(|p| &p.entity));
        let review = c.review.iter();
        let review = review.flat_map(|r| r.forecast.iter().chain(&r.happened));
        let entities = entities
            .map(EntityId::as_str)
            .chain(review.map(|l| l.subject.as_str()));
        let records = c.raised_by.iter().chain(meeting.map(|m| &m.event));
        self.here(entities, records)
    }

    /// Whether something that comes stays here: by the people in it, or by its record.
    pub(super) fn coming(&self, c: &coming::Coming) -> bool {
        self.here(c.with.iter().map(EntityId::as_str), &c.record)
    }

    /// The shared rule. A record the log no longer holds stays here: what it came by
    /// cannot be told.
    fn here<'a>(
        &self,
        entities: impl IntoIterator<Item = &'a str>,
        records: impl IntoIterator<Item = &'a EventId>,
    ) -> bool {
        let records: Option<Vec<&Event>> = records
            .into_iter()
            .map(|id| self.records.get(id.as_str()))
            .collect();
        records.is_none_or(|records| self.kept.here(entities, &records))
    }
}
