//! The plan of a run set: everything a run needs, fixed when the job is made and stored
//! with it, so a restart or a replay plays the same runs.

use std::collections::BTreeSet;

use forms::voice::{NORMAL_TIERS, NORMAL_WORDINGS, VOICE, WIDER_TIERS, WORDINGS};
use gateway::Tier;
use kernel::engine::{Frame, World};
use kernel::ledger::SetupKey;
use kernel::nouns::{BehaviourId, Choice, ChoiceTemplateId, QuestionTemplateId, Time, Value};
use kernel::questions::{AnswerShape, Question};
use kernel::schema::{AssumedRange, Grounding};
use serde::{Deserialize, Serialize};

use super::{Ask, Error, Lead};

/// Which world a run plays in: the one the pack declares, or one with the weakest input
/// at an end of its range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Variant {
    Base,
    WeakestLow,
    WeakestHigh,
}

impl Variant {
    pub fn name(self) -> &'static str {
        match self {
            Variant::Base => "base",
            Variant::WeakestLow => "weakest_low",
            Variant::WeakestHigh => "weakest_high",
        }
    }

    pub fn parse(text: &str) -> Option<Variant> {
        [Variant::Base, Variant::WeakestLow, Variant::WeakestHigh]
            .into_iter()
            .find(|v| v.name() == text)
    }
}

/// The weakest input the lead depends on: the assumed parameter you are least sure of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weakest {
    pub behaviour: BehaviourId,
    pub param: String,
    pub low: f64,
    pub best: f64,
    pub high: f64,
    pub sure: f64,
    /// Its name for the reader. [`Runner::shown`](super::Runner::shown) reads it from the
    /// card and the pack each time; no plan or result saves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<String>,
}

impl Weakest {
    pub fn name(&self) -> &str {
        self.measure.as_deref().unwrap_or(forms::assumed::UNNAMED)
    }
}

/// Starting values of the subject's assumed timing model. Capture only
/// numeric inputs, never source text or the rest of the subject's card.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    pub delay: f64,
    pub unit: String,
    pub chance: Option<f64>,
}

impl Timing {
    fn for_subject(world: &World, ask: &Ask, weakest: &Weakest) -> Option<Self> {
        let subject = world.entities.get(&ask.subject)?;
        let def = world.schema.behaviours.get(&weakest.behaviour)?;
        if def.kind != subject.kind || def.form != "stated_range" || weakest.param != "delay" {
            return None;
        }
        let input = def.params.get("delay")?;
        let delay = input.as_number().or_else(|| {
            let name = input.as_text()?;
            if !def.reads.iter().any(|r| r == name) {
                return None;
            }
            subject.stated.get(name)?.as_number()
        })?;
        Some(Self {
            delay,
            unit: def.params.get("unit")?.as_text()?.to_owned(),
            // Candidates each play at their own record's rate: none starts at the pack's.
            chance: if ask.candidates.is_empty() {
                def.params.get("chance").and_then(Value::as_number)
            } else {
                None
            },
        })
    }
}

/// A run set, planned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub ask: Ask,
    pub frame: Frame,
    /// The choices, filled for the subject, in the order asked.
    pub choices: Vec<Choice>,
    /// For each choice, the questions it opens that a run can answer.
    pub questions: Vec<Vec<Question>>,
    /// Questions a choice opens that nothing here can read in a run (a judged one, say).
    pub unread: Vec<QuestionTemplateId>,
    pub lead: Lead,
    pub weakest: Option<Weakest>,
    // A behaviour may read this subject's numeric input instead of a pack constant.
    // Old plans keep their original pack-wide variant semantics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject_input: Option<String>,
    // A saved comparison must never borrow a newer estimate from a live card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<Timing>,
    /// Wordings of the voice prompt, and the model tiers, each run draws from.
    pub wordings: usize,
    pub tiers: Vec<Tier>,
}

impl Plan {
    /// Plan `ask` in `world`, cut at `now`. `model` names the model the voices speak
    /// through, for the set-up key, when there is one.
    pub fn new(world: &World, ask: &Ask, model: Option<String>, now: Time) -> Result<Plan, Error> {
        Self::with_estimate(world, ask, model, now, None)
    }

    pub(super) fn with_estimate(
        world: &World,
        ask: &Ask,
        model: Option<String>,
        now: Time,
        estimate: Option<&AssumedRange>,
    ) -> Result<Plan, Error> {
        let bad = |why: String| Err(Error::Invalid(why));
        let Some(subject) = world.entities.get(&ask.subject) else {
            return bad(format!("{} is not in the world", ask.subject));
        };
        if ask.choices.is_empty() {
            return bad("a run set compares at least one choice".into());
        }
        if ask.runs.first == 0 || ask.runs.max < ask.runs.first || ask.runs.max > super::MAX_RUNS {
            return bad(format!(
                "runs per choice: at least one first, and never more than {}",
                super::MAX_RUNS
            ));
        }
        if ask.as_of > now {
            return bad("the as-of time is after now".into());
        }
        if !ask.candidates.is_empty() && ask.candidates.len() != ask.choices.len() {
            return bad("each choice names the person it asks, or none does".into());
        }
        if ask
            .candidates
            .iter()
            .any(|c| !(0.0..=1.0).contains(&c.rate))
        {
            return bad("a reply rate is a share from 0 to 1".into());
        }
        let schema = &world.schema;
        let mut choices = Vec::new();
        let mut questions = Vec::new();
        let mut unread = BTreeSet::new();
        for (i, id) in ask.choices.iter().enumerate() {
            let who = ask.candidates.get(i).map_or(&ask.subject, |c| &c.subject);
            let Some(entity) = world.entities.get(who) else {
                return bad(format!("{who} is not in the world"));
            };
            let Some(template) = schema.choices.get(id) else {
                return bad(format!("no choice {id}"));
            };
            if template.for_kind != entity.kind {
                return bad(format!("{id} is not a choice for one {}", entity.kind));
            }
            choices.push(template.fill(who.clone()));
            let mut opened = Vec::new();
            for q in &template.opens {
                let Some(qt) = schema.questions.get(q) else {
                    return bad(format!("{id} opens {q}, which no pack declares"));
                };
                let question = qt.fill(who.clone(), ask.as_of, Vec::new());
                if question.predicate_observer().is_some() {
                    opened.push(question);
                } else {
                    unread.insert(q.clone());
                }
            }
            questions.push(opened);
        }

        let lead = match &ask.lead {
            Some(lead) => lead.clone(),
            None => default_lead(&questions)
                .ok_or_else(|| Error::Invalid("no question with outcomes is opened by every choice and read in a run: name the lead".into()))?,
        };
        let names = outcomes_of(&questions, &lead.question);
        if !questions
            .iter()
            .all(|qs| qs.iter().any(|q| q.template == lead.question))
        {
            return bad(format!("not every choice opens {}", lead.question));
        }
        if !names.contains(&lead.outcome) {
            return bad(format!(
                "{} is not an outcome of {}",
                lead.outcome, lead.question
            ));
        }
        for key in ask.weights.keys() {
            let Some((template, outcome)) = key.rsplit_once('/') else {
                return bad(format!("a weight is keyed `template/outcome`, not `{key}`"));
            };
            let template = QuestionTemplateId::new(template);
            if !outcomes_of(&questions, &template)
                .iter()
                .any(|n| n == outcome)
            {
                return bad(format!("no choice opens a question with outcome `{key}`"));
            }
        }
        if ask.weights.values().any(|w| !w.is_finite() || *w < 0.0) {
            return bad("weights are numbers of 0 or more".into());
        }

        let horizon = match ask.horizon {
            Some(h) => h,
            None => questions
                .iter()
                .flatten()
                .map(|q| q.due)
                .max()
                .unwrap_or(ask.as_of),
        };
        if horizon < ask.as_of {
            return bad("the horizon is before the as-of time".into());
        }

        let (wordings, tiers) = if ask.wider {
            (WORDINGS, WIDER_TIERS.to_vec())
        } else {
            (NORMAL_WORDINGS, NORMAL_TIERS.to_vec())
        };
        // The lead is read by its predicate in every run: no named observer settles it.
        let mut setup = SetupKey::for_template(schema, &lead.question, &[], None, None)
            .map_err(Error::Invalid)?;
        let voiced = setup.behaviours.iter().any(|b| b.form == VOICE.form);
        if voiced {
            setup.model = model;
            setup.prompts = Some(format!("{}@{} x{wordings}", VOICE.form, VOICE.version));
        }
        let (weakest, subject_input) = weakest(world, &setup, subject, estimate)
            .map_or((None, None), |(w, attr)| (Some(w), attr));
        Ok(Plan {
            frame: Frame {
                as_of: ask.as_of,
                recorded_at: now,
                horizon,
                seed: ask.seed,
                setup,
            },
            ask: ask.clone(),
            choices,
            questions,
            unread: unread.into_iter().collect(),
            lead,
            timing: weakest
                .as_ref()
                .and_then(|input| Timing::for_subject(world, ask, input)),
            weakest,
            subject_input,
            wordings,
            tiers,
        })
    }

    /// The world a variant plays in.
    pub fn world(&self, base: &World, variant: Variant) -> World {
        let mut world = base.clone();
        if let Some(w) = &self.weakest {
            let value = match variant {
                Variant::Base if self.subject_input.is_some() => w.best,
                Variant::Base => return world,
                Variant::WeakestLow => w.low,
                Variant::WeakestHigh => w.high,
            };
            if let Some(attr) = &self.subject_input {
                if let Some(entity) = world.entities.get_mut(&self.ask.subject) {
                    entity.stated.insert(attr.clone(), Value::Number(value));
                }
            } else if let Some(def) = world.schema.behaviours.get_mut(&w.behaviour) {
                def.params.insert(w.param.clone(), Value::Number(value));
            }
        }
        world
    }

    /// The world choice `i` plays in, in a variant: when the choice asks a candidate, the
    /// `chance` of each behaviour of their kind that the lead depends on is their reply
    /// rate. A run asks only that candidate, so no one else's reply is changed by it.
    pub fn world_for(&self, base: &World, variant: Variant, i: usize) -> World {
        let mut world = self.world(base, variant);
        let Some(c) = self.ask.candidates.get(i) else {
            return world;
        };
        let Some(kind) = world.entities.get(&c.subject).map(|e| e.kind.clone()) else {
            return world;
        };
        for b in &self.frame.setup.behaviours {
            if let Some(def) = world.schema.behaviours.get_mut(&b.behaviour)
                && def.kind == kind
                && def.params.contains_key("chance")
            {
                def.params
                    .insert("chance".to_owned(), Value::Number(c.rate));
            }
        }
        world
    }

    /// What choice `i` is called in what the run set shows: its template, or
    /// `template@person` when the choices ask different people.
    pub fn name(&self, i: usize) -> ChoiceTemplateId {
        let c = &self.choices[i];
        if self.ask.candidates.is_empty() {
            c.template.clone()
        } else {
            super::candidate_choice(&c.template, &c.subject)
        }
    }

    /// The variants this plan plays: the base, and both ends of the weakest input.
    pub fn variants(&self) -> Vec<Variant> {
        match self.weakest {
            Some(_) => vec![Variant::Base, Variant::WeakestLow, Variant::WeakestHigh],
            None => vec![Variant::Base],
        }
    }

    /// The weights the ranking uses.
    pub fn weights(&self) -> Vec<(QuestionTemplateId, String, f64)> {
        if self.ask.weights.is_empty() {
            return vec![(self.lead.question.clone(), self.lead.outcome.clone(), 1.0)];
        }
        self.ask
            .weights
            .iter()
            .filter_map(|(k, w)| {
                let (t, o) = k.rsplit_once('/')?;
                Some((QuestionTemplateId::new(t), o.to_owned(), *w))
            })
            .collect()
    }
}

/// The named outcomes of a question, as any choice opens it.
pub(crate) fn outcomes_of(
    questions: &[Vec<Question>],
    template: &QuestionTemplateId,
) -> Vec<String> {
    questions
        .iter()
        .flatten()
        .find(|q| q.template == *template)
        .and_then(|q| match &q.answer {
            AnswerShape::Outcomes(names) => Some(names.clone()),
            AnswerShape::Number { .. } => None,
        })
        .unwrap_or_default()
}

fn default_lead(questions: &[Vec<Question>]) -> Option<Lead> {
    let first = questions.first()?;
    first.iter().find_map(|q| {
        let AnswerShape::Outcomes(names) = &q.answer else {
            return None;
        };
        let everywhere = questions
            .iter()
            .all(|qs| qs.iter().any(|o| o.template == q.template));
        if !everywhere {
            return None;
        }
        Some(Lead {
            question: q.template.clone(),
            outcome: names.first()?.clone(),
        })
    })
}

/// The assumed parameter the lead depends on that you are least sure of; the first by
/// name on a tie.
fn weakest(
    world: &World,
    setup: &SetupKey,
    subject: &kernel::nouns::Entity,
    estimate: Option<&AssumedRange>,
) -> Option<(Weakest, Option<String>)> {
    setup
        .behaviours
        .iter()
        .filter(|b| b.class == Grounding::Assumed)
        .filter_map(|b| {
            let def = world.schema.behaviours.get(&b.behaviour)?;
            let range = def.assumed.as_ref()?;
            let attr = def
                .params
                .get(&range.param)
                .and_then(Value::as_text)
                .filter(|a| def.kind == subject.kind && def.reads.iter().any(|r| r == a))
                .and_then(|a| Some((a, subject.stated.get(a)?.as_number()?)));
            // Intake's param is the user's description (e.g. hours per upload).
            // Match the declared estimate operand, never that display label.
            let bounds = estimate
                .filter(|r| attr == Some(("estimate", r.best)))
                .unwrap_or(range);
            Some((
                Weakest {
                    behaviour: def.behaviour.clone(),
                    param: range.param.clone(),
                    low: bounds.low,
                    best: attr.map_or(range.best, |(_, v)| v),
                    high: bounds.high,
                    sure: bounds.sure,
                    measure: None,
                },
                attr.map(|(name, _)| name.to_owned()),
            ))
        })
        .min_by(|(a, _), (b, _)| {
            a.sure
                .total_cmp(&b.sure)
                .then_with(|| a.behaviour.cmp(&b.behaviour))
        })
}
