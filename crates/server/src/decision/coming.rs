//! What comes in the next days, for Today: what your calendar has, who is away, and the
//! weekly review, soonest first. Each is from a record or a setting. Nothing is worked out
//! about how much it matters: a decision that waits stands above it on the page.

use super::citation::standing;
use super::facts::{AHEAD, Fact};
use super::*;
use advisor::delivery::{clock, meetings};
use kernel::nouns::EventId;
use serde::Serialize;
use std::collections::BTreeMap;

/// One thing that comes.
#[derive(Serialize)]
pub(super) struct Coming {
    /// A time, or a day alone.
    from: String,
    /// The last of its days, when it has more than one.
    #[serde(skip_serializing_if = "Option::is_none")]
    until: Option<String>,
    /// What it is called. None when it is that somebody is away.
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    /// The people you know in it, or who is away.
    pub(super) with: Vec<EntityId>,
    /// The record that says so.
    #[serde(skip)]
    pub(super) record: Option<EventId>,
}

/// What comes until the end of the last of the next days. `away` is who is away in them,
/// and `review` when the weekly review runs.
pub(super) fn list(
    s: &Shared,
    w: &World,
    away: &BTreeMap<EntityId, Fact>,
    review: Option<Time>,
) -> Result<Vec<Coming>> {
    let now = s.now();
    let zone = crate::delivery::config(&s.settings()).zone;
    let last = clock::date(&zone, now.plus(AHEAD));
    let events = standing(s.db(), "o.type=?2", meetings::CALENDAR, now)?;
    // Each with its first day, and its time in it.
    let mut found: Vec<(String, Option<Time>, Coming)> = Vec::new();
    let day = |t: Time| clock::date(&zone, t).to_string();
    for m in meetings::ahead(s.db(), w, &events, &zone, now, last)? {
        let (from, until) = (m.days.0.to_string(), m.days.1.to_string());
        let coming = Coming {
            from: m.start.map_or_else(|| from.clone(), |t| t.to_string()),
            until: Some(until).filter(|until| *until != from),
            title: Some(m.title),
            with: m.people,
            record: Some(m.event),
        };
        found.push((from, m.start, coming));
    }
    for (person, fact) in away {
        if let Fact::Away {
            from,
            until,
            source,
            ..
        } = fact
        {
            let coming = Coming {
                from: from.clone(),
                until: Some(until.clone()).filter(|until| until != from),
                title: None,
                with: vec![person.clone()],
                record: source["record"].as_str().map(EventId::new),
            };
            found.push((from.clone(), None, coming));
        }
    }
    if let Some(at) = review.filter(|at| clock::date(&zone, *at) <= last) {
        let coming = Coming {
            from: at.to_string(),
            until: None,
            title: Some("Weekly review".into()),
            with: Vec::new(),
            record: None,
        };
        found.push((day(at), Some(at), coming));
    }
    found.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    Ok(found.into_iter().map(|(_, _, coming)| coming).collect())
}
