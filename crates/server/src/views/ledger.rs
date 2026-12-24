//! The Ledger (design §09; package 2.4, sentence 5): forecasts newest first, what was
//! said beside what happened, the score beside the best baseline, calibration error,
//! correction rows, void rows with their reason, and the same rows as CSV.
//!
//! It lists the live ledger. Forecasts opened by a record that arrived late or was
//! backfilled are kept in the backtest ledger and never count toward the track record,
//! so they are not listed here. The probability shown is the one committed.
//!
//! The Brier score's tile pools the forecasts with named outcomes only, and says how many
//! it pools; its best baseline is over the same forecasts. A pinball loss is in its own
//! question's unit, so it shows on its own row and pools with nothing. The calibration
//! error and the reliability diagram count forecasts with two outcomes only: the tile
//! those scored in the period, the diagram every current outcome.
//!
//! #272: the two score tiles are named in plain words, with the technical name in the
//! note, and a score worse than the simple estimate, the best baseline, says so. The
//! forecast that you will act on a suggestion is marked as about you, so the screen lists
//! it apart from forecasts about the world.
//!
//! #257: the switch "Score my own guesses too", and from ten scored guesses on, your mean
//! score beside the simulation's and your past frequency's on the same questions. A
//! guess is not a forecast of the ledger, so it is never a row of the table.

mod calibration;
mod guidance;
mod history;

pub use guidance::{Guidance, Messages, Setup};
pub(crate) use history::Cache;
use history::History;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use advisor::rehearse::amount_words;
use advisor::situations::display_name;
use kernel::engine::World;
use kernel::ledger::{Loss, Resolved};
use kernel::nouns::{EntityId, ForecastId, QuestionTemplateId, Time, Value};
use kernel::questions::{AnswerShape, Distribution, Question};
use scoring::ledger::{
    GLOBAL_BASE_RATE, LAST_OUTCOME, Ledger, PAST_FREQUENCY, Settlement, best, binary, void_named,
};
use scoring::observe::REPLY;
use serde::Serialize;
use store::Db;

use super::{Caveat, Figure, Panel, SettingLine, setting_lines};
use super::{Part, Words, format};

/// The days the "Scored" tile and the score tiles look back over.
pub const PERIOD_DAYS: i64 = 30;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LedgerView {
    pub screen: &'static str,
    pub settings: Vec<SettingLine>,
    pub panels: Panels,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Panels {
    pub tiles: Panel<Tiles>,
    pub forecasts: Panel<Forecasts>,
    pub reliability: Panel<Reliability>,
    pub detection: Panel<Detection>,
    pub judge: Panel<Judge>,
    pub guesses: Panel<Guesses>,
}

/// #257: your own guesses: whether Compare asks them, how many are scored, and from
/// [`scoring::guesses::ENOUGH`] on, the three mean scores over the same questions.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Guesses {
    pub on: bool,
    pub scored: usize,
    pub needed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side_by_side: Option<SideBySide>,
}

/// Mean scores, lower is closer to what happened.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SideBySide {
    pub you: String,
    pub simulation: String,
    pub past_frequency: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tile {
    pub label: String,
    pub value: String,
    pub note: Words,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tiles {
    pub tiles: Vec<Tile>,
}

/// What a forecast said, in its answer shape.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "shape", rename_all = "lowercase")]
pub enum Said {
    /// The probability of the first outcome, in percent.
    Outcomes {
        p: f64,
    },
    Decimal {
        lo: String,
        hi: String,
        unit: String,
    },
    Number {
        lo: f64,
        hi: f64,
        unit: String,
    },
}

/// The amounts of a forecast of money, exact, for the screen to write in the currency's
/// format. The row's `outcome`, `score` and `baseline` say the same in words.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Money {
    pub unit: String,
    pub outcome: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<BestScore>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BestScore {
    pub name: String,
    pub score: String,
}

/// One row of the forecasts table: open, void, or a resolution or correction row.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRow {
    /// Append positions, stable when newer forecasts or corrections arrive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_key: Option<String>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// `you` for the forecast that you will act on a suggestion; none for a forecast
    /// about the world.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<&'static str>,
    pub said: Said,
    pub due: Time,
    /// `open`, `void`, `yes`, `no`, `silent` or `value`.
    pub result: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome_note: Option<Words>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub money: Option<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correction: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Forecasts {
    pub rows: Vec<LedgerRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<ForecastPage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guidance: Option<Guidance>,
}

const PAGE_SIZE: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ForecastPage {
    /// One-based ordinal of the first forecast on the page, from the oldest.
    pub through: usize,
    pub total: usize,
    pub size: usize,
}

pub(crate) enum Selection {
    Page(Option<usize>),
    All,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Bin {
    pub stated: f64,
    pub observed: f64,
    pub n: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reliability {
    pub note: String,
    pub bins: Vec<Bin>,
    pub caption: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<calibration::Track>,
}

/// How your choice was detected: decision forecasts come with package 4.2.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Detection {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Words>,
}

/// The judge's spot check comes with package 4.5.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Judge {
    pub answers: Vec<String>,
    pub figures: Vec<Figure>,
}

/// One row with what the export needs beside what the screen shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub row: LedgerRow,
    pub forecast: String,
    pub template: QuestionTemplateId,
    pub subject: EntityId,
    /// The probability of the first outcome as committed, unrounded.
    pub p: Option<f64>,
    pub due: Time,
    pub score: Option<Loss>,
    pub best: Option<(String, Loss)>,
    /// What was found, unrounded. The row's `outcome` writes a time in words.
    pub found: Option<String>,
    /// `open`, `void`, `resolved`, `correction` or `superseded`.
    pub kind: &'static str,
}

/// A baseline as the Ledger names it.
pub fn baseline_named(name: &str) -> String {
    match name {
        GLOBAL_BASE_RATE => "global base rate".into(),
        PAST_FREQUENCY => "past frequency".into(),
        LAST_OUTCOME => "last outcome".into(),
        other => other.replace('_', " "),
    }
}

/// The nudge's own question. It is about your choice, so it names no subject.
const NUDGE: &str = "Will you act on this suggestion by the deadline?";

/// What the screen knows of the world: template texts and how subjects are named.
struct Names<'w> {
    world: Option<&'w World>,
}

impl Names<'_> {
    /// A subject as the other screens name it. One with no name reads as its id.
    fn subject(&self, db: &Db, id: &EntityId) -> Result<String, String> {
        let Some(world) = self.world.filter(|w| w.entities.contains_key(id)) else {
            return Ok(format::capital(id.as_str()));
        };
        let name = display_name(db, world, id).map_err(|e| e.to_string())?;
        // A bank key is not a display name, even when the import used it as the id.
        if let Some(account) = world.entities[id].keys.get("account")
            && (name == id.as_str() || name.trim() == account)
        {
            return Ok(
                if account.len() > 4 && account.bytes().all(|b| b.is_ascii_digit()) {
                    format!("Account ending in {}", &account[account.len() - 4..])
                } else {
                    "Account".into()
                },
            );
        }
        Ok(if name == id.as_str() {
            format::capital(&name)
        } else {
            name
        })
    }

    /// The decision a forecast about you is on: its words, then whom it is about.
    fn decision(&self, db: &Db, id: &EntityId) -> Result<Option<String>, String> {
        let found = advisor::situations::find(db, id.as_str()).map_err(|e| e.to_string())?;
        found
            .map(|s| Ok(format!("“{}” · {}", s.text, self.subject(db, &s.subject)?)))
            .transpose()
    }

    fn question(&self, template: &QuestionTemplateId) -> String {
        self.world
            .and_then(|w| w.schema.questions.get(template))
            .map(|t| t.text.trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| template.to_string())
    }
}

/// Only the first citation of a positive reply contributes to its delay.
fn reply_citation<'a>(q: &Question, s: &'a Settlement) -> Option<&'a str> {
    let (AnswerShape::Outcomes(names), Resolved::Value(Value::Text(outcome))) =
        (&q.answer, &s.found)
    else {
        return None;
    };
    if q.observer.as_deref() == Some(REPLY) && names.first() == Some(outcome) {
        return s.cites.first().map(|id| id.as_str());
    }
    None
}

/// One indexed lookup per distinct id in one statement, even for an export
/// larger than SQLite's host parameter limit. Never recover an erased delay.
fn citation_times(
    db: &Db,
    ledger: &Ledger,
    groups: &[usize],
) -> Result<BTreeMap<String, Time>, String> {
    let mut ids = BTreeSet::new();
    for &i in groups {
        let f = &ledger.forecasts()[i];
        ids.extend(
            ledger
                .settlements(&f.id)
                .iter()
                .filter_map(|s| reply_citation(&f.question, s)),
        );
    }
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let json = serde_json::to_string(&ids).map_err(|e| e.to_string())?;
    db.read_sql(|c| {
        let mut query = c.prepare(
            "SELECT id, at FROM observed WHERE erased = 0 AND id IN (SELECT value FROM json_each(?1))"
        )?;
        query.query_map([json], |r| Ok((r.get(0)?, Time(r.get(1)?))))?.collect()
    }).map_err(|e| e.0)
}

/// What a forecast asks, in words, without its subject.
pub(crate) fn asked(world: &World, question: &Question) -> String {
    if question.template.as_str() == advisor::situations::nudge::TEMPLATE {
        return NUDGE.to_owned();
    }
    let names = Names { world: Some(world) };
    names.question(&question.template)
}

pub(crate) fn said(d: &Distribution, answer: &AnswerShape) -> (Said, Option<f64>) {
    match (d, answer) {
        (Distribution::Outcomes(p), AnswerShape::Outcomes(names)) => {
            let first = names.first().and_then(|n| p.get(n)).copied().unwrap_or(0.0);
            (
                Said::Outcomes {
                    p: format::percent(first),
                },
                Some(first),
            )
        }
        (Distribution::Outcomes(p), _) => {
            let first = p.values().next().copied().unwrap_or(0.0);
            (
                Said::Outcomes {
                    p: format::percent(first),
                },
                Some(first),
            )
        }
        (Distribution::Decimal { unit, points }, _) => (
            Said::Decimal {
                lo: points[0].to_string(),
                hi: points[4].to_string(),
                unit: unit.clone(),
            },
            None,
        ),
        (Distribution::Quantiles { unit, points }, _) => {
            let near = |level: f64| {
                points
                    .iter()
                    .min_by(|a, b| (a.level - level).abs().total_cmp(&(b.level - level).abs()))
                    .map(|q| q.value)
                    .unwrap_or(0.0)
            };
            let unit = if unit.trim().is_empty() {
                "units".to_owned()
            } else {
                unit.clone()
            };
            (
                Said::Number {
                    lo: near(0.1),
                    hi: near(0.9),
                    unit,
                },
                None,
            )
        }
    }
}

/// What a value found reads as: the result mark and the words.
fn found(
    question: &Question,
    v: &Value,
    s: &Settlement,
    times: &BTreeMap<String, Time>,
) -> (&'static str, String) {
    match (&question.answer, v) {
        (AnswerShape::Outcomes(names), Value::Text(text)) => {
            if names.first() == Some(text) {
                let when = reply_citation(question, s)
                    .and_then(|id| times.get(id))
                    .map(|at| format!(", {}", format::span(at.since(question.opened))));
                (
                    "yes",
                    format!("{}{}", format::capital(text), when.unwrap_or_default()),
                )
            } else if question.observer.as_deref() == Some(REPLY) && text == "no" {
                ("silent", "No reply".into())
            } else {
                ("no", format::capital(text))
            }
        }
        (AnswerShape::Number { unit }, Value::Number(n)) => {
            ("value", format!("{n} {unit}").trim().to_owned())
        }
        (_, other) => ("value", other.to_string()),
    }
}

/// A time found, in words: `65 minutes`. `None` for any other value: the row's outcome is
/// then what the export writes.
fn time_found(question: &Question, v: &Value) -> Option<String> {
    let (AnswerShape::Number { unit }, Value::Number(n)) = (&question.answer, v) else {
        return None;
    };
    amount_words(*n, unit)
}

fn shown_loss(loss: &Loss, places: usize) -> String {
    match loss {
        Loss::Number(n) => format::score(*n, places),
        Loss::Decimal(d) => d.to_string(),
    }
}

// The row's said and observed values already carry the unit in the CSV, and `money` its own.
fn csv_loss(loss: &Loss) -> String {
    match loss {
        Loss::Number(n) => n.to_string(),
        Loss::Decimal(d) => d.amount.to_string(),
    }
}

/// The amounts behind a settled row, when the forecast is of money.
fn money(found: &Value, score: Option<&Loss>, best: &Option<(String, Loss)>) -> Option<Money> {
    let Value::Decimal(d) = found else {
        return None;
    };
    Some(Money {
        unit: d.unit.clone(),
        outcome: d.amount.to_string(),
        score: score.map(csv_loss),
        best: best.as_ref().map(|(name, loss)| BestScore {
            name: baseline_named(name),
            score: csv_loss(loss),
        }),
    })
}

fn best_note(best: &Option<(String, Loss)>) -> Option<String> {
    best.as_ref().map(|(name, value)| {
        format!(
            "best baseline {} ({})",
            shown_loss(value, 2),
            baseline_named(name)
        )
    })
}

/// Expand only the selected forecast groups, newest first. Corrections and
/// replaced resolutions are adjacent and never consume a separate page slot.
fn lines(
    ledger: &Ledger,
    shown: &[bool],
    groups: &[usize],
    db: &Db,
    now: Time,
    paged: bool,
    names: &Names,
) -> Result<Vec<Line>, String> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let times = citation_times(db, ledger, groups)?;
    let changes =
        crate::decision::feedback::changes(db, ledger, groups, now).map_err(|e| e.to_string())?;
    let mut subjects: BTreeMap<&EntityId, String> = BTreeMap::new();
    let mut out = Vec::with_capacity(groups.len());
    for &index in groups.iter().rev() {
        let f = &ledger.forecasts()[index];
        let question = &f.question;
        let yours = question.template.as_str() == advisor::situations::nudge::TEMPLATE;
        let text = if yours {
            NUDGE.to_owned()
        } else {
            let subject = match subjects.entry(&question.subject) {
                Entry::Occupied(name) => name.into_mut(),
                Entry::Vacant(new) => new.insert(names.subject(db, &question.subject)?),
            };
            format!("{subject}: {}", names.question(&question.template))
        };
        // Every row about you asks the same thing, so on the screen it names its decision.
        // The export and the agent read these rows without your words.
        let decision = if yours && paged {
            names.decision(db, &question.subject)?
        } else {
            None
        };
        // This is the forecast's calibration threshold, not a log of what
        // Compare displayed or whether the advisor recommended an action.
        let context = decision.or_else(|| {
            (shown.get(index) == Some(&false)
                && matches!(f.distribution, Distribution::Outcomes(_)))
            .then(|| "No outcome was clearly ahead when this was saved".to_owned())
        });
        let (said_view, p) = said(&f.distribution, &question.answer);
        let base = |result: &'static str, version: usize| LedgerRow {
            row_key: paged.then(|| format!("{index}.{version}")),
            text: text.clone(),
            context: context.clone(),
            about: yours.then_some("you"),
            said: said_view.clone(),
            due: question.due,
            result,
            reason: None,
            outcome: None,
            outcome_note: None,
            score: None,
            baseline: None,
            money: None,
            changed: None,
            correction: None,
            superseded: None,
        };
        let line = |row: LedgerRow, kind, score: Option<Loss>, best: Option<(String, Loss)>| Line {
            row,
            forecast: f.id.to_string(),
            template: question.template.clone(),
            subject: question.subject.clone(),
            p,
            due: question.due,
            score,
            best,
            found: None,
            kind,
        };
        match ledger.current(&f.id).map(|s| &s.found) {
            None => out.push(line(base("open", 0), "open", None, None)),
            Some(Resolved::Void(reason)) => {
                let mut row = base("void", 0);
                row.reason = Some(void_named(reason));
                out.push(line(row, "void", None, None));
            }
            Some(Resolved::Value(_)) => {
                let rows = ledger.settlements(&f.id);
                for (i, s) in rows.iter().enumerate().rev() {
                    let current = i + 1 == rows.len();
                    let score = ledger.score_of(&s.id);
                    let best = score.and_then(|s| best(&s.baselines));
                    let kind = match (current, s.replaces.is_some()) {
                        (false, _) => "superseded",
                        (true, true) => "correction",
                        (true, false) => "resolved",
                    };
                    let (mut row, exact) = match &s.found {
                        Resolved::Value(v) => {
                            let (result, outcome) = found(question, v, s, &times);
                            let mut row = base(result, i);
                            row.outcome = Some(time_found(question, v).unwrap_or(outcome.clone()));
                            row.score = Some(
                                score
                                    .map(|s| shown_loss(&s.value, 2))
                                    .unwrap_or_else(|| "not scored".into()),
                            );
                            row.baseline = best_note(&best);
                            row.money = money(v, score.map(|s| &s.value), &best);
                            (row, outcome)
                        }
                        Resolved::Void(reason) => {
                            let mut row = base("void", i);
                            row.reason = Some(format!(
                                "{}, replaced by the correction above",
                                void_named(reason)
                            ));
                            out.push(line(row, kind, None, None));
                            continue;
                        }
                    };
                    match kind {
                        "correction" => {
                            row.correction = Some(true);
                            row.outcome_note = Some(noted("found ", s.recorded_at));
                            row.changed = Some(if i > 0 && s.revises_evidence(&rows[i - 1]) {
                                "first reply updated, score unchanged".into()
                            } else {
                                "replaces the row below in every score".into()
                            });
                        }
                        "superseded" => {
                            row.superseded = Some(true);
                            row.outcome_note = Some(noted("first recorded ", s.recorded_at));
                            row.changed = Some("kept, no longer scored".into());
                        }
                        _ => row.changed = Some("none".into()),
                    }
                    if let Some(change) = changes.get(&s.id) {
                        row.changed = Some(match row.changed.as_deref() {
                            Some("none") | None => change.clone(),
                            Some(note) => format!("{note} · {change}"),
                        });
                    }
                    out.push(Line {
                        found: Some(exact),
                        ..line(row, kind, score.map(|s| s.value.clone()), best)
                    });
                }
            }
        }
    }
    Ok(out)
}

/// A forecast's row as it stands now, and the address that opens the Ledger at it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Placed {
    pub address: String,
    pub row: LedgerRow,
}

/// The rows of these forecasts, by forecast. A page counts from the oldest forecast, so an
/// address keeps leading to its row as the Ledger grows. The note on the confidence
/// threshold is left to the Ledger: it takes a pass over the whole history.
pub(crate) fn placed(
    db: &Db,
    ledger: &Ledger,
    ids: &BTreeSet<&ForecastId>,
    world: &World,
    now: Time,
) -> Result<BTreeMap<String, Placed>, String> {
    let live = history::live(ledger);
    let mut groups = vec![];
    let mut addresses = BTreeMap::new();
    for (newer, &index) in live.iter().rev().enumerate() {
        let id = &ledger.forecasts()[index].id;
        if ids.contains(id) {
            let through = live.len() - newer / PAGE_SIZE * PAGE_SIZE;
            addresses.insert(
                id.to_string(),
                format!("/ledger?through={through}&row={index}"),
            );
            groups.push(index);
        }
    }
    let names = Names { world: Some(world) };
    Ok(lines(ledger, &[], &groups, db, now, true, &names)?
        .into_iter()
        .filter(|line| line.kind != "superseded")
        .filter_map(|line| {
            let address = addresses.remove(&line.forecast)?;
            let row = line.row;
            Some((line.forecast, Placed { address, row }))
        })
        .collect())
}

fn noted(what: &str, at: Time) -> Words {
    Words::Parts(vec![what.into(), Part::At { at }])
}

/// `1 forecast`, `3 forecasts`.
fn forecasts(n: usize) -> String {
    format!(
        "{} {}",
        format::count(n),
        if n == 1 { "forecast" } else { "forecasts" }
    )
}

/// How a mean score compares with the best baseline's, lower being better, as the tile
/// shows both: to three places.
fn against(score: f64, baseline: f64) -> &'static str {
    let shown = |v: f64| (v * 1_000.0).round();
    match shown(score).total_cmp(&shown(baseline)) {
        std::cmp::Ordering::Less => "Better than",
        std::cmp::Ordering::Equal => "Level with",
        std::cmp::Ordering::Greater => "Worse than",
    }
}

fn tiles(history: &History) -> Tiles {
    if history.live.is_empty() {
        return Tiles { tiles: Vec::new() };
    }
    let s = &history.summary;
    let none = || "none yet".to_owned();
    Tiles {
        tiles: vec![
            Tile {
                label: "Open forecasts".into(),
                value: format::count(s.open),
                note: match s.next_due {
                    Some(due) => noted("next due ", due),
                    None => "none waiting for an answer".into(),
                },
            },
            Tile {
                label: format!("Scored, last {PERIOD_DAYS} days"),
                value: format::count(s.scored),
                note: Words::from(match (s.shadow, s.other) {
                    (0, 0) => "No results scored yet".into(),
                    (0, _) => "From decisions and other forecasts".into(),
                    (n, 0) => format!("{n} automatic"),
                    (n, m) => format!("{n} automatic · {m} other"),
                }),
            },
            Tile {
                label: "How close the forecasts were".into(),
                value: s.score.map(|v| format::score(v, 3)).unwrap_or_else(none),
                note: Words::from(match (s.score, &s.best_baseline) {
                    (Some(score), Some((name, value))) => format!(
                        "{} the simple estimate: {} scored {} · Brier score over {} with named \
                         outcomes, lower is better",
                        against(score, *value),
                        baseline_named(name),
                        format::score(*value, 3),
                        forecasts(s.compared),
                    ),
                    (Some(_), None) => format!(
                        "Brier score over {} with named outcomes, lower is better · no simple \
                         estimate on these forecasts",
                        forecasts(s.compared)
                    ),
                    (None, _) if s.scored == 0 => {
                        format!("Brier score · nothing scored in the last {PERIOD_DAYS} days")
                    }
                    (None, _) => format!(
                        "Brier score · no forecast with named outcomes scored in the last \
                         {PERIOD_DAYS} days"
                    ),
                }),
            },
            Tile {
                label: "How honest the percentages were".into(),
                value: s
                    .calibration_error
                    .map(|v| format::score(v, 2))
                    .unwrap_or_else(none),
                note: Words::from(match s.calibration_error {
                    Some(_) => {
                        let n = s.said_happened.len();
                        format!(
                            "Calibration error over the {} scored {} with two outcomes, lower \
                             is better",
                            format::count(n),
                            if n == 1 { "forecast" } else { "forecasts" }
                        )
                    }
                    None => "Calibration error · needs scored forecasts with two outcomes".into(),
                }),
            },
        ],
    }
}

fn bins(sample: impl Iterator<Item = (f64, bool)>, percent: fn(f64) -> f64) -> Vec<Bin> {
    let mut groups = [(0.0, 0usize, 0usize); 10];
    for (p, yes) in sample {
        let group = &mut groups[((p * 10.0).floor() as usize).min(9)];
        group.0 += p;
        group.1 += 1;
        group.2 += usize::from(yes);
    }
    groups
        .into_iter()
        .filter(|(_, n, _)| *n > 0)
        .map(|(sum, n, yes)| Bin {
            stated: percent(sum / n as f64),
            observed: percent(yes as f64 / n as f64),
            n,
        })
        .collect()
}

/// How many forecasts the reliability chart has, in how many bins.
fn scored(forecasts: usize, bins: usize) -> String {
    format!(
        "{} {}, {} {}",
        format::count(forecasts),
        if forecasts == 1 { "forecast" } else { "forecasts" },
        bins,
        if bins == 1 { "bin" } else { "bins" }
    )
}

/// All current live outcomes of forecasts with two outcomes, independent of page
/// and of the tiles' 30 days. Track only scored outcomes in the monthly view.
fn reliability(ledger: &Ledger, live: &[usize]) -> Reliability {
    let mut recent = calibration::Recent::default();
    let pairs = live.iter().rev().filter_map(|&index| {
        let f = &ledger.forecasts()[index];
        let current = ledger.current(&f.id)?;
        let Resolved::Value(value) = &current.found else {
            return None;
        };
        let (first, p) = binary(f)?;
        let yes = value.as_text() == Some(first);
        if let Some(score) = ledger.score_of(&current.id) {
            recent.add(f, score, p, yes);
        }
        Some((p, yes))
    });
    let bins = bins(pairs, |p| (p * 100.0).round());
    let tracks = recent.finish();
    if bins.is_empty() {
        return Reliability {
            tracks,
            note: "no scored forecast with two outcomes".into(),
            bins,
            caption: "Points appear once forecasts with two outcomes are scored.".into(),
        };
    }
    let n: usize = bins.iter().map(|b| b.n).sum();
    let list = |f: fn(&Bin) -> f64| {
        bins.iter()
            .map(|b| format!("{}%", f(b)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Reliability {
        tracks,
        note: scored(n, bins.len()),
        caption: format!(
            "A point on the diagonal means that stated probability came true that often. \
             Bins: {} observed for {} stated.",
            list(|b| b.observed),
            list(|b| b.stated)
        ),
        bins,
    }
}

/// The Ledger as of `now`. `stale` names the sources whose silence cannot settle yet.
pub fn view(db: &Db, now: Time, stale: &[String]) -> Result<LedgerView, String> {
    Cache::default().view(db, now, stale, Selection::Page(None))
}

impl Cache {
    pub(crate) fn view(
        &self,
        db: &Db,
        now: Time,
        stale: &[String],
        selection: Selection,
    ) -> Result<LedgerView, String> {
        let history = self.read(db, now)?;
        let total = history.live.len();
        let (groups, page) = match selection {
            Selection::Page(cursor) => {
                let through = cursor.unwrap_or(total).min(total);
                let groups = &history.live[through.saturating_sub(PAGE_SIZE)..through];
                (
                    groups,
                    Some(ForecastPage {
                        through,
                        total,
                        size: PAGE_SIZE,
                    }),
                )
            }
            Selection::All => (history.live.as_slice(), None),
        };
        let world = crate::wire::world(db).ok();
        let names = Names {
            world: world.as_ref(),
        };
        let (ledger, shown) = (&history.ledger, &history.shown);
        let screen = page.is_some();
        let lines = lines(ledger, shown, groups, db, now, screen, &names)?;
        let forecasts = Forecasts {
            guidance: if screen {
                guidance::for_page(db, now, &history, groups)?
            } else {
                None
            },
            page,
            rows: lines.into_iter().map(|l| l.row).collect(),
        };
        let mut view = render(&history, forecasts, db, stale);
        let Panel::Ready { data, .. } = &mut view.panels.reliability;
        for track in &mut data.tracks {
            track.question =
                format::capital(&names.question(&QuestionTemplateId::new(&track.question)));
        }
        view.panels.detection = Panel::ready(Detection {
            text: crate::decision::feedback::detection(db, now, screen)
                .map_err(|e| e.to_string())?,
        });
        view.panels.guesses = Panel::ready(guesses(db, ledger)?);
        Ok(view)
    }
}

/// Your own guesses, paired with the forecasts committed for their questions and scored
/// on the rows that stand now.
fn guesses(db: &Db, ledger: &Ledger) -> Result<Guesses, String> {
    let on = crate::settings::read(db.root()).is_ok_and(|s| s.own_guesses);
    let paired = advisor::situations::guess::paired(db, ledger).map_err(|e| e.to_string())?;
    let tally = scoring::guesses::tally(ledger, &paired);
    Ok(Guesses {
        on,
        scored: tally.scored,
        needed: scoring::guesses::ENOUGH,
        side_by_side: tally.side_by_side.map(|row| SideBySide {
            you: format::score(row.you, 3),
            simulation: format::score(row.simulation, 3),
            past_frequency: format::score(row.past_frequency, 3),
        }),
    })
}

fn render(history: &History, forecasts: Forecasts, db: &Db, stale: &[String]) -> LedgerView {
    let settings = std::fs::read_to_string(db.root().join(crate::folder::SETTINGS_FILE))
        .map(|text| {
            setting_lines(&text, |k| {
                k.starts_with("working_hours.") || k.starts_with("ledger.")
            })
        })
        .unwrap_or_default();
    let caveat = (!stale.is_empty() && !forecasts.rows.is_empty()).then(|| Caveat {
        kind: "stale",
        text: format!(
            "{} {} nothing new lately. A silence {} could have carried is not settled until {} up.",
            stale.join(", "),
            if stale.len() == 1 { "has" } else { "have" },
            if stale.len() == 1 { "it" } else { "they" },
            if stale.len() == 1 {
                "it catches"
            } else {
                "they catch"
            },
        ),
    });
    LedgerView {
        screen: "ledger",
        settings,
        panels: Panels {
            tiles: Panel::ready(tiles(history)),
            reliability: Panel::ready(history.reliability.clone()),
            forecasts: Panel::Ready {
                caveat,
                data: forecasts,
            },
            detection: Panel::ready(Detection::default()),
            judge: Panel::ready(Judge::default()),
            guesses: Panel::ready(Guesses::default()),
        },
    }
}

fn cell(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// The live ledger's rows as CSV: one line per row of the screen, with the committed
/// probability, the due time and the scores unrounded.
pub fn csv(db: &Db, now: Time) -> Result<String, String> {
    Cache::default().csv(db, now)
}

impl Cache {
    pub(crate) fn csv(&self, db: &Db, now: Time) -> Result<String, String> {
        let history = self.read(db, now)?;
        let world = crate::wire::world(db).ok();
        let names = Names {
            world: world.as_ref(),
        };
        let (ledger, shown) = (&history.ledger, &history.shown);
        let lines = lines(ledger, shown, &history.live, db, now, false, &names)?;
        Ok(csv_lines(lines))
    }
}

fn csv_lines(lines: Vec<Line>) -> String {
    let mut out = String::from(
        "forecast,question,subject,template,said,due,row,result,outcome,score,best_baseline,best_baseline_score,changed\n",
    );
    for l in lines {
        let said = match (&l.p, &l.row.said) {
            (Some(p), _) => p.to_string(),
            (None, Said::Decimal { lo, hi, unit }) => format!("{lo} to {hi} {unit}"),
            (None, Said::Number { lo, hi, unit }) => format!("{lo} to {hi} {unit}"),
            (None, Said::Outcomes { p }) => (p / 100.0).to_string(),
        };
        let outcome = match l.kind {
            "void" => l.row.reason.clone().unwrap_or_default(),
            _ => l.found.clone().unwrap_or_default(),
        };
        let fields = [
            l.forecast.clone(),
            l.row.text.clone(),
            l.subject.to_string(),
            l.template.to_string(),
            said,
            l.due.to_string(),
            l.kind.to_owned(),
            l.row.result.to_owned(),
            outcome,
            l.score.as_ref().map(csv_loss).unwrap_or_default(),
            l.best
                .as_ref()
                .map(|(n, _)| baseline_named(n))
                .unwrap_or_default(),
            l.best
                .as_ref()
                .map(|(_, v)| csv_loss(v))
                .unwrap_or_default(),
            l.row.changed.clone().unwrap_or_default(),
        ];
        out.push_str(&fields.iter().map(|f| cell(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{against, scored};

    // #272: a score worse than the simple estimate says so, at the places the tile shows.
    #[test]
    fn the_score_is_better_level_or_worse_than_the_simple_estimate_as_shown() {
        assert_eq!(against(0.109, 0.25), "Better than");
        assert_eq!(against(0.2024, 0.1992), "Worse than");
        assert_eq!(against(0.2004, 0.1996), "Level with", "both show 0.200");
    }

    // The asks walkthrough showed "1 forecasts, 1 bin" under Said versus happened.
    #[test]
    fn the_reliability_note_counts_one_forecast_and_one_bin_in_the_singular() {
        assert_eq!(scored(1, 1), "1 forecast, 1 bin");
        assert_eq!(scored(148, 5), "148 forecasts, 5 bins");
    }
}
