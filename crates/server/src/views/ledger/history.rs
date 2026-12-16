//! One read of the ledger for a sequence of page requests. Keep the cut and
//! whole-history aggregates separate from formatting the visible forecasts.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use kernel::ledger::Resolved;
use kernel::nouns::{Span, Time, Value};
use kernel::questions::Distribution;
use scoring::ledger::{Ledger, Summary, is_live};
use stats::conformal::{self, Adaptive};
use store::Db;

use super::{PERIOD_DAYS, Reliability, reliability};

pub(super) struct History {
    pub ledger: Ledger,
    /// Positions in the store's append order, oldest first. New forecasts can
    /// only extend this list, even when they have the same commit time.
    pub live: Vec<usize>,
    pub shown: Vec<bool>,
    pub summary: Summary,
    pub reliability: Reliability,
}

impl History {
    pub fn read(db: &Db, now: Time) -> Result<Self, String> {
        let ledger = Ledger::read(db, now).map_err(|e| e.0)?;
        let live = live(&ledger);
        Ok(Self {
            shown: visibility(&ledger, &live),
            summary: ledger.summary(now, PERIOD_DAYS),
            reliability: reliability(&ledger, &live),
            ledger,
            live,
        })
    }
}

/// Where each live forecast is in the append order, oldest commit first. A forecast of
/// a choice taken back is not shown.
pub(super) fn live(ledger: &Ledger) -> Vec<usize> {
    let mut live: Vec<_> = ledger
        .forecasts()
        .iter()
        .enumerate()
        .filter_map(|(i, f)| (is_live(f) && !ledger.taken_back(&f.id)).then_some(i))
        .collect();
    // Stable sort preserves append order for ties, as in Ledger::rows.
    live.sort_by_key(|&i| ledger.forecasts()[i].committed_at);
    live
}

/// A cache belongs to a single server's routes. The database mutex protects
/// individual reads. Check both local writes (including erasure) and writes by
/// other connections before reusing anything. Names and citations are read fresh.
#[derive(Clone, Default)]
pub(crate) struct Cache(Arc<Mutex<Option<Cached>>>);

struct Cached {
    revision: (u64, i64),
    cut: Time,
    expires: Time,
    history: Arc<History>,
}

impl Cache {
    pub(super) fn read(&self, db: &Db, now: Time) -> Result<Arc<History>, String> {
        let mut slot = self.0.lock().map_err(|_| "ledger cache is unavailable")?;
        let revision = db
            .read_sql(|c| {
                c.query_row("PRAGMA data_version", [], |r| {
                    Ok((c.total_changes(), r.get(0)?))
                })
            })
            .map_err(|e| e.0)?;
        if let Some(c) = &*slot
            && c.revision == revision
            && c.cut <= now
            && now < c.expires
        {
            return Ok(c.history.clone());
        }
        // Release the previous snapshot before allocating its replacement.
        *slot = None;
        let history = Arc::new(History::read(db, now)?);
        // A time cut can move across a future row or the left edge of the
        // score window even without a write (for example on a replay clock).
        let next: Option<i64> = db
            .read_sql(|c| {
                c.query_row(
                    "SELECT min(t) FROM (
                     SELECT min(committed_at) t FROM forecasts WHERE committed_at > ?1
                     UNION ALL SELECT min(recorded_at) FROM resolutions WHERE recorded_at > ?1
                     UNION ALL SELECT min(recorded_at) FROM corrections WHERE recorded_at > ?1
                     UNION ALL SELECT min(recorded_at) FROM scores WHERE recorded_at > ?1)",
                    [now.0],
                    |r| r.get(0),
                )
            })
            .map_err(|e| e.0)?;
        let expires = history
            .live
            .iter()
            .filter_map(|&i| {
                let ledger = &history.ledger;
                let current = ledger.current(&ledger.forecasts()[i].id)?;
                let at = ledger.score_of(&current.id)?.recorded_at;
                Some(at.plus(Span(PERIOD_DAYS * 86_400)))
            })
            .filter(|&t| t > now)
            .min()
            .unwrap_or(Time::LATEST)
            .min(next.map(Time).unwrap_or(Time::LATEST));
        *slot = Some(Cached {
            revision,
            cut: now,
            expires,
            history: history.clone(),
        });
        Ok(history)
    }
}

/// The same display decision as scoring::calibrate::display at each commit.
/// Between corrections the successive score histories are prefixes of one
/// sequence. Adaptive already returns the threshold for every prefix, so run
/// it once per set-up and interval, not once per forecast.
fn visibility(ledger: &Ledger, live: &[usize]) -> Vec<bool> {
    let forecasts = ledger.forecasts();
    let mut shown = vec![false; forecasts.len()];
    let mut setups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &i in live {
        let f = &forecasts[i];
        if matches!(f.distribution, Distribution::Outcomes(_)) {
            setups.entry(f.frame.setup.digest()).or_default().push(i);
        }
    }
    for indices in setups.values() {
        let mut cuts = BTreeSet::new();
        for &i in indices {
            for s in ledger.settlements(&forecasts[i].id).iter().skip(1) {
                // A correction at t first affects forecasts committed *after* t.
                cuts.insert(
                    indices.partition_point(|&j| forecasts[j].committed_at <= s.recorded_at),
                );
            }
        }
        cuts.insert(indices.len());
        let mut start = 0;
        for end in cuts {
            if end <= start {
                continue;
            }
            let cut = forecasts[indices[end - 1]].committed_at;
            let mut past = Vec::new();
            for &i in &indices[..end] {
                let f = &forecasts[i];
                let Some(row) = ledger.current_before(&f.id, cut) else {
                    continue;
                };
                if let (Distribution::Outcomes(p), Resolved::Value(Value::Text(value))) =
                    (&f.distribution, &row.found)
                {
                    past.push((row.recorded_at, i, conformal::score(p, value)));
                }
            }
            past.sort_unstable_by_key(|&(at, i, _)| (at, i));
            let scores: Vec<_> = past.iter().map(|&(_, _, s)| s).collect();
            let coverage = Adaptive::default().run(&scores);
            for &i in &indices[start..end] {
                let f = &forecasts[i];
                let n = past.partition_point(|&(at, ..)| at < f.committed_at);
                let threshold = coverage
                    .steps
                    .get(n)
                    .map_or(coverage.display_threshold, |step| step.threshold);
                if let Distribution::Outcomes(p) = &f.distribution {
                    shown[i] = p.values().any(|&v| v > threshold);
                }
            }
            start = end;
        }
    }
    shown
}
