//! The ledger views (§07 "Ledger"; §09 Ledger): queries over forecasts, resolutions,
//! correction rows and scores.
//!
//! A forecast's current row is its latest resolution or correction. A correction
//! replaces the earlier row in every score: each view reads the score of the current row
//! only, and the earlier rows stay. A change of evidence alone inherits the score and its
//! original date. The live track record leaves out the backtest ledger.
//!
//! Every score is read in the kernel's current Brier convention: a row stored under the
//! first one is restated as it is read (`Score::restated`). The header pools Brier scores
//! only. A pinball loss is in its own question's unit, so it pools with nothing.

use std::collections::BTreeMap;

use kernel::api::{Cut, LogId, Row, Store, StoreError};
use kernel::ledger::{Forecast, Loss, Origin, Resolved, Rule, Score, SettledBy};
use kernel::nouns::{EntityId, EventId, ForecastId, QuestionTemplateId, Span, Time, Value};
use kernel::questions::{AnswerShape, Distribution, VoidReason};

use crate::calibrate;
use crate::select::{self, Tier};

/// The three baselines every score is reported beside (§08 "Baselines").
pub const GLOBAL_BASE_RATE: &str = "global_base_rate";
pub const PAST_FREQUENCY: &str = "past_frequency";
pub const LAST_OUTCOME: &str = "last_outcome";
pub const BASELINES: [&str; 3] = [GLOBAL_BASE_RATE, PAST_FREQUENCY, LAST_OUTCOME];

/// How many scored uses guidance needs before it is judged. Fewer are too few to judge.
pub const JUDGED_USES: usize = 10;

/// Whether guidance used in forecasts, a guide point or a playbook lesson, is retired.
/// Each use is how its forecast scored against the person's past frequency, oldest
/// first: `Less` helped, `Greater` harmed, `Equal` even. It is retired once, among some
/// ten uses in a row, harmed outnumber helped, and stays retired.
pub fn retired(uses: &[std::cmp::Ordering]) -> bool {
    uses.windows(JUDGED_USES)
        .any(|last| last.iter().map(|o| *o as i32).sum::<i32>() > 0)
}

/// A resolution or a correction row: what a forecast was found to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Settlement {
    pub id: String,
    pub forecast: ForecastId,
    /// For a correction: the row it replaces.
    pub replaces: Option<String>,
    pub found: Resolved,
    pub by: SettledBy,
    pub cites: Vec<EventId>,
    pub recorded_at: Time,
}

impl Settlement {
    /// A correction that keeps the answer revises only the supporting evidence.
    pub fn revises_evidence(&self, previous: &Settlement) -> bool {
        self.replaces.as_deref() == Some(previous.id.as_str()) && self.found == previous.found
    }
}

/// The ledger as of a cut.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    forecasts: Vec<Forecast>,
    settlements: BTreeMap<ForecastId, Vec<Settlement>>,
    /// Each score by the row it scores.
    scores: BTreeMap<String, Score>,
}

/// A forecast's place in the live track record or the backtest ledger.
pub fn is_live(f: &Forecast) -> bool {
    f.origin != Origin::Backtest
}

impl Ledger {
    /// The ledger rows stored by `cut`.
    pub fn read(store: &dyn Store, cut: Time) -> Result<Ledger, StoreError> {
        Ok(Ledger::from_rows(
            store.read(LogId::Ledger, &Cut { recorded_at: cut })?.rows,
        ))
    }

    pub fn from_rows(rows: Vec<Row>) -> Ledger {
        let mut ledger = Ledger::default();
        for row in rows {
            ledger.push(row);
        }
        ledger
    }

    /// The next row of the log.
    pub(crate) fn push(&mut self, row: Row) {
        match row {
            Row::Forecast(f) => self.forecasts.push(f),
            Row::Resolution(r) => self
                .settlements
                .entry(r.forecast.clone())
                .or_default()
                .push(Settlement {
                    id: r.id,
                    forecast: r.forecast,
                    replaces: None,
                    found: r.found,
                    by: r.by,
                    cites: r.cites,
                    recorded_at: r.recorded_at,
                }),
            Row::Correction(c) => {
                let rows = self.settlements.entry(c.forecast.clone()).or_default();
                let next = Settlement {
                    id: c.id,
                    forecast: c.forecast,
                    replaces: Some(c.replaces),
                    found: c.found,
                    by: c.by,
                    cites: c.cites,
                    recorded_at: c.recorded_at,
                };
                if let Some(previous) = rows.last()
                    && next.revises_evidence(previous)
                    && let Some(score) = self.scores.get(&previous.id)
                {
                    self.scores.insert(next.id.clone(), score.clone());
                }
                rows.push(next);
            }
            Row::Score(s) => {
                self.scores.insert(s.of.clone(), s.restated());
            }
            Row::Event(_) | Row::Belief(_) => {}
        }
    }

    /// Every forecast, in the order committed.
    pub fn forecasts(&self) -> &[Forecast] {
        &self.forecasts
    }

    /// A forecast's resolution and correction rows, in the order appended.
    pub fn settlements(&self, f: &ForecastId) -> &[Settlement] {
        self.settlements
            .get(f)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The row that stands now: the latest resolution or correction.
    pub fn current(&self, f: &ForecastId) -> Option<&Settlement> {
        self.settlements(f).last()
    }

    /// Void as not taken: the choice it was committed for was taken back (#268). It stays
    /// in the log, out of every view and every settle.
    pub fn taken_back(&self, f: &ForecastId) -> bool {
        self.current(f)
            .is_some_and(|s| s.found == Resolved::Void(VoidReason::NotTaken))
    }

    /// The row that stood just before `t`.
    pub fn current_before(&self, f: &ForecastId, t: Time) -> Option<&Settlement> {
        self.settlements(f).iter().rev().find(|s| s.recorded_at < t)
    }

    /// The score of one resolution or correction, in the current convention. For an
    /// evidence-only revision, `Score::of` still identifies the row that established the
    /// answer.
    pub fn score_of(&self, row: &str) -> Option<&Score> {
        self.scores.get(row)
    }

    /// A forecast is already held for this question: the same template and subject,
    /// opened by the same record, given as its id and the ids of the versions it replaces.
    /// A forecast committed before questions named their stimulus holds what it held
    /// then: every question of its template and subject opened in the same second.
    pub fn holds(
        &self,
        template: &QuestionTemplateId,
        subject: &EntityId,
        versions: &[EventId],
        opened: Time,
    ) -> bool {
        self.forecasts.iter().any(|f| {
            let q = &f.question;
            q.template == *template
                && q.subject == *subject
                && match &q.stimulus {
                    Some(s) => versions.contains(s),
                    None => q.opened == opened,
                }
        })
    }
}

// ---------------------------------------------------------------------------
// Views

/// What a forecast stands at.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Open,
    Value(Value),
    Void(VoidReason),
}

/// One forecast, as the Ledger lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct ForecastRow {
    pub id: ForecastId,
    pub template: QuestionTemplateId,
    pub subject: EntityId,
    pub origin: Origin,
    /// In the live track record; false for the backtest ledger.
    pub live: bool,
    pub committed_at: Time,
    pub opened: Time,
    pub due: Time,
    /// What was said: the distribution committed, which is the one displayed.
    pub said: Distribution,
    /// Over the display threshold when it was committed.
    pub shown: bool,
    pub status: Status,
    pub settled_by: Option<SettledBy>,
    pub cites: Vec<EventId>,
    /// Correction rows after the first resolution.
    pub corrections: usize,
    /// The score of the current row, and its three baselines on the same forecast.
    pub score: Option<Loss>,
    pub baselines: BTreeMap<String, Loss>,
    /// The lowest of the baselines, by name.
    pub best_baseline: Option<(String, Loss)>,
    /// The digest of the set-up key it is filed under.
    pub setup: String,
}

/// A correction row beside the row it replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct CorrectionRow {
    pub forecast: ForecastId,
    pub id: String,
    pub replaces: String,
    pub was: Resolved,
    pub now: Resolved,
    pub recorded_at: Time,
}

/// A forecast that stands void, with its reason.
#[derive(Clone, Debug, PartialEq)]
pub struct VoidRow {
    pub forecast: ForecastId,
    pub reason: VoidReason,
    /// The reason as the Ledger names it.
    pub named: String,
    pub recorded_at: Time,
}

/// One question template under one set-up: its live scores beside its three baselines.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRecord {
    pub setup: String,
    pub template: QuestionTemplateId,
    /// Live forecasts committed under it.
    pub forecasts: usize,
    /// Live forecasts whose current row is scored.
    pub scored: usize,
    /// Mean score of the scored forecasts that carry all three baselines, and the mean
    /// of each baseline over the same forecasts.
    pub compared: usize,
    pub score: Option<Loss>,
    pub baselines: BTreeMap<String, Loss>,
    /// Lower than every one of the three, on the same forecasts.
    pub beats_baselines: bool,
    pub calibration_error: Option<f64>,
    pub tier: Option<Tier>,
}

/// The Ledger's header.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub open: usize,
    pub next_due: Option<Time>,
    /// Live forecasts scored in the period, shadow and other, whatever their rule.
    pub scored: usize,
    pub shadow: usize,
    pub other: usize,
    /// The mean Brier score of the live forecasts with named outcomes scored in the
    /// period that carry all three baselines. Pinball losses are left out.
    pub score: Option<f64>,
    /// How many forecasts `score` and `best_baseline` are the means of.
    pub compared: usize,
    /// The best of the three baselines on the same forecasts.
    pub best_baseline: Option<(String, f64)>,
    /// The forecasts with two outcomes scored in the period: the probability said for the
    /// first outcome, and whether it happened. The calibration error is computed from
    /// these, and the reliability diagram plots them.
    pub said_happened: Vec<(f64, bool)>,
    pub calibration_error: Option<f64>,
}

/// A void reason as the Ledger names it (§08 "Void reasons").
pub fn void_named(reason: &VoidReason) -> String {
    match reason {
        VoidReason::NotTaken => "not taken".into(),
        VoidReason::NotObservable => "not observable".into(),
        VoidReason::Unanswered => "unanswered".into(),
        VoidReason::Erased => "erased".into(),
        VoidReason::Condition(event) => format!("question's own void condition ({event})"),
    }
}

/// A forecast's two-outcome question: its first outcome, and the probability said for it.
pub fn binary(f: &Forecast) -> Option<(&str, f64)> {
    match (&f.question.answer, &f.distribution) {
        (AnswerShape::Outcomes(names), Distribution::Outcomes(p)) if names.len() == 2 => {
            Some((names[0].as_str(), p.get(&names[0]).copied()?))
        }
        _ => None,
    }
}

/// The lowest of some named scores. A mixed group has no best score.
pub fn best(scores: &BTreeMap<String, Loss>) -> Option<(String, Loss)> {
    let mut values = scores.iter();
    let mut best = values.next()?;
    for other in values {
        if other.1.partial_cmp(best.1)?.is_lt() {
            best = other;
        }
    }
    Some((best.0.clone(), best.1.clone()))
}

/// Scores beside their three baselines, on the same forecasts.
struct Compared {
    count: usize,
    score: Option<Loss>,
    baselines: BTreeMap<String, Loss>,
}

fn compare<'s>(scores: impl IntoIterator<Item = &'s Score>) -> Compared {
    let all: Vec<&Score> = scores
        .into_iter()
        .filter(|s| BASELINES.iter().all(|b| s.baselines.contains_key(*b)))
        .collect();
    let baselines = BASELINES
        .iter()
        .filter_map(|b| {
            Some((
                b.to_string(),
                Loss::mean(all.iter().map(|s| &s.baselines[*b]))?,
            ))
        })
        .collect();
    Compared {
        count: all.len(),
        score: Loss::mean(all.iter().map(|s| &s.value)),
        baselines,
    }
}

/// The two-outcome forecasts among `settled`: the probability said for the first outcome,
/// and whether it happened.
fn said_happened<'f>(
    settled: impl IntoIterator<Item = (&'f Forecast, &'f Value)>,
) -> Vec<(f64, bool)> {
    settled
        .into_iter()
        .filter_map(|(f, v)| {
            let (first, p) = binary(f)?;
            Some((p, v.as_text() == Some(first)))
        })
        .collect()
}

/// The calibration error of two-outcome forecasts and what happened.
fn calibration_error(pairs: &[(f64, bool)]) -> Option<f64> {
    if pairs.is_empty() {
        return None;
    }
    let (p, y): (Vec<f64>, Vec<bool>) = pairs.iter().copied().unzip();
    stats::calibrate::calibration_error(&p, &y, 10).ok()
}

impl Ledger {
    /// The current row of a forecast with its value and score, if it has a value.
    pub(crate) fn valued(&self, f: &ForecastId) -> Option<(&Settlement, &Value, Option<&Score>)> {
        let s = self.current(f)?;
        match &s.found {
            Resolved::Value(v) => Some((s, v, self.score_of(&s.id))),
            Resolved::Void(_) => None,
        }
    }

    /// Every forecast, newest first.
    pub fn rows(&self) -> Vec<ForecastRow> {
        let mut rows: Vec<ForecastRow> = self
            .forecasts
            .iter()
            .map(|f| {
                let current = self.current(&f.id);
                let status = match current.map(|s| &s.found) {
                    None => Status::Open,
                    Some(Resolved::Value(v)) => Status::Value(v.clone()),
                    Some(Resolved::Void(r)) => Status::Void(r.clone()),
                };
                let score = current.and_then(|s| self.score_of(&s.id));
                let baselines = score.map(|s| s.baselines.clone()).unwrap_or_default();
                let setup = f.frame.setup.digest();
                ForecastRow {
                    id: f.id.clone(),
                    template: f.question.template.clone(),
                    subject: f.question.subject.clone(),
                    origin: f.origin,
                    live: is_live(f),
                    committed_at: f.committed_at,
                    opened: f.question.opened,
                    due: f.question.due,
                    said: f.distribution.clone(),
                    shown: calibrate::shows(
                        &calibrate::display(self, &setup, f.committed_at),
                        &f.distribution,
                    ),
                    status,
                    settled_by: current.map(|s| s.by.clone()),
                    cites: current.map(|s| s.cites.clone()).unwrap_or_default(),
                    corrections: self
                        .settlements(&f.id)
                        .iter()
                        .filter(|s| s.replaces.is_some())
                        .count(),
                    score: score.map(|s| s.value.clone()),
                    best_baseline: best(&baselines),
                    baselines,
                    setup,
                }
            })
            .collect();
        rows.reverse();
        rows.sort_by_key(|r| std::cmp::Reverse(r.committed_at));
        rows
    }

    /// Every correction row, beside the row it replaced, oldest first.
    pub fn corrections(&self) -> Vec<CorrectionRow> {
        let mut rows: Vec<CorrectionRow> = self
            .settlements
            .values()
            .flatten()
            .filter_map(|c| {
                let replaces = c.replaces.as_ref()?;
                let was = self
                    .settlements(&c.forecast)
                    .iter()
                    .find(|s| s.id == *replaces)?;
                Some(CorrectionRow {
                    forecast: c.forecast.clone(),
                    id: c.id.clone(),
                    replaces: replaces.clone(),
                    was: was.found.clone(),
                    now: c.found.clone(),
                    recorded_at: c.recorded_at,
                })
            })
            .collect();
        rows.sort_by(|a, b| (a.recorded_at, &a.id).cmp(&(b.recorded_at, &b.id)));
        rows
    }

    /// Every forecast that stands void, with its reason, oldest first.
    pub fn voids(&self) -> Vec<VoidRow> {
        let mut rows: Vec<VoidRow> = self
            .forecasts
            .iter()
            .filter_map(|f| {
                let s = self.current(&f.id)?;
                let Resolved::Void(reason) = &s.found else {
                    return None;
                };
                Some(VoidRow {
                    forecast: f.id.clone(),
                    named: void_named(reason),
                    reason: reason.clone(),
                    recorded_at: s.recorded_at,
                })
            })
            .collect();
        rows.sort_by(|a, b| (a.recorded_at, &a.forecast).cmp(&(b.recorded_at, &b.forecast)));
        rows
    }

    /// The live track record of each set-up, in the order each was first committed under.
    pub fn track_records(&self) -> Vec<TrackRecord> {
        let mut order: Vec<(String, QuestionTemplateId)> = Vec::new();
        for f in self.forecasts.iter().filter(|f| is_live(f)) {
            let setup = f.frame.setup.digest();
            if !order.iter().any(|(s, _)| *s == setup) {
                order.push((setup, f.question.template.clone()));
            }
        }
        order
            .into_iter()
            .map(|(setup, template)| {
                let live: Vec<&Forecast> = self
                    .forecasts
                    .iter()
                    .filter(|f| is_live(f) && f.frame.setup.digest() == setup)
                    .collect();
                let valued: Vec<(&Forecast, &Value, Option<&Score>)> = live
                    .iter()
                    .filter_map(|f| self.valued(&f.id).map(|(_, v, s)| (*f, v, s)))
                    .collect();
                let compared = compare(valued.iter().filter_map(|(_, _, s)| *s));
                let beats_baselines = compared.count > 0
                    && compared.baselines.len() == BASELINES.len()
                    && compared
                        .baselines
                        .values()
                        .all(|b| compared.score.as_ref().is_some_and(|s| s < b));
                TrackRecord {
                    tier: select::badge(self, &setup),
                    template,
                    forecasts: live.len(),
                    scored: valued.iter().filter(|(_, _, s)| s.is_some()).count(),
                    compared: compared.count,
                    score: compared.score,
                    baselines: compared.baselines,
                    beats_baselines,
                    calibration_error: calibration_error(&said_happened(
                        valued.iter().map(|(f, v, _)| (*f, *v)),
                    )),
                    setup,
                }
            })
            .collect()
    }

    /// The live track record of one set-up.
    pub fn track_record(&self, setup: &str) -> Option<TrackRecord> {
        self.track_records().into_iter().find(|t| t.setup == setup)
    }

    /// The header: the live forecasts still open, and those scored in the `days` to `now`.
    pub fn summary(&self, now: Time, days: i64) -> Summary {
        let live = || self.forecasts.iter().filter(|f| is_live(f));
        let open: Vec<&Forecast> = live().filter(|f| self.current(&f.id).is_none()).collect();
        let since = now.plus(Span(-days * 86_400));
        let scored: Vec<(&Forecast, &Value, &Score)> = live()
            .filter_map(|f| {
                let (_, v, s) = self.valued(&f.id)?;
                let s = s?;
                (since < s.recorded_at && s.recorded_at <= now).then_some((f, v, s))
            })
            .collect();
        let shadow = scored
            .iter()
            .filter(|(f, _, _)| f.origin == Origin::Shadow)
            .count();
        let compared = compare(
            scored
                .iter()
                .map(|(_, _, s)| *s)
                .filter(|s| s.rule == Rule::Brier),
        );
        let said_happened = said_happened(scored.iter().map(|(f, v, _)| (*f, *v)));
        Summary {
            open: open.len(),
            next_due: open.iter().map(|f| f.question.due).min(),
            scored: scored.len(),
            shadow,
            other: scored.len() - shadow,
            score: compared.score.and_then(|s| s.as_number()),
            compared: compared.count,
            best_baseline: best(&compared.baselines)
                .and_then(|(name, loss)| Some((name, loss.as_number()?))),
            calibration_error: calibration_error(&said_happened),
            said_happened,
        }
    }
}
