//! Ranking and the recommendation gate (Builds 7 to 10; design §02 "A pick only when it
//! is earned", §08 "Recommendations and delivery", §15 "Reading causes off history").
//!
//! The run set of package 4.1 ranks the choices on the situation's weights and says
//! what would flip the lead. From it, the gate decides what is shown:
//!
//! - **Held back**: no scored record under this set-up, or the weakest input is assumed
//!   and flipping it changes the lead.
//! - **No pick**: a scored record exists, and the top paired gap is unresolved, or the
//!   record is under 30 scored forecasts or does not beat its baselines, or doubling one
//!   weight changes the lead, or behavioural predictions about a person in it may not be
//!   shown (package 3.5).
//! - **Recommended**: 30 or more scored forecasts under this set-up that beat their
//!   baselines; a positive 99% paired gap at a scheduled look; and the lead survives doubling any one weight.
//!
//! A gap between two choices is labelled untested until choices of both types have a
//! settled record of their own: the gap is read off history that was not an experiment.

use std::collections::BTreeSet;

use kernel::nouns::ChoiceTemplateId;
use scoring::ledger::{Ledger, TrackRecord};
use serde::{Deserialize, Serialize};

use crate::runs::{Plan, Shown};

/// Scored forecasts under the set-up that a pick needs.
pub const RECORD: usize = 30;

/// What is shown of the choices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shown", rename_all = "snake_case")]
pub enum Verdict {
    Recommended {
        choice: ChoiceTemplateId,
        why: String,
    },
    NoPick {
        why: String,
    },
    HeldBack {
        why: String,
    },
}

impl Verdict {
    pub fn name(&self) -> &'static str {
        match self {
            Verdict::Recommended { .. } => "recommended",
            Verdict::NoPick { .. } => "no_pick",
            Verdict::HeldBack { .. } => "held_back",
        }
    }

    pub fn why(&self) -> &str {
        match self {
            Verdict::Recommended { why, .. }
            | Verdict::NoPick { why }
            | Verdict::HeldBack { why } => why,
        }
    }

    pub fn pick(&self) -> Option<&ChoiceTemplateId> {
        match self {
            Verdict::Recommended { choice, .. } => Some(choice),
            _ => None,
        }
    }
}

/// The record under the set-up of the question the choices are ranked on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub setup: String,
    /// Live forecasts scored under it.
    pub scored: usize,
    /// Scored forecasts that carry all three baselines.
    pub compared: usize,
    pub beats_baselines: bool,
}

impl Record {
    pub fn of(setup: &str, t: Option<&TrackRecord>) -> Record {
        match t {
            Some(t) => Record {
                setup: setup.to_owned(),
                scored: t.scored,
                compared: t.compared,
                beats_baselines: t.beats_baselines,
            },
            None => Record {
                setup: setup.to_owned(),
                ..Record::default()
            },
        }
    }

    /// The record a run set is judged by.
    pub fn under(plan: &Plan, ledger: &Ledger) -> Record {
        Record::least(plan.setups().map(|setup| {
            let setup = setup.digest();
            Record::of(&setup, ledger.track_record(&setup).as_ref())
        }))
    }

    /// One record for choices ranked on more than one question, a person's and a team's
    /// (issue #197): a pick needs the record of each, so it is the least of them.
    pub fn least(records: impl IntoIterator<Item = Record>) -> Record {
        records
            .into_iter()
            .reduce(|a, b| Record {
                setup: a.setup,
                scored: a.scored.min(b.scored),
                compared: a.compared.min(b.compared),
                beats_baselines: a.beats_baselines && b.beats_baselines,
            })
            .unwrap_or_default()
    }
}

/// Decide what is shown. `withheld` says why behavioural predictions about a person in
/// the situation may not be shown, if they may not.
pub fn verdict(shown: &Shown, record: &Record, withheld: Option<&str>) -> Verdict {
    if record.scored == 0 {
        return Verdict::HeldBack {
            why: "no scored record under this set-up yet".into(),
        };
    }
    let s = &shown.sensitivity;
    if let Some(w) = &s.weakest {
        for (end, flip) in [("low", &s.low), ("high", &s.high)] {
            if let Some(f) = flip
                && f.flips
            {
                return Verdict::HeldBack {
                    why: format!(
                        "the weakest input, {}, is assumed, and at the {end} end of its \
                         range ({}) {} would lead instead",
                        w.name(),
                        f.value,
                        f.leader.as_ref().map_or("no choice", |c| c.as_str())
                    ),
                };
            }
        }
    }
    if let Some(why) = withheld {
        return Verdict::NoPick {
            why: format!("behavioural predictions may not be shown: {why}"),
        };
    }
    let Some(leader) = &shown.leader else {
        return Verdict::NoPick {
            why: "no run has ended yet".into(),
        };
    };
    let Some(pair) = shown.order.as_ref().filter(|o| {
        !shown.partial
            && shown.state == "done"
            && crate::runs::scheduled(o.pairs)
            && o.pairs == shown.runs.per_choice
            && &o.leader == leader
            && o.runner_up != o.leader
            && shown.choices.iter().any(|c| c.choice == o.leader)
            && shown.choices.iter().any(|c| c.choice == o.runner_up)
    }) else {
        return Verdict::NoPick {
            why: "A complete paired comparison at a scheduled run count is needed.".into(),
        };
    };
    if !pair.clear() {
        return Verdict::NoPick {
            why: if pair.identical {
                format!(
                    "The top two choices scored the same in all {} paired runs.",
                    pair.pairs
                )
            } else {
                "The 99% interval for the paired score difference includes zero.".into()
            },
        };
    }
    if record.compared < RECORD || !record.beats_baselines {
        return Verdict::NoPick {
            why: if record.compared < RECORD {
                format!(
                    "{} scored forecasts under this set-up; a pick needs {RECORD} that beat \
                     their baselines",
                    record.compared
                )
            } else {
                format!(
                    "the {} scored forecasts under this set-up do not beat their baselines",
                    record.compared
                )
            },
        };
    }
    if !s.survives_weights {
        let flips = s
            .weights
            .iter()
            .find(|w| w.flips)
            .map_or_else(|| "one weight".to_owned(), |w| w.weight.clone());
        return Verdict::NoPick {
            why: format!("doubling the weight on {flips} changes the lead"),
        };
    }
    Verdict::Recommended {
        choice: leader.clone(),
        why: format!(
            "{} scored forecasts under this set-up beat their baselines. The 99% paired interval favors this choice over the runner-up. Doubling any one weight preserves the lead.",
            record.compared
        ),
    }
}

/// Each doubled weight that puts another choice in the lead.
fn weight_lines(shown: &Shown) -> Vec<String> {
    let s = &shown.sensitivity;
    s.weights
        .iter()
        .filter(|w| w.flips)
        .map(|w| {
            format!(
                "doubling the weight on {} puts {} in the lead",
                w.weight,
                w.leader.as_ref().map_or("no choice", |c| c.as_str())
            )
        })
        .collect()
}

/// What would change the ranking that no evidence settles, beside the list of what the
/// decision is missing (#299): a doubled weight that flips the lead, and whether there is
/// a clear lead at all. None when there is neither.
pub fn ranking_line(shown: &Shown) -> Option<String> {
    let lines = weight_lines(shown);
    if let Some(pair) = &shown.order
        && !pair.clear()
    {
        let s = &shown.sensitivity;
        let input = [&s.low, &s.high].into_iter().flatten().any(|f| f.flips);
        let detail = if !lines.is_empty() {
            format!(
                " In a separate sensitivity check, {}.",
                lines.join(". In another, ")
            )
        } else if input {
            String::new()
        } else {
            " Check whether the choices would actually change the outcome you care about.".into()
        };
        return Some(format!(
            "There is no clear lead after {} paired runs.{detail}",
            pair.pairs
        ));
    }
    (!lines.is_empty()).then(|| lines.join("; "))
}

/// What change would flip the lead, in one line.
pub fn sensitivity(shown: &Shown) -> String {
    let s = &shown.sensitivity;
    let mut lines = weight_lines(shown);
    if let Some(w) = &s.weakest {
        for f in [&s.low, &s.high].into_iter().flatten().filter(|f| f.flips) {
            lines.push(format!(
                "if {} were {} instead of {}, {} would lead",
                w.name(),
                f.value,
                w.best,
                f.leader.as_ref().map_or("no choice", |c| c.as_str())
            ));
        }
    }
    if let Some(pair) = &shown.order
        && !pair.clear()
    {
        let detail = if lines.is_empty() {
            "Check whether the choices would actually change the outcome you care about.".to_owned()
        } else {
            format!(
                "In a separate sensitivity check, {}.",
                lines.join(". In another, ")
            )
        };
        return format!(
            "There is no clear lead after {} paired runs. {detail}",
            pair.pairs
        );
    }
    if lines.is_empty() {
        return match &s.weakest {
            Some(w) => format!(
                "nothing tried changes the lead: no doubled weight, and neither end of the \
                 range of {}",
                w.name()
            ),
            None => "nothing tried changes the lead: no doubled weight".into(),
        };
    }
    lines.join("; ")
}

/// The gap between the leading choice and another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gap {
    pub lead: ChoiceTemplateId,
    pub other: ChoiceTemplateId,
    /// The lead share's difference, as shown.
    pub gap: f64,
    pub untested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The gaps between the leading choice and each other, each labelled untested unless
/// choices of both types have a settled record of their own.
pub fn gaps(shown: &Shown, settled: &BTreeSet<ChoiceTemplateId>) -> Vec<Gap> {
    let Some(leader) = &shown.leader else {
        return Vec::new();
    };
    let Some(lead) = shown.choices.iter().find(|c| c.choice == *leader) else {
        return Vec::new();
    };
    shown
        .choices
        .iter()
        .filter(|c| c.choice != *leader)
        .map(|c| {
            let missing: Vec<&ChoiceTemplateId> = [leader, &c.choice]
                .into_iter()
                .filter(|t| !settled.contains(*t))
                .collect();
            Gap {
                lead: leader.clone(),
                other: c.choice.clone(),
                gap: lead.lead.share - c.lead.share,
                untested: !missing.is_empty(),
                why: (!missing.is_empty()).then(|| {
                    format!(
                        "untested: no settled record yet for choices of type {}",
                        missing
                            .iter()
                            .map(|t| t.as_str())
                            .collect::<Vec<_>>()
                            .join(" or ")
                    )
                }),
            }
        })
        .collect()
}
