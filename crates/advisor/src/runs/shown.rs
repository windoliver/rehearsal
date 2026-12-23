//! What a run set shows (§05, §08 "Runs and recommendations"): shares of runs, never
//! chances.
//!
//! - Every share is taken over every run asked for, so a run that failed twice is in
//!   none of the outcomes and shows in the "failed" share; the shares and the failed
//!   share add up to the whole. While a job is not done, the shares are over the runs
//!   that have ended, and marked partial.
//! - Every choice shrinks toward one anchor, your record for the template (the share of
//!   past questions of the template that ended each way), by one weight:
//!   20 ÷ (20 + scored forecasts). With no scored record there is no anchor, and nothing
//!   is shrunk; the result says so.
//! - The lead outcome's 80% interval comes from resampling the runs, is shrunk by the
//!   same weight, and is widened on each side by the calibration error on past
//!   forecasts of the template.
//! - When the choices ask a person and a team, each is ranked on its own question, and
//!   shrinks toward your record for that question. If one of those questions has no
//!   scored record, none of them is shrunk, so no shrunk share is ranked against one as
//!   played.
//! - Paths are grouped after the fact by what happened in each run, ignoring when; the
//!   result says at which step the runs split, and how.
//! - Sensitivity: the lead under the weakest input at each end of its range, and under
//!   each weight doubled.
//! - When one stated chance alone decides an outcome (#267), what is shown for it is worked
//!   out from what you stated, the same for every seed, and labelled as your starting
//!   estimate: the runs of 40 would show it give or take sampling noise. So is the time to
//!   its event, which the few runs that have one can put hours off. A share's 80% interval
//!   is the range a share of the runs played falls in around it, the Wilson limit when
//!   every run must end the same way. The ranking, the paired comparison, the stop rule
//!   and the sensitivity runs still read the runs.

use std::collections::BTreeMap;

use kernel::nouns::{ChoiceTemplateId, Event, QuestionTemplateId, Value};
use kernel::questions::AnswerShape;
use schedule::SeedState;
use scoring::own::Answers;
use serde::{Deserialize, Serialize};
use stats::resample::{INTERVAL_LEVEL, RESAMPLES, counted_interval, paired_gap, share_interval};
use stats::shrink;

use super::Lead;
use super::plan::{Plan, Variant};
use super::tables::{Kept, SeedOf};

/// What a run gave for one question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Value(Value),
    NotYet,
    Void(String),
}

/// Your record for a template: the anchor every choice shrinks toward, and how hard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub template: QuestionTemplateId,
    /// The share of past questions of the template that ended each way.
    pub shares: BTreeMap<String, f64>,
    pub scored: usize,
    /// 20 ÷ (20 + scored).
    pub weight: f64,
    /// The calibration error on past forecasts of the template, 0 with none.
    pub calibration_error: f64,
}

/// How many runs a job played.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunCount {
    /// Runs per choice in the base world, asked for so far.
    pub per_choice: u32,
    pub first: u32,
    pub max: u32,
    /// Stopped before `max` at a scheduled comparison or a single-share precision check.
    pub stopped_early: bool,
    /// Every run asked for, the sensitivity runs included, and how many ended each way.
    pub asked: u32,
    pub done: u32,
    pub failed: u32,
}

/// A number question over the runs that answered it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub unit: String,
    /// The value 10%, 50% and 90% of the answering runs were at or under.
    pub low: f64,
    pub median: f64,
    pub high: f64,
    pub runs: u32,
}

/// One question over a choice's runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestionShown {
    pub template: QuestionTemplateId,
    /// Each outcome's share of runs, as played.
    pub raw: BTreeMap<String, f64>,
    /// Each outcome's share, shrunk toward the anchor: what is shown.
    pub shares: BTreeMap<String, f64>,
    pub not_yet: f64,
    pub void: f64,
    pub failed: f64,
    pub spread: Option<Spread>,
    /// One stated chance alone decides it: its outcomes, or how long it takes, are worked
    /// out, not counted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stated: bool,
}

/// The lead outcome for one choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeadShown {
    pub raw: f64,
    pub share: f64,
    /// The 80% interval.
    pub low: f64,
    pub high: f64,
    /// When one stated chance alone decides it, `raw` is worked out from what you stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stated: Option<FromStated>,
}

/// What a lead worked out from your starting estimate comes from (#267).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FromStated {
    /// The share of runs its event follows the choice at all: the chance you stated.
    pub follows: f64,
    /// The share of those events inside the question's window.
    pub inside: f64,
    /// Whose figures they are: yours or the pack's, or the subject's own answers to you.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counted: Option<Counted>,
}

/// The asks you sent someone whose outcome is known, and how many of them they answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    pub asks: usize,
    pub replies: usize,
    /// Enough of them were answered that how long a reply takes is theirs too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timed: bool,
}

impl From<&Answers> for Counted {
    fn from(a: &Answers) -> Counted {
        Counted {
            asks: a.asks,
            replies: a.replies,
            timed: a.delay.is_some(),
        }
    }
}

impl Counted {
    pub(crate) fn of(plan: &Plan) -> Option<Counted> {
        plan.answers.as_ref().map(Counted::from)
    }
}

/// Where a worked-out figure starts from, in words, as `startsFrom` in
/// web/src/view/estimate.ts writes it.
pub(crate) fn starts_from(counted: Option<Counted>) -> String {
    match counted {
        Some(c) => format!("the {} messages you sent only to them", c.asks),
        None => "your starting estimate".into(),
    }
}

/// One group of runs that took the same path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathGroup {
    /// What happened, in order: who, and which event.
    pub steps: Vec<String>,
    pub runs: u32,
    /// Its share of the choice's runs.
    pub share: f64,
    /// The share of its runs that ended in the lead outcome.
    pub lead: f64,
}

/// Where a choice's runs went.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paths {
    /// Largest first.
    pub groups: Vec<PathGroup>,
    /// The first step (from 1) at which runs differ.
    pub split_at: Option<usize>,
    /// Why the runs split: what happened at that step, and in what share of runs.
    pub why: Option<String>,
    /// The runs that missed the lead outcome, and what set them apart. None when every
    /// completed run met it. It changes no share and no ranking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missed: Option<Missed>,
}

/// What some runs that missed had, or lacked, where the nearest run that met the goal
/// went on another way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MissReason {
    /// A step, as in a path.
    pub step: String,
    /// False when the step is one the run that met the goal had, and these runs did not.
    pub happened: bool,
    pub runs: u32,
}

/// The completed runs of a choice that missed the lead outcome (Klein 2007, the
/// premortem). The steps that settle the question are the outcome, not a reason, so they
/// are left out of every path before the runs are compared.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Missed {
    pub runs: u32,
    /// Completed runs.
    pub of: u32,
    /// Up to three, the most runs first.
    pub reasons: Vec<MissReason>,
    /// Missed runs whose path a run that met the goal also took, or every missed run when
    /// none met it: nothing in them says why.
    pub untold: u32,
}

/// One choice over its runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChoiceShown {
    pub choice: ChoiceTemplateId,
    /// The question it is ranked on, when that is not the lead's, and your record for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionTemplateId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    pub asked: u32,
    pub done: u32,
    pub failed: u32,
    /// Seeds whose runs are in the shares, and seeds shown as failed, with why.
    pub seeds_done: Vec<u32>,
    pub seeds_failed: Vec<u32>,
    pub failed_because: Vec<String>,
    pub questions: Vec<QuestionShown>,
    pub lead: LeadShown,
    /// The weighted score the choices are ranked on.
    pub score: f64,
    pub paths: Paths,
}

/// The lead under the weakest input at one end of its range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlipShown {
    pub value: f64,
    /// Each choice's lead share, in the order asked.
    pub shares: Vec<f64>,
    pub leader: Option<ChoiceTemplateId>,
    pub flips: bool,
}

/// The lead with one weight doubled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeightShown {
    pub weight: String,
    pub leader: Option<ChoiceTemplateId>,
    pub flips: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sensitivity {
    pub weakest: Option<super::Weakest>,
    pub low: Option<FlipShown>,
    pub high: Option<FlipShown>,
    pub weights: Vec<WeightShown>,
    /// The lead holds under every weight doubled.
    pub survives_weights: bool,
}

/// The share the interval on a paired gap is meant to hold.
const PAIR_LEVEL: f64 = 0.99;

/// Weighted base-world scores on matching random streams. The interval
/// describes Monte Carlo error for this pair at this look and, between
/// candidates, how far off the reply rates their runs play at could be.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairedOrder {
    pub leader: ChoiceTemplateId,
    /// The second highest score. Between candidates, the highest one the
    /// leader does not clear, if there is one.
    pub runner_up: ChoiceTemplateId,
    pub pairs: u32,
    pub estimate: f64,
    pub low: f64,
    pub high: f64,
    pub identical: bool,
    /// The interval also holds how far off the two reply rates could be. False on older
    /// results, whose interval held the runs' own error alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rates: bool,
}

impl PairedOrder {
    pub fn clear(&self) -> bool {
        !self.identical && self.low > 0.0 && self.estimate > 0.0
    }
}

pub(crate) fn scheduled(n: u32) -> bool {
    n > 0 && n <= super::MAX_RUNS && n.is_multiple_of(super::FIRST_RUNS)
}

/// What a run set shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub job: String,
    /// queued, running, paused or done.
    pub state: String,
    /// The job is not done: shares are over the runs that have ended.
    pub partial: bool,
    pub needs_budget: Option<String>,
    pub runs: RunCount,
    pub lead: Lead,
    pub leader: Option<ChoiceTemplateId>,
    /// Absent on older results, incomplete pairs and unscheduled sample sizes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<PairedOrder>,
    pub anchor: Option<Anchor>,
    pub choices: Vec<ChoiceShown>,
    /// Questions the choices open that no run can answer here.
    pub unread: Vec<QuestionTemplateId>,
    pub sensitivity: Sensitivity,
    pub wordings: usize,
    pub models: Vec<String>,
    /// The result in words.
    pub words: Vec<String>,
}

/// One seed as it stands.
pub(crate) struct SeedNow<'a> {
    pub of: SeedOf,
    pub state: SeedState,
    pub kept: Option<&'a Kept>,
}

/// What the ledger says about each template: the anchor.
pub(crate) type Records = BTreeMap<QuestionTemplateId, Anchor>;

pub(crate) struct Inputs<'a> {
    pub job: &'a str,
    pub state: String,
    pub needs_budget: Option<String>,
    pub plan: &'a Plan,
    pub seeds: Vec<SeedNow<'a>>,
    pub failures: &'a BTreeMap<u32, String>,
    pub records: &'a Records,
    pub models: Vec<String>,
    /// As first worded: the shares are over the runs that finished, and no run shows as
    /// failed.
    pub drop_failed: bool,
}

fn ended(s: &SeedNow) -> bool {
    matches!(s.state, SeedState::Done | SeedState::Failed)
}

/// Whole percentages of `parts` of `total`, rounded together: they sum to the rounded
/// percentage of their sum, so two halves of a point are not both rounded up. The
/// spare points go to the largest remainders, the earlier part first.
fn whole_percents(parts: &[u32], total: u32) -> Vec<u32> {
    let total = u64::from(total.max(1));
    let mut out: Vec<u32> = Vec::with_capacity(parts.len());
    let mut rest: Vec<(u64, usize)> = Vec::with_capacity(parts.len());
    for (i, p) in parts.iter().enumerate() {
        let scaled = 100 * u64::from(*p);
        out.push((scaled / total) as u32);
        rest.push((scaled % total, i));
    }
    let sum: u64 = parts.iter().map(|p| u64::from(*p)).sum();
    let whole = ((200 * sum + total) / (2 * total)) as u32;
    let mut spare = whole.saturating_sub(out.iter().sum());
    rest.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    for (_, i) in rest {
        if spare == 0 {
            break;
        }
        out[i] += 1;
        spare -= 1;
    }
    out
}

fn pct(x: f64) -> String {
    format!("{:.0}%", 100.0 * x)
}

/// The shares of one choice's runs in one variant.
struct Tally<'a> {
    choice: usize,
    seeds: Vec<&'a SeedNow<'a>>,
}

impl<'a> Tally<'a> {
    fn of(input: &'a Inputs<'a>, variant: Variant, choice: usize) -> Tally<'a> {
        let seeds = input
            .seeds
            .iter()
            .filter(|s| s.of.variant == variant && s.of.choice == choice)
            .filter(|s| ended(s))
            .filter(|s| !(input.drop_failed && s.state == SeedState::Failed))
            .collect();
        Tally { choice, seeds }
    }

    fn n(&self) -> usize {
        self.seeds.len()
    }

    fn answers(
        &self,
        template: &QuestionTemplateId,
    ) -> impl Iterator<Item = Option<&'a Answer>> + '_ {
        let key = template.to_string();
        self.seeds.iter().map(move |s| {
            if s.state == SeedState::Done {
                s.kept.and_then(|k| k.answers.get(&key))
            } else {
                None
            }
        })
    }

    /// Whether each run ended in `outcome`: a failed run did not.
    fn hits(&self, template: &QuestionTemplateId, outcome: &str) -> Vec<bool> {
        self.answers(template)
            .map(|a| matches!(a, Some(Answer::Value(Value::Text(t))) if t == outcome))
            .collect()
    }

    fn share(&self, template: &QuestionTemplateId, outcome: &str) -> f64 {
        let hits = self.hits(template, outcome);
        if hits.is_empty() {
            return 0.0;
        }
        hits.iter().filter(|h| **h).count() as f64 / hits.len() as f64
    }

    fn failed(&self) -> usize {
        self.seeds
            .iter()
            .filter(|s| s.state == SeedState::Failed)
            .count()
    }

    fn done(&self) -> usize {
        self.n() - self.failed()
    }
}

/// Shrink a share toward its template's anchor, if it has one.
fn shrunk(records: &Records, template: &QuestionTemplateId, outcome: &str, share: f64) -> f64 {
    match records
        .get(template)
        .and_then(|a| Some((a, a.shares.get(outcome)?)))
    {
        Some((a, anchor)) => shrink::shrink(share, *anchor, a.scored),
        None => share,
    }
}

/// The weighted score of one choice's tally.
fn score(input: &Inputs, tally: &Tally) -> f64 {
    input
        .plan
        .weights_for(tally.choice)
        .iter()
        .map(|(t, o, w)| w * shrunk(input.records, t, o, tally.share(t, o)))
        .sum()
}

/// The choice with the highest score; the first asked on a tie; none with no runs.
fn leader(plan: &Plan, scores: &[Option<f64>]) -> Option<ChoiceTemplateId> {
    let mut best: Option<(usize, f64)> = None;
    for (i, s) in scores.iter().enumerate() {
        if let Some(s) = s
            && best.is_none_or(|(_, b)| *s > b)
        {
            best = Some((i, *s));
        }
    }
    best.map(|(i, _)| plan.name(i))
}

fn spread(unit: &str, mut xs: Vec<f64>) -> Option<Spread> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(f64::total_cmp);
    let at = |q: f64| kernel::questions::quantile(&xs, q);
    Some(Spread {
        unit: unit.to_owned(),
        low: at(0.1),
        median: at(0.5),
        high: at(0.9),
        runs: xs.len() as u32,
    })
}

fn question(input: &Inputs, tally: &Tally, q: &kernel::questions::Question) -> QuestionShown {
    let stated = input.plan.stated(tally.choice, &q.template);
    let time = input.plan.stated_time(tally.choice, &q.template);
    let n = tally.n().max(1) as f64;
    let answers: Vec<Option<&Answer>> = tally.answers(&q.template).collect();
    let count =
        |f: &dyn Fn(&Option<&Answer>) -> bool| answers.iter().filter(|a| f(a)).count() as f64 / n;
    let mut raw = BTreeMap::new();
    let mut shares = BTreeMap::new();
    let mut spread_of = None;
    match &q.answer {
        AnswerShape::Outcomes(names) => {
            for name in names {
                let s = match stated {
                    Some(stated) => stated.share(name),
                    None => {
                        count(&|a| matches!(a, Some(Answer::Value(Value::Text(t))) if t == name))
                    }
                };
                raw.insert(name.clone(), s);
                shares.insert(name.clone(), shrunk(input.records, &q.template, name, s));
            }
        }
        AnswerShape::Number { unit } => {
            let xs = answers
                .iter()
                .filter_map(|a| match a {
                    Some(Answer::Value(v)) => v.as_number(),
                    _ => None,
                })
                .collect();
            spread_of = spread(unit, xs);
            if let (Some(s), Some(t)) = (&mut spread_of, time) {
                (s.low, s.median, s.high) = (t.low, t.median, t.high);
            }
        }
    }
    QuestionShown {
        template: q.template.clone(),
        raw,
        shares,
        not_yet: count(&|a| matches!(a, Some(Answer::NotYet))),
        void: count(&|a| matches!(a, Some(Answer::Void(_)))),
        failed: tally.failed() as f64 / n,
        stated: stated.is_some() || spread_of.is_some() && time.is_some(),
        spread: spread_of,
    }
}

/// The lead's share and its interval: resampled over the runs, shrunk, then widened by
/// the calibration error.
fn lead(input: &Inputs, tally: &Tally, seed: u64) -> LeadShown {
    let plan = input.plan;
    let (t, o) = (plan.ranked(tally.choice), plan.lead.outcome.as_str());
    let stated = plan.stated(tally.choice, t);
    let (raw, interval) = match stated {
        Some(s) => {
            let raw = s.share(o);
            (raw, runs_range(raw, tally.done(), seed))
        }
        None => (
            tally.share(t, o),
            share_interval(&tally.hits(t, o), 0.0, INTERVAL_LEVEL, RESAMPLES, seed)
                .ok()
                .map(|i| (i.low, i.high)),
        ),
    };
    let share = shrunk(input.records, t, o, raw);
    let stated = stated.map(|s| FromStated {
        follows: s.follows,
        inside: s.inside,
        counted: Counted::of(plan),
    });
    let Some((low, high)) = interval else {
        return LeadShown {
            raw,
            share,
            low: 0.0,
            high: 1.0,
            stated,
        };
    };
    let error = input.records.get(t).map_or(0.0, |a| a.calibration_error);
    LeadShown {
        raw,
        share,
        low: (shrunk(input.records, t, o, low) - error).max(0.0),
        high: (shrunk(input.records, t, o, high) + error).min(1.0),
        stated,
    }
}

/// The 80% range a share of `n` runs falls in when each ends this way with the worked-out
/// figure `p`: its 10th and 90th percentiles. When every run must end the same way, the
/// continuity-corrected Wilson limit a unanimous share of runs gets. None with no runs.
fn runs_range(p: f64, n: usize, seed: u64) -> Option<(f64, f64)> {
    if n == 0 {
        return None;
    }
    if p <= 0.0 || p >= 1.0 {
        let i = share_interval(&vec![p >= 1.0; n], 0.0, INTERVAL_LEVEL, RESAMPLES, seed).ok()?;
        return Some((i.low, i.high));
    }
    let tail = (1.0 - INTERVAL_LEVEL) / 2.0;
    let (ln_p, ln_q) = (p.ln(), (1.0 - p).ln());
    let (mut ln_ways, mut below) = (0.0, 0.0);
    let mut low = None;
    for k in 0..=n {
        if k > 0 {
            ln_ways += ((n - k + 1) as f64).ln() - (k as f64).ln();
        }
        below += (ln_ways + k as f64 * ln_p + (n - k) as f64 * ln_q).exp();
        if low.is_none() && below >= tail {
            low = Some(k);
        }
        if below >= 1.0 - tail {
            return Some((low.unwrap_or(k) as f64 / n as f64, k as f64 / n as f64));
        }
    }
    Some((low.unwrap_or(0) as f64 / n as f64, 1.0))
}

/// How far off choice `i`'s score could be, below and above, because its runs play at a
/// candidate's reply rate and that rate is counted from only so many asks. None when the
/// choice asks no candidate, or its plan is older and kept no count.
fn rate_error(input: &Inputs, i: usize) -> Option<(f64, f64)> {
    let c = input.plan.ask.candidates.get(i)?;
    let asks = c.asks?;
    let replied = (c.rate * f64::from(asks)).round() as u32;
    let rate = counted_interval(replied, asks, PAIR_LEVEL).ok()?;
    let weights = input.plan.weights_for(i);
    let score = |rate: f64| -> f64 {
        let of =
            |(t, o, w): &(QuestionTemplateId, String, f64)| w * shrunk(input.records, t, o, rate);
        weights.iter().map(of).sum()
    };
    let at = score(rate.estimate);
    Some((at - score(rate.low), score(rate.high) - at))
}

/// The order shown, and the one a pick needs.
pub(crate) fn paired_order(input: &Inputs) -> Option<PairedOrder> {
    order(input).map(|(pair, _)| pair)
}

/// The stop rule of a comparison: more runs would settle nothing.
pub(crate) fn settled(input: &Inputs) -> bool {
    order(input).is_some_and(|(_, settled)| settled)
}

/// Rank by the same weighted score as the result. Index by run number,
/// since job seed ids differ across choices and batches. A missing score
/// anywhere can change who ranks first or second, so never drop that pair.
/// With the pair, whether it is settled: the two scored alike, the lead is
/// clear, or only the few asks behind the candidates' rates hold it back.
fn order(input: &Inputs) -> Option<(PairedOrder, bool)> {
    let plan = input.plan;
    if plan.choices.len() < 2 {
        return None;
    }
    let mut ranked = Vec::new();
    let mut count = None;
    for i in 0..plan.choices.len() {
        let weights = plan.weights_for(i);
        let mut tally = Tally::of(input, Variant::Base, i);
        let n = tally.n() as u32;
        if !scheduled(n) || count.replace(n).is_some_and(|prev| prev != n) {
            return None;
        }
        tally.seeds.sort_by_key(|s| s.of.run);
        for (j, s) in tally.seeds.iter().enumerate() {
            if s.of.run != j as u64 || s.state != SeedState::Done {
                return None;
            }
            let answers = &s.kept?.answers;
            if weights
                .iter()
                .any(|(q, _, w)| *w > 0.0 && !answers.contains_key(q.as_str()))
            {
                return None;
            }
        }
        let value = score(input, &tally);
        if !value.is_finite() {
            return None;
        }
        ranked.push((value, plan.name(i), tally));
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let scores = |tally: &Tally| {
        // Shrinkage towards one question's anchor is affine, so the mean of
        // these scores equals the adjusted score used above.
        let mut scores = vec![0.0; tally.n()];
        for (question, outcome, weight) in &plan.weights_for(tally.choice) {
            for (total, hit) in scores.iter_mut().zip(tally.hits(question, outcome)) {
                *total +=
                    weight * shrunk(input.records, question, outcome, f64::from(u8::from(hit)));
            }
        }
        scores
    };
    let (_, leader, top) = &ranked[0];
    let a = scores(top);
    let top_error = rate_error(input, top.choice);
    // A candidate asked only a few times could be closer to the lead than the
    // runner-up is, so the lead has to clear each of them.
    let rivals = if top_error.is_some() {
        &ranked[1..]
    } else {
        &ranked[1..2]
    };
    let mut second = None;
    for (_, name, tally) in rivals {
        let b = scores(tally);
        let gap = paired_gap(&a, &b, PAIR_LEVEL, RESAMPLES, plan.frame.seed).ok()?;
        let mut pair = PairedOrder {
            leader: leader.clone(),
            runner_up: name.clone(),
            pairs: count?,
            estimate: gap.estimate,
            low: gap.low,
            high: gap.high,
            identical: a == b,
            rates: false,
        };
        let mut settled = pair.identical || pair.clear();
        if let (Some(top), Some(rival)) = (top_error, rate_error(input, tally.choice)) {
            // The two records and the noise of the runs do not depend on each
            // other, so their distances add up in squares (Newcombe 1998).
            let (below, above) = (top.0.hypot(rival.1), top.1.hypot(rival.0));
            pair.low = gap.estimate - (gap.estimate - gap.low).hypot(below);
            // Candidates are ranked on one share, and no gap between two shares passes 1.
            pair.high = (gap.estimate + (gap.high - gap.estimate).hypot(above)).min(1.0);
            pair.rates = true;
            // More runs shrink their own noise only. They cannot help once the
            // whole of their interval is within what the records leave open.
            settled &= pair.identical || pair.clear() || gap.high <= below;
        }
        if !pair.clear() {
            return Some((pair, settled));
        }
        second.get_or_insert((pair, settled));
    }
    second
}

/// A standalone estimate has no runner-up. Keep its precision rule.
pub(crate) fn lead_known_within(input: &Inputs) -> Option<f64> {
    let plan = input.plan;
    let tally = Tally::of(input, Variant::Base, 0);
    let hits = tally.hits(plan.ranked(tally.choice), &plan.lead.outcome);
    let i = share_interval(&hits, 0.0, INTERVAL_LEVEL, RESAMPLES, plan.frame.seed).ok()?;
    Some((i.estimate - i.low).max(i.high - i.estimate))
}

fn step_name(e: &Event) -> String {
    let who: Vec<&str> = e.entities.iter().map(|x| x.as_str()).collect();
    format!("{} {}", who.join(", "), e.kind)
}

/// The longest run of steps `a` and `b` start with alike.
fn common(a: &[String], b: &[String]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// What set the missed runs apart from the runs that met the goal. `runs` holds each
/// completed run's path without the steps that settle the question, and whether it met
/// the goal. A missed run is told by the first step at which it leaves the run that met
/// the goal and went its way longest: a step it took there, or the next step that run
/// took and it did not.
fn missed(runs: &[(Vec<String>, bool)]) -> Option<Missed> {
    let missed = runs.iter().filter(|(_, hit)| !hit).count() as u32;
    if missed == 0 {
        return None;
    }
    let met: Vec<&Vec<String>> = runs
        .iter()
        .filter(|(_, hit)| *hit)
        .map(|(p, _)| p)
        .collect();
    let mut told: BTreeMap<(String, bool), u32> = BTreeMap::new();
    let mut untold = 0;
    for (path, _) in runs.iter().filter(|(_, hit)| !hit) {
        let nearest = met
            .iter()
            .map(|m| (common(path, m), *m))
            .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(a.1)));
        let Some((k, m)) = nearest.filter(|_| !met.contains(&path)) else {
            untold += 1;
            continue;
        };
        // A path that is not one that met the goal either goes on past `k`, or stops
        // where the nearest one went on.
        let reason = match path.get(k) {
            Some(step) => (step.clone(), true),
            None => (m[k].clone(), false),
        };
        *told.entry(reason).or_default() += 1;
    }
    let mut reasons: Vec<MissReason> = told
        .into_iter()
        .map(|((step, happened), runs)| MissReason {
            step,
            happened,
            runs,
        })
        .collect();
    reasons.sort_by(|a, b| b.runs.cmp(&a.runs));
    reasons.truncate(3);
    Some(Missed {
        runs: missed,
        of: runs.len() as u32,
        reasons,
        untold,
    })
}

fn paths(input: &Inputs, tally: &Tally) -> Paths {
    let plan = input.plan;
    let n = tally.n().max(1) as f64;
    let ranked = plan.ranked(tally.choice);
    let outcome: Vec<&kernel::nouns::EventType> = plan.questions[tally.choice]
        .iter()
        .filter(|q| q.template == *ranked)
        .filter_map(|q| q.settle.as_ref())
        .flat_map(|p| p.reads())
        .collect();
    let mut groups: BTreeMap<Vec<String>, (u32, u32)> = BTreeMap::new();
    let mut runs = Vec::new();
    for s in &tally.seeds {
        let Some(kept) = s.kept.filter(|_| s.state == SeedState::Done) else {
            continue;
        };
        let steps: Vec<String> = kept.events.iter().map(step_name).collect();
        let hit = matches!(
            kept.answers.get(ranked.as_str()),
            Some(Answer::Value(Value::Text(t))) if *t == plan.lead.outcome
        );
        let before: Vec<String> = kept
            .events
            .iter()
            .filter(|e| !outcome.contains(&&e.kind))
            .map(step_name)
            .collect();
        runs.push((before, hit));
        let g = groups.entry(steps).or_default();
        g.0 += 1;
        g.1 += u32::from(hit);
    }
    let mut groups: Vec<PathGroup> = groups
        .into_iter()
        .map(|(steps, (runs, hits))| PathGroup {
            steps,
            runs,
            share: runs as f64 / n,
            lead: hits as f64 / runs as f64,
        })
        .collect();
    groups.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| a.steps.cmp(&b.steps)));
    let longest = groups.iter().map(|g| g.steps.len()).max().unwrap_or(0);
    let split_at = (0..longest).find(|&k| {
        let first = groups.first().and_then(|g| g.steps.get(k));
        groups.iter().any(|g| g.steps.get(k) != first)
    });
    let why = split_at.map(|k| {
        let mut at: BTreeMap<String, u32> = BTreeMap::new();
        for g in &groups {
            let step = g
                .steps
                .get(k)
                .cloned()
                .unwrap_or_else(|| "nothing more happens".into());
            *at.entry(step).or_default() += g.runs;
        }
        let mut at: Vec<(String, u32)> = at.into_iter().collect();
        at.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let counts: Vec<u32> = at.iter().map(|(_, runs)| *runs).collect();
        let parts: Vec<String> = at
            .iter()
            .zip(whole_percents(&counts, tally.n().max(1) as u32))
            .map(|((step, _), share)| format!("{step} in {share}% of runs"))
            .collect();
        format!("Runs split at step {}: {}.", k + 1, parts.join("; "))
    });
    Paths {
        groups,
        split_at: split_at.map(|k| k + 1),
        why,
        missed: missed(&runs),
    }
}

fn flip(
    input: &Inputs,
    variant: Variant,
    value: f64,
    base: &Option<ChoiceTemplateId>,
) -> Option<FlipShown> {
    let plan = input.plan;
    let tallies: Vec<Tally> = (0..plan.choices.len())
        .map(|c| Tally::of(input, variant, c))
        .collect();
    if tallies.iter().all(|t| t.n() == 0) {
        return None;
    }
    let scores: Vec<Option<f64>> = tallies
        .iter()
        .map(|t| (t.n() > 0).then(|| score(input, t)))
        .collect();
    let leader = leader(plan, &scores);
    Some(FlipShown {
        value,
        shares: tallies
            .iter()
            .map(|t| t.share(plan.ranked(t.choice), &plan.lead.outcome))
            .collect(),
        flips: leader != *base,
        leader,
    })
}

pub(crate) fn shown(input: &Inputs) -> Shown {
    let plan = input.plan;
    let done = input.state == "done";
    let base: Vec<&SeedNow> = input
        .seeds
        .iter()
        .filter(|s| s.of.variant == Variant::Base)
        .collect();
    let per_choice = base.iter().filter(|s| s.of.choice == 0).count() as u32;

    let mut choices = Vec::new();
    let mut scores = Vec::new();
    for c in 0..plan.choices.len() {
        let tally = Tally::of(input, Variant::Base, c);
        let mine: Vec<&&SeedNow> = base.iter().filter(|s| s.of.choice == c).collect();
        let with = |want: SeedState| -> Vec<u32> {
            mine.iter()
                .filter(|s| s.state == want)
                .map(|s| s.of.seed)
                .collect()
        };
        let mut seeds_failed = with(SeedState::Failed);
        let seeds_done = with(SeedState::Done);
        if input.drop_failed {
            seeds_failed.clear();
        }
        let failed_because = seeds_failed
            .iter()
            .filter_map(|s| input.failures.get(s).cloned())
            .collect();
        let score_of = score(input, &tally);
        scores.push((tally.n() > 0).then_some(score_of));
        let own = Some(plan.ranked(c)).filter(|q| **q != plan.lead.question);
        choices.push(ChoiceShown {
            choice: plan.name(c),
            question: own.cloned(),
            anchor: own.and_then(|q| input.records.get(q)).cloned(),
            asked: if input.drop_failed {
                (mine.len() - with(SeedState::Failed).len()) as u32
            } else {
                mine.len() as u32
            },
            done: seeds_done.len() as u32,
            failed: seeds_failed.len() as u32,
            seeds_done,
            seeds_failed,
            failed_because,
            questions: plan.questions[c]
                .iter()
                .map(|q| question(input, &tally, q))
                .collect(),
            lead: lead(input, &tally, plan.frame.seed.wrapping_add(c as u64)),
            score: score_of,
            paths: paths(input, &tally),
        });
    }
    let leader = leader(plan, &scores);

    let weights = plan.weights();
    let weight_rows: Vec<WeightShown> = weights
        .iter()
        .enumerate()
        .map(|(k, (t, o, _))| {
            let doubled: Vec<Option<f64>> = (0..plan.choices.len())
                .map(|c| {
                    let tally = Tally::of(input, Variant::Base, c);
                    (tally.n() > 0).then(|| {
                        plan.weights_for(c)
                            .iter()
                            .enumerate()
                            .map(|(j, (t, o, w))| {
                                let w = if j == k { 2.0 * w } else { *w };
                                w * shrunk(input.records, t, o, tally.share(t, o))
                            })
                            .sum()
                    })
                })
                .collect();
            let l = self::leader(plan, &doubled);
            WeightShown {
                weight: format!("{t}/{o}"),
                flips: l != leader,
                leader: l,
            }
        })
        .collect();
    let sensitivity = Sensitivity {
        weakest: plan.weakest.clone(),
        low: plan
            .weakest
            .as_ref()
            .and_then(|w| flip(input, Variant::WeakestLow, w.low, &leader)),
        high: plan
            .weakest
            .as_ref()
            .and_then(|w| flip(input, Variant::WeakestHigh, w.high, &leader)),
        survives_weights: weight_rows.iter().all(|w| !w.flips),
        weights: weight_rows,
    };

    let counted: Vec<&SeedNow> = input
        .seeds
        .iter()
        .filter(|s| !(input.drop_failed && s.state == SeedState::Failed))
        .collect();
    let runs = RunCount {
        per_choice,
        first: plan.ask.runs.first,
        max: plan.ask.runs.max,
        stopped_early: done && per_choice < plan.ask.runs.max,
        asked: counted.len() as u32,
        done: counted
            .iter()
            .filter(|s| s.state == SeedState::Done)
            .count() as u32,
        failed: counted
            .iter()
            .filter(|s| s.state == SeedState::Failed)
            .count() as u32,
    };
    let mut shown = Shown {
        job: input.job.to_owned(),
        state: input.state.clone(),
        partial: !done,
        needs_budget: input.needs_budget.clone(),
        runs,
        lead: plan.lead.clone(),
        leader,
        order: if done { paired_order(input) } else { None },
        anchor: input.records.get(&plan.lead.question).cloned(),
        choices,
        unread: plan.unread.clone(),
        sensitivity,
        wordings: plan.wordings,
        models: input.models.clone(),
        words: Vec::new(),
    };
    shown.words = words(plan, &shown);
    shown
}

/// The result in words: shares of runs, never chances.
fn words(plan: &Plan, s: &Shown) -> Vec<String> {
    let mut out = Vec::new();
    let r = &s.runs;
    if let Some(why) = &s.needs_budget {
        out.push(format!(
            "Paused: needs budget ({why}). Done {} of {} runs; every share is marked partial. It resumes when the budget in settings.toml is raised.",
            r.done + r.failed,
            r.asked
        ));
    } else if s.partial {
        out.push(format!(
            "Running: {} of {} runs done so far; every share is partial.",
            r.done + r.failed,
            r.asked
        ));
    } else {
        let stop = if let Some(pair) = &s.order {
            if pair.identical {
                format!(
                    "{} and {} scored the same in all {} paired runs. No clear order",
                    pair.leader, pair.runner_up, pair.pairs
                )
            } else {
                let result = if pair.clear() {
                    "Clear lead"
                } else {
                    "No clear order"
                };
                let rates = if pair.rates {
                    ", allowing for how many asks each reply rate rests on"
                } else {
                    ""
                };
                format!(
                    "{result} after {} paired runs. {} minus {} scored {:+.4} on average (99% paired interval at this look {:+.4} to {:+.4}{rates})",
                    pair.pairs, pair.leader, pair.runner_up, pair.estimate, pair.low, pair.high
                )
            }
        } else if s.choices.len() > 1 {
            "no complete paired comparison at a scheduled look".into()
        } else if r.stopped_early {
            format!(
                "stopped at {} runs per choice, once the leading share was known to within {:.0} points",
                r.per_choice,
                100.0 * super::LEAD_WITHIN
            )
        } else {
            "no early stop".to_owned()
        };
        out.push(format!(
            "Done {} of {} runs · {stop}.",
            r.done + r.failed,
            r.asked
        ));
    }
    for c in &s.choices {
        let asked_as = c.question.as_ref().unwrap_or(&plan.lead.question);
        let mut line = if let Some(stated) = &c.lead.stated {
            format!(
                "{}: `{}` ({asked_as}) {}, worked out from {}, not a share of runs; 80% interval for a share of {} runs {} to {}.",
                c.choice,
                plan.lead.outcome,
                pct(c.lead.share),
                starts_from(stated.counted),
                c.done,
                pct(c.lead.low),
                pct(c.lead.high)
            )
        } else {
            format!(
                "{}: `{}` ({asked_as}) in {} of runs, 80% interval {} to {}.",
                c.choice,
                plan.lead.outcome,
                pct(c.lead.share),
                pct(c.lead.low),
                pct(c.lead.high)
            )
        };
        if c.failed > 0 {
            line.push_str(&format!(
                " {} of {} runs failed (a model call failed twice) and are in no outcome.",
                c.failed, c.asked
            ));
        }
        out.push(line);
    }
    let mut others: Vec<(&QuestionTemplateId, &Anchor)> = Vec::new();
    for c in &s.choices {
        if let (Some(q), Some(a)) = (&c.question, &c.anchor)
            && !others.iter().any(|(have, _)| *have == q)
        {
            others.push((q, a));
        }
    }
    match &s.anchor {
        Some(a) if !others.is_empty() => {
            for a in std::iter::once(a).chain(others.iter().map(|(_, a)| *a)) {
                out.push(format!(
                    "Shares of {} are shrunk toward your record for it ({} of past questions `{}`) by the weight {:.2}, from {} scored forecasts.",
                    a.template,
                    pct(a.shares.get(&plan.lead.outcome).copied().unwrap_or(0.0)),
                    plan.lead.outcome,
                    a.weight,
                    a.scored
                ));
            }
        }
        Some(a) => out.push(format!(
            "Every share is shrunk toward your record for {} ({} of past questions `{}`) by the same weight, {:.2}, from {} scored forecasts.",
            a.template,
            pct(a.shares.get(&plan.lead.outcome).copied().unwrap_or(0.0)),
            plan.lead.outcome,
            a.weight,
            a.scored
        )),
        None if plan.also.is_empty() => out.push(format!(
            "No scored record for {} yet, so no share is shrunk toward one.",
            plan.lead.question
        )),
        None => out.push(
            "A question the choices are ranked on has no scored record yet, so no share is shrunk toward one."
                .into(),
        ),
    }
    if s.order.as_ref().is_some_and(PairedOrder::clear) {
        out.push(
            "A lead in these simulations still needs supporting evidence before a recommendation."
                .into(),
        );
    }
    if let (Some(w), Some(low), Some(high)) = (
        &s.sensitivity.weakest,
        &s.sensitivity.low,
        &s.sensitivity.high,
    ) {
        let result = if low.flips || high.flips {
            "A different choice has the highest score at one or both ends of its range."
        } else {
            "Changing this input alone leaves the highest-scoring choice unchanged."
        };
        out.push(format!(
            "Weakest input: {} (assumed, you are {} sure). {result}",
            w.behaviour,
            pct(w.sure)
        ));
    }
    if !s.sensitivity.survives_weights {
        for w in s.sensitivity.weights.iter().filter(|w| w.flips) {
            out.push(format!(
                "Doubling the weight on {} changes the lead.",
                w.weight
            ));
        }
    }
    for c in &s.choices {
        if let Some(why) = &c.paths.why {
            out.push(format!("{}: {why}", c.choice));
        }
    }
    if !s.unread.is_empty() {
        let names: Vec<String> = s.unread.iter().map(ToString::to_string).collect();
        out.push(format!("Not read in a run: {}.", names.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::{Ask, Runs};
    use kernel::{
        nouns::Time,
        schema::{fixtures::load_fixtures, load_pack},
    };

    fn now() -> Time {
        Time::parse("2026-03-20T09:00:00Z").unwrap()
    }

    /// Maya's review: send now, then do nothing.
    fn maya() -> Plan {
        let pack = load_pack(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people"),
            &[],
        )
        .unwrap();
        let world = load_fixtures(&pack).unwrap().world;
        Plan::new(
            &world,
            &Ask {
                subject: "maya".into(),
                choices: vec![
                    "people/person_send_now".into(),
                    "people/person_do_nothing".into(),
                ],
                situation: String::new(),
                lead: None,
                weights: BTreeMap::new(),
                as_of: now(),
                horizon: None,
                wider: false,
                seed: 7,
                runs: Runs::default(),
                candidates: Vec::new(),
            },
            None,
            now(),
        )
        .unwrap()
    }

    /// A run of the first choice that took `steps`, each an event Maya is in, and gave
    /// `answer` for the reply question.
    fn run(plan: &Plan, steps: &[&str], answer: &str) -> Kept {
        Kept {
            answers: BTreeMap::from([(
                plan.lead.question.to_string(),
                Answer::Value(Value::Text(answer.into())),
            )]),
            events: steps
                .iter()
                .map(|kind| Event {
                    id: kernel::nouns::EventId::new(""),
                    kind: kernel::nouns::EventType::new(*kind),
                    at: now(),
                    recorded_at: now(),
                    entities: vec![kernel::nouns::EntityId::new("maya")],
                    fields: BTreeMap::new(),
                    content_key: None,
                    supersedes: None,
                    deleted: false,
                    erased: false,
                })
                .collect(),
            said: vec![],
        }
    }

    /// The first choice's paths over these runs.
    fn paths_of(plan: &Plan, runs: &[Kept]) -> Paths {
        let input = Inputs {
            job: "test",
            state: "done".into(),
            needs_budget: None,
            plan,
            seeds: runs
                .iter()
                .enumerate()
                .map(|(i, kept)| SeedNow {
                    of: SeedOf {
                        seed: i as u32,
                        choice: 0,
                        variant: Variant::Base,
                        run: i as u64,
                    },
                    state: SeedState::Done,
                    kept: Some(kept),
                })
                .collect(),
            failures: &BTreeMap::new(),
            records: &Records::new(),
            models: vec![],
            drop_failed: false,
        };
        paths(&input, &Tally::of(&input, Variant::Base, 0))
    }

    const SENT: &str = "people/message";
    const ASKED: &str = "people/question";
    const PROPOSED: &str = "people/proposal";
    const REPLIED: &str = "people/replied";

    /// #254, sentence 6. Three of five runs miss: two after Maya asks a question first,
    /// one after a proposal. A run that met the goal also has the question, later.
    #[test]
    fn the_runs_that_missed_say_what_set_them_apart() {
        let plan = maya();
        let runs = [
            run(&plan, &[SENT, REPLIED], "yes"),
            run(&plan, &[ASKED, SENT, REPLIED], "yes"),
            run(&plan, &[SENT, ASKED], "no"),
            run(&plan, &[SENT, ASKED], "no"),
            run(&plan, &[SENT, PROPOSED], "no"),
        ];
        let missed = paths_of(&plan, &runs).missed.expect("three runs missed");
        assert_eq!((missed.runs, missed.of, missed.untold), (3, 5, 0));
        let reasons: Vec<(&str, bool, u32)> = missed
            .reasons
            .iter()
            .map(|r| (r.step.as_str(), r.happened, r.runs))
            .collect();
        assert_eq!(
            reasons,
            [
                ("maya people/question", true, 2),
                ("maya people/proposal", true, 1)
            ]
        );
    }

    /// #254, sentence 2: the runs that missed went the way runs that met the goal did, but
    /// for the reply itself.
    #[test]
    fn a_miss_that_only_lacks_the_outcome_has_no_reason() {
        let plan = maya();
        let runs = [
            run(&plan, &[SENT, REPLIED], "yes"),
            // A reply after the two days is a miss on the same path.
            run(&plan, &[SENT, REPLIED], "no"),
            run(&plan, &[SENT], "no"),
        ];
        let missed = paths_of(&plan, &runs).missed.unwrap();
        assert_eq!((missed.runs, missed.of, missed.untold), (2, 3, 2));
        assert!(missed.reasons.is_empty());
        // A step missing from the runs that missed is a reason too, unless it is the
        // outcome.
        let runs = [
            run(&plan, &[SENT, ASKED, REPLIED], "yes"),
            run(&plan, &[SENT], "no"),
        ];
        let missed = paths_of(&plan, &runs).missed.unwrap();
        assert_eq!(missed.untold, 0, "{missed:?}");
        assert_eq!(
            missed.reasons,
            [MissReason {
                step: "maya people/question".into(),
                happened: false,
                runs: 1
            }]
        );
    }

    /// #254, sentences 2 and 3: with no run that met the goal there is nothing to set the
    /// misses apart from; with none that missed there is no list.
    #[test]
    fn no_list_when_every_run_met_the_goal_and_no_reason_when_none_did() {
        let plan = maya();
        let met = [
            run(&plan, &[SENT, REPLIED], "yes"),
            run(&plan, &[SENT, ASKED, REPLIED], "yes"),
        ];
        assert_eq!(paths_of(&plan, &met).missed, None);
        let none = [run(&plan, &[SENT], "no"), run(&plan, &[SENT, ASKED], "no")];
        let missed = paths_of(&plan, &none).missed.unwrap();
        assert_eq!((missed.runs, missed.of, missed.untold), (2, 2, 2));
        assert!(missed.reasons.is_empty());
    }

    /// #254, sentence 1: three reasons at most, the most runs first; the rest are counted.
    #[test]
    fn at_most_three_reasons() {
        let plan = maya();
        let mut runs = vec![run(&plan, &[SENT, REPLIED], "yes")];
        for (kind, n) in [
            ("people/a", 1),
            ("people/b", 3),
            ("people/c", 2),
            ("people/d", 1),
        ] {
            for _ in 0..n {
                runs.push(run(&plan, &[SENT, kind], "no"));
            }
        }
        let missed = paths_of(&plan, &runs).missed.unwrap();
        let reasons: Vec<(&str, u32)> = missed
            .reasons
            .iter()
            .map(|r| (r.step.as_str(), r.runs))
            .collect();
        assert_eq!(
            reasons,
            [
                ("maya people/b", 3),
                ("maya people/c", 2),
                ("maya people/a", 1)
            ]
        );
        assert_eq!((missed.runs, missed.untold), (7, 0));
    }

    #[test]
    fn no_order_from_a_missing_answer_or_a_gap_that_only_clears_at_eighty_percent() {
        let plan = maya();
        let answer = |outcome: &str| Kept {
            answers: BTreeMap::from([(
                plan.lead.question.to_string(),
                Answer::Value(Value::Text(outcome.into())),
            )]),
            events: vec![],
            said: vec![],
        };
        let yes = answer("yes");
        let no = answer("no");
        let missing = Kept {
            answers: BTreeMap::new(),
            events: vec![],
            said: vec![],
        };
        let mut input = Inputs {
            job: "test",
            state: "done".into(),
            needs_budget: None,
            plan: &plan,
            seeds: vec![],
            failures: &BTreeMap::new(),
            records: &Records::new(),
            models: vec![],
            drop_failed: false,
        };
        // Deliberately reverse the second stream. Pairing by array position
        // would make some disagreeing scores cancel before resampling.
        for choice in 0..2 {
            for index in 0..40 {
                let run = if choice == 0 { index } else { 39 - index };
                input.seeds.push(SeedNow {
                    of: SeedOf {
                        seed: choice as u32 * 40 + index as u32,
                        choice,
                        variant: Variant::Base,
                        run,
                    },
                    state: SeedState::Done,
                    kept: Some(if (run < 26) == (choice == 0) {
                        &yes
                    } else {
                        &no
                    }),
                });
            }
        }
        let pair = paired_order(&input).unwrap();
        assert!(!pair.identical && !pair.clear() && pair.low < 0.0);
        let wins: Vec<_> = (0..40).map(|i| if i < 26 { 1.0 } else { -1.0 }).collect();
        let interval = |level| stats::resample::mean_interval(&wins, level, RESAMPLES, 7).unwrap();
        assert_eq!(pair.low, interval(0.99).low);
        assert!(interval(0.8).low > 0.0);
        input.seeds[0].state = SeedState::Failed;
        assert!(paired_order(&input).is_none());
        input.seeds[0].state = SeedState::Done;
        input.seeds[0].kept = Some(&missing);
        assert!(paired_order(&input).is_none());
    }

    /// One set of runs, a lead of 6 in 40, for two people asked this often. More runs are
    /// played only while they could still settle who leads.
    #[test]
    fn runs_stop_when_only_the_few_asks_behind_the_rates_hold_the_lead_back() {
        let mut plan = maya();
        let who = plan.ask.subject.clone();
        let (yes, no) = (run(&plan, &[], "yes"), run(&plan, &[], "no"));
        let mut read = |asks: Option<u32>| {
            let candidate = |rate| crate::runs::Candidate {
                subject: who.clone(),
                rate,
                asks,
                question: None,
            };
            plan.ask.candidates = vec![candidate(0.95), candidate(0.8)];
            let seeds = (0..2).flat_map(|choice| (0..40).map(move |run| (choice, run)));
            let seeds = seeds.map(|(choice, run)| SeedNow {
                of: SeedOf {
                    seed: choice as u32 * 40 + run as u32,
                    choice,
                    variant: Variant::Base,
                    run,
                },
                state: SeedState::Done,
                kept: Some(if run < [38, 32][choice] { &yes } else { &no }),
            });
            let input = Inputs {
                job: "test",
                state: "done".into(),
                needs_budget: None,
                plan: &plan,
                seeds: seeds.collect(),
                failures: &BTreeMap::new(),
                records: &Records::new(),
                models: vec![],
                drop_failed: false,
            };
            (paired_order(&input).unwrap(), settled(&input))
        };
        // A plan from before the count was kept reads as it did: the runs' own interval.
        let (older, settled) = read(None);
        assert!(older.clear() && settled && !older.rates, "{older:?}");
        // 19 of 20 and 16 of 20. No number of runs makes that clear.
        let (few, settled) = read(Some(20));
        assert!(!few.clear() && settled && few.rates, "{few:?}");
        // 95 of 100 and 80 of 100. Here the noise of 40 runs is still in the way.
        let (many, settled) = read(Some(100));
        assert!(!many.clear() && !settled, "{many:?}");
        assert!(few.low < many.low && many.low < older.low);
    }

    /// #120. 109 and 91 of 200 read "55%" and "46%".
    #[test]
    fn the_parts_of_a_split_sum_to_one_hundred() {
        assert_eq!(whole_percents(&[109, 91], 200), [55, 45]);
        assert_eq!(whole_percents(&[1, 1, 1], 3), [34, 33, 33]);
        assert_eq!(whole_percents(&[200], 200), [100]);
        assert_eq!(whole_percents(&[3, 1], 4), [75, 25]);
        // Runs that failed are in the total and in no part: the parts keep their shares.
        assert_eq!(whole_percents(&[109, 81], 200), [55, 40]);
        assert_eq!(whole_percents(&[], 0), Vec::<u32>::new());
    }
}
