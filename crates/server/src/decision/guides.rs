//! #193. Where each point of a guide stands, what it is tied to, and the decisions that
//! used it. World lists the points by source and chapter, and the map draws the same ones.
use super::*;
use crate::views::ledger;
use intake::methods::{Compiled, Origin, State, Statement};
use kernel::nouns::ForecastId;
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Default, Serialize)]
struct Counts {
    drafts: usize,
    accepted: usize,
    notes: usize,
    rejected: usize,
    /// Accepted, then taken out of use: it harmed more than it helped, or you retired it
    /// over a point it disagrees with.
    retired: usize,
    /// Accepted, and ticked as used in a decision.
    used: usize,
}

impl Counts {
    fn add(&mut self, point: &Statement, used: bool) {
        *match point.state {
            State::Draft => &mut self.drafts,
            State::InUse => &mut self.accepted,
            State::Note => &mut self.notes,
            State::Rejected => &mut self.rejected,
            State::Retired => &mut self.retired,
        } += 1;
        self.used += usize::from(used && point.state == State::InUse);
    }
}

#[derive(Serialize)]
struct Chapter<'a> {
    chapter: Option<&'a str>,
    counts: Counts,
    /// In the order of the text. A rejected point only counts.
    points: Vec<&'a str>,
}

#[derive(Serialize)]
pub(super) struct Guide<'a> {
    name: &'a str,
    origin: Origin,
    counts: Counts,
    chapters: Vec<Chapter<'a>>,
}

/// A text and a recollection of it are two sources, even under one name.
pub(super) fn guides<'a>(points: &'a [Statement], used: &Used) -> Vec<Guide<'a>> {
    let mut guides: Vec<Guide> = vec![];
    for point in points {
        let at = guides
            .iter()
            .position(|g| g.name == point.name && g.origin == point.origin);
        let at = at.unwrap_or_else(|| {
            guides.push(Guide {
                name: &point.name,
                origin: point.origin,
                counts: Counts::default(),
                chapters: vec![],
            });
            guides.len() - 1
        });
        let guide = &mut guides[at];
        let title = point.chapter.as_deref();
        let at = guide.chapters.iter().position(|c| c.chapter == title);
        let at = at.unwrap_or_else(|| {
            guide.chapters.push(Chapter {
                chapter: title,
                counts: Counts::default(),
                points: vec![],
            });
            guide.chapters.len() - 1
        });
        let chapter = &mut guide.chapters[at];
        let used = used.contains_key(&point.id);
        guide.counts.add(point, used);
        chapter.counts.add(point, used);
        if point.state != State::Rejected {
            chapter.points.push(&point.id);
        }
    }
    guides
}

/// What a point in use is tied to: where you chose that it applies, or the template you
/// linked it to. An earlier claim with no tie still applies to every decision.
pub(super) fn target(point: &Statement) -> Option<Value> {
    if point.state != State::InUse {
        return None;
    }
    if let Some(tie) = &point.tie {
        return Some(json!(tie));
    }
    match point.compiled.as_ref()? {
        Compiled::Claim(_) => None,
        Compiled::Move(c) => Some(json!({"type":"choice","id":c.choice})),
        Compiled::Cue(t) => Some(json!({"type":"trigger","id":t.trigger})),
        Compiled::Measure(q) => Some(json!({"type":"question","id":q.question})),
    }
}

/// The decisions that used a point, newest first, by the point's id.
pub(super) type Used = BTreeMap<String, Vec<Value>>;

/// Each decision has the Ledger row of every forecast that can credit the point. A choice
/// that was not forecast has none.
pub(super) fn used(s: &Shared, points: &[Statement]) -> Result<Used> {
    let ids: BTreeSet<&ForecastId> = points.iter().flat_map(|p| &p.forecasts).collect();
    if ids.is_empty() && points.iter().all(|p| p.decisions.is_empty()) {
        return Ok(Used::new());
    }
    let w = world(s)?;
    let now = s.now();
    let ledger = Ledger::read(s.db(), now)?;
    let rows = ledger::placed(s.db(), &ledger, &ids, &w, now).map_err(|e| anyhow!(e))?;
    let mut taken = advisor(s, &w)?.situations()?;
    taken.sort_by_key(|sit| Reverse(sit.taken.as_ref().map(|t| t.at)));
    let mut used = Used::new();
    for sit in &taken {
        let Some(choice) = &sit.taken else { continue };
        let about = sit
            .choices
            .iter()
            .find(|c| Some(&c.choice) == choice.choice.as_ref())
            .map(|c| c.words());
        for point in points {
            let credited: Vec<_> = sit
                .committed
                .iter()
                .filter(|id| point.forecasts.contains(*id))
                .collect();
            if credited.is_empty() && !point.decisions.contains(&sit.id) {
                continue;
            }
            let results: Vec<_> = credited
                .into_iter()
                .filter_map(|id| rows.get(id.as_str()))
                .collect();
            used.entry(point.id.clone()).or_default().push(json!({
                "id":sit.id, "text":sit.text, "at":choice.at, "choice":about, "results":results
            }));
        }
    }
    Ok(used)
}
