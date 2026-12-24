//! The plan of a run set: everything a run needs, fixed when the job is made and stored
//! with it, so a restart or a replay plays the same runs.

use std::collections::BTreeSet;

use forms::voice::{NORMAL_TIERS, NORMAL_WORDINGS, VOICE, WIDER_TIERS, WORDINGS};
use gateway::Tier;
use kernel::engine::{Frame, World};
use kernel::ledger::{BehaviourKey, SetupKey};
use kernel::nouns::{
    BehaviourId, Change, Choice, ChoiceTemplateId, Entity, EventType, Inject, QuestionTemplateId,
    Time, Value,
};
use kernel::questions::{AnswerShape, Predicate, Question, time_unit};
use kernel::schema::{AssumedRange, BehaviourDef, Grounding, Target};
use scoring::own::Answers;
use serde::{Deserialize, Serialize};

use super::{Ask, Error, Lead};
use crate::futures::Future;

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

/// An outcome one stated chance alone decides (#267), worked out from what you stated
/// when the run set was planned, so it is the same for every seed. The question reads
/// only the event of one assumed stated range that states a chance, played for the
/// choice's subject; nothing in a run triggers it but the choice, which puts in one
/// trigger or none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stated {
    pub choice: usize,
    pub question: QuestionTemplateId,
    /// The outcome its event settles, and the one when none comes in the window.
    pub hit: String,
    pub miss: String,
    /// The share of runs its event follows the choice at all: none when the choice puts
    /// in nothing it answers.
    pub follows: f64,
    /// The share of those events inside the question's window.
    pub inside: f64,
}

impl Stated {
    /// The figure for one outcome of the question.
    pub fn share(&self, outcome: &str) -> f64 {
        let hit = self.follows * self.inside;
        if outcome == self.hit {
            hit
        } else if outcome == self.miss {
            1.0 - hit
        } else {
            0.0
        }
    }
}

/// How long the event of that same stated range takes, for a question that asks it, in the
/// question's unit: 10%, 50% and 90% of the events in the window come within these. Read off
/// the few runs that answered, the median could be hours from your own best guess.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatedTime {
    pub choice: usize,
    pub question: QuestionTemplateId,
    pub low: f64,
    pub median: f64,
    pub high: f64,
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
    /// The set-up of each other question a choice is ranked on, when the choices ask a
    /// person and a team (issue #197). The lead's is in the frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<SetupKey>,
    pub weakest: Option<Weakest>,
    // A behaviour may read this subject's numeric input instead of a pack constant.
    // Old plans keep their original pack-wide variant semantics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject_input: Option<String>,
    // A saved comparison must never borrow a newer estimate from a live card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<Timing>,
    /// What the subject's own answers to you gave in place of the pack's starting chance
    /// and delay, counted when the run set was planned. Every run plays it, and so does the
    /// future these choices are played under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<Answers>,
    /// The outcomes of the base world one stated chance alone decides. Older plans have
    /// none, and keep their shares of runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stated: Vec<Stated>,
    /// The times that range decides, worked out with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stated_times: Vec<StatedTime>,
    /// The future these choices are played under (issue 258), when they are: its settings
    /// are in the world, and its events in every choice. Such a plan plays no sensitivity
    /// runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub future: Option<Future>,
    /// Wordings of the voice prompt, and the model tiers, each run draws from.
    pub wordings: usize,
    pub tiers: Vec<Tier>,
}

impl Plan {
    /// Plan `ask` in `world`, cut at `now`. `model` names the model the voices speak
    /// through, for the set-up key, when there is one.
    pub fn new(world: &World, ask: &Ask, model: Option<String>, now: Time) -> Result<Plan, Error> {
        Self::with_estimate(world, ask, model, now, None, None)
    }

    /// `estimate` is the range you gave for the subject, and `answers` what their own
    /// answers to you show.
    pub(super) fn with_estimate(
        world: &World,
        ask: &Ask,
        model: Option<String>,
        now: Time,
        estimate: Option<&AssumedRange>,
        answers: Option<Answers>,
    ) -> Result<Plan, Error> {
        let theirs = answers.as_ref().map(|a| a.world(world));
        let world = theirs.as_ref().unwrap_or(world);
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
            return bad("each choice names whom it asks, or none does".into());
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
            let own = ask.candidates.get(i).and_then(|c| c.question.as_ref());
            let opens = match own {
                Some(q) if !template.opens.contains(q) => std::slice::from_ref(q),
                _ => &template.opens[..],
            };
            for q in opens {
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
        let mut also: Vec<&QuestionTemplateId> = Vec::new();
        for (i, qs) in questions.iter().enumerate() {
            let ranked = ranked(ask, &lead, i);
            if !qs.iter().any(|q| q.template == *ranked) {
                return bad(format!("not every choice opens {ranked}"));
            }
            if !outcomes_of(&questions, ranked).contains(&lead.outcome) {
                return bad(format!("{} is not an outcome of {ranked}", lead.outcome));
            }
            if *ranked != lead.question && !also.contains(&ranked) {
                also.push(ranked);
            }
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
        let setup_of = |question: &QuestionTemplateId| {
            let mut setup = SetupKey::for_template(schema, question, &[], None, None)
                .map_err(Error::Invalid)?;
            if setup.behaviours.iter().any(|b| b.form == VOICE.form) {
                setup.model = model.clone();
                setup.prompts = Some(format!("{}@{} x{wordings}", VOICE.form, VOICE.version));
            }
            Ok::<_, Error>(setup)
        };
        let setup = setup_of(&lead.question)?;
        let also = also
            .into_iter()
            .map(setup_of)
            .collect::<Result<Vec<_>, _>>()?;
        let behaviours = std::iter::once(&setup)
            .chain(&also)
            .flat_map(|k| &k.behaviours);
        let (weakest, subject_input) = weakest(world, behaviours, subject, estimate)
            .map_or((None, None), |(w, attr)| (Some(w), attr));
        let mut plan = Plan {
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
            also,
            timing: weakest
                .as_ref()
                .and_then(|input| Timing::for_subject(world, ask, input)),
            answers,
            weakest,
            subject_input,
            stated: Vec::new(),
            stated_times: Vec::new(),
            future: None,
            wordings,
            tiers,
        };
        plan.work_out(world);
        Ok(plan)
    }

    /// The figure for question `template` of choice `i`, when one stated chance alone
    /// decides it.
    pub fn stated(&self, i: usize, template: &QuestionTemplateId) -> Option<&Stated> {
        self.stated
            .iter()
            .find(|s| s.choice == i && s.question == *template)
    }

    /// The same for a question that asks how long.
    pub fn stated_time(&self, i: usize, template: &QuestionTemplateId) -> Option<&StatedTime> {
        self.stated_times
            .iter()
            .find(|s| s.choice == i && s.question == *template)
    }

    /// Each outcome and time of the base world one stated range alone decides (#267).
    /// Candidates each play at their own record's rate, a measured one, so none of theirs is.
    fn work_out(&mut self, world: &World) {
        (self.stated, self.stated_times) = (Vec::new(), Vec::new());
        if !self.ask.candidates.is_empty() {
            return;
        }
        let world = self.world(world, Variant::Base);
        for (i, (choice, questions)) in self.choices.iter().zip(&self.questions).enumerate() {
            for question in questions {
                let Some(only) = alone(&world, &self.frame, choice, question) else {
                    continue;
                };
                self.stated.extend(only.outcome(i, question));
                self.stated_times.extend(only.time(i, question));
            }
        }
    }

    /// The world a variant plays in: under the plan's future, with its settings.
    pub fn world(&self, base: &World, variant: Variant) -> World {
        let mut world = match &self.answers {
            Some(a) => a.world(base),
            None => base.clone(),
        };
        if let Some(w) = &self.weakest {
            let value = match variant {
                Variant::Base if self.subject_input.is_some() => Some(w.best),
                Variant::Base => None,
                Variant::WeakestLow => Some(w.low),
                Variant::WeakestHigh => Some(w.high),
            };
            if let Some(value) = value {
                if let Some(attr) = &self.subject_input {
                    if let Some(entity) = world.entities.get_mut(&self.ask.subject) {
                        entity.stated.insert(attr.clone(), Value::Number(value));
                    }
                } else if let Some(def) = world.schema.behaviours.get_mut(&w.behaviour) {
                    def.params.insert(w.param.clone(), Value::Number(value));
                }
            }
        }
        self.settle_future(&mut world);
        world
    }

    /// Put the future's settings in a world, for every entity of its kind. Last, so a
    /// fitted record of one's own does not take them back.
    pub(super) fn settle_future(&self, world: &mut World) {
        for s in self.future.iter().flat_map(Future::settings) {
            if let Some(def) = world.schema.behaviours.get_mut(&s.behaviour) {
                def.params.insert(s.input.to_string(), s.value.clone());
            }
        }
    }

    /// These choices played under a future (issue 258): the same frame, seed, inputs and
    /// run counts, with the future's settings in the world and its events put in after
    /// each choice's own. Refused, with the reason, when the future is not for the
    /// subject's kind or names a change its pack does not allow.
    pub fn under(&self, world: &World, future: &Future) -> Result<Plan, Error> {
        let bad = |why: String| Err(Error::Invalid(why));
        if self.future.is_some() {
            return bad("choices played under a future are not played under another".into());
        }
        if !self.ask.candidates.is_empty() {
            return bad(
                "choices that ask different people or teams are not played under a future".into(),
            );
        }
        let Some(subject) = world.entities.get(&self.ask.subject) else {
            return bad(format!("{} is not in the world", self.ask.subject));
        };
        if future.for_kind != subject.kind {
            return bad(format!(
                "{} is a future for one {}, and {} is a {}",
                future.future, future.for_kind, subject.id, subject.kind
            ));
        }
        crate::futures::allowed(future, &world.schema).map_err(Error::Invalid)?;
        let mut plan = self.clone();
        let events: Vec<Inject> = future.injects().cloned().collect();
        if !events.is_empty() {
            for choice in &mut plan.choices {
                choice.change = match std::mem::replace(&mut choice.change, Change::Nothing) {
                    Change::Nothing => Change::Inject(events.clone()),
                    Change::Inject(mut own) => {
                        own.extend(events.iter().cloned());
                        Change::Inject(own)
                    }
                    Change::Set(_) => {
                        return bad(format!(
                            "{} sets an input, so the events of {} cannot be put in beside it",
                            choice.template, future.future
                        ));
                    }
                };
            }
        }
        plan.future = Some(future.clone());
        plan.work_out(world);
        Ok(plan)
    }

    /// The set-up of every question the choices are ranked on, the lead's first.
    pub fn setups(&self) -> impl Iterator<Item = &SetupKey> {
        std::iter::once(&self.frame.setup).chain(&self.also)
    }

    /// Every behaviour an answer the choices are ranked on can depend on.
    pub fn behaviours(&self) -> impl Iterator<Item = &BehaviourKey> {
        self.setups().flat_map(|k| &k.behaviours)
    }

    /// The question choice `i` is ranked on: the lead's, or its candidate's own.
    pub fn ranked(&self, i: usize) -> &QuestionTemplateId {
        ranked(&self.ask, &self.lead, i)
    }

    /// The world choice `i` plays in, in a variant: when the choice asks a candidate, the
    /// `chance` of each behaviour of their kind that the ranking depends on is their reply
    /// rate. A run asks only that candidate, so no one else's reply is changed by it.
    pub fn world_for(&self, base: &World, variant: Variant, i: usize) -> World {
        let mut world = self.world(base, variant);
        let Some(c) = self.ask.candidates.get(i) else {
            return world;
        };
        let Some(kind) = world.entities.get(&c.subject).map(|e| e.kind.clone()) else {
            return world;
        };
        for b in self.behaviours() {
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
    /// `template@entity` when the choices ask different people or teams.
    pub fn name(&self, i: usize) -> ChoiceTemplateId {
        let c = &self.choices[i];
        if self.ask.candidates.is_empty() {
            c.template.clone()
        } else {
            super::candidate_choice(&c.template, &c.subject)
        }
    }

    /// The variants this plan plays: the base, and both ends of the weakest input. Under
    /// a future, the base alone.
    pub fn variants(&self) -> Vec<Variant> {
        match self.weakest {
            Some(_) if self.future.is_none() => {
                vec![Variant::Base, Variant::WeakestLow, Variant::WeakestHigh]
            }
            _ => vec![Variant::Base],
        }
    }

    /// The weights choice `i` is scored on: the ranking's, with the lead's question read
    /// as the one this choice is ranked on.
    pub fn weights_for(&self, i: usize) -> Vec<(QuestionTemplateId, String, f64)> {
        let mut weights = self.weights();
        for (question, _, _) in &mut weights {
            if *question == self.lead.question {
                *question = self.ranked(i).clone();
            }
        }
        weights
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

/// The question choice `i` of `ask` is ranked on.
fn ranked<'p>(ask: &'p Ask, lead: &'p Lead, i: usize) -> &'p QuestionTemplateId {
    ask.candidates
        .get(i)
        .and_then(|c| c.question.as_ref())
        .unwrap_or(&lead.question)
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

/// The assumed parameter the ranking depends on that you are least sure of; the first by
/// name on a tie.
fn weakest<'k>(
    world: &World,
    behaviours: impl Iterator<Item = &'k BehaviourKey>,
    subject: &kernel::nouns::Entity,
    estimate: Option<&AssumedRange>,
) -> Option<(Weakest, Option<String>)> {
    behaviours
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

/// What one stated range gives one choice, for a question that reads only its event.
struct Alone<'w> {
    event: &'w EventType,
    /// When the choice puts in its trigger.
    at: Time,
    worked: forms::assumed::WorkedOut,
}

impl Alone<'_> {
    /// The two outcomes of a question its event settles.
    fn outcome(&self, choice: usize, question: &Question) -> Option<Stated> {
        let AnswerShape::Outcomes(names) = &question.answer else {
            return None;
        };
        let (hit, miss) = match question.settle.as_ref()? {
            Predicate::EventBy { event } if event == self.event => {
                ("yes".to_owned(), "no".to_owned())
            }
            Predicate::FirstOf { events, otherwise } => {
                let (name, _) = events.iter().find(|(_, read)| *read == self.event)?;
                (name.clone(), otherwise.clone())
            }
            _ => return None,
        };
        (names.contains(&hit) && names.contains(&miss)).then(|| Stated {
            choice,
            question: question.template.clone(),
            hit,
            miss,
            follows: self.worked.follows,
            inside: self.worked.inside,
        })
    }

    /// How long a question's event takes, counted from the question's opening.
    fn time(&self, choice: usize, question: &Question) -> Option<StatedTime> {
        let AnswerShape::Number { unit } = &question.answer else {
            return None;
        };
        if !matches!(&question.settle, Some(Predicate::TimeTo { event }) if event == self.event) {
            return None;
        }
        let unit = time_unit(unit)? as f64;
        let before = self.at.since(question.opened).0 as f64;
        let [low, median, high] = self.worked.wait?.map(|s| (before + s) / unit);
        Some(StatedTime {
            choice,
            question: question.template.clone(),
            low,
            median,
            high,
        })
    }
}

/// One question of one choice, when one stated chance alone decides it: the question
/// reads only the event of one assumed stated range that states a chance, for the
/// subject; the behaviour does not pick up the history; and the choice puts in one of
/// its triggers or none. Every number it reads is written in it or stated on the
/// subject's card.
fn alone<'w>(
    world: &'w World,
    frame: &Frame,
    choice: &Choice,
    question: &Question,
) -> Option<Alone<'w>> {
    let setup = SetupKey::for_template(&world.schema, &question.template, &[], None, None).ok()?;
    let [only] = &setup.behaviours[..] else {
        return None;
    };
    let def = world.schema.behaviours.get(&only.behaviour)?;
    let subject = world.entities.get(&choice.subject)?;
    let Target::Event(event) = &def.governs else {
        return None;
    };
    if !states_a_chance(def, subject)
        || question.void_if.iter().any(|v| v.event == *event)
        || question.due > frame.horizon
    {
        return None;
    }
    let triggers: Vec<&Inject> = match &choice.change {
        Change::Inject(injects) => injects
            .iter()
            .filter(|i| def.on.contains(&i.event))
            .collect(),
        Change::Nothing | Change::Set(_) => Vec::new(),
    };
    let (at, worked) = match triggers[..] {
        [] => (
            frame.as_of,
            forms::assumed::WorkedOut {
                follows: 0.0,
                inside: 1.0,
                wait: None,
            },
        ),
        [trigger] => {
            let at = frame.as_of.plus(trigger.after);
            let window = (question.opened, question.due);
            (at, worked_out(world, def, subject, at, window)?)
        }
        _ => return None,
    };
    Some(Alone { event, at, worked })
}

/// Whether a behaviour of the subject is an assumed range that states a chance, and does
/// not pick up the history.
fn states_a_chance(def: &BehaviourDef, subject: &Entity) -> bool {
    def.grounding == Grounding::Assumed
        && def.kind == subject.kind
        && !def.resumes
        && def.params.contains_key("chance")
}

/// What an assumed range that states a chance gives one trigger at `at`, over the window
/// from the first time to the second. Every number it reads is written in it or stated on
/// the subject's card.
pub(crate) fn worked_out(
    world: &World,
    def: &BehaviourDef,
    subject: &Entity,
    at: Time,
    (from, to): (Time, Time),
) -> Option<forms::assumed::WorkedOut> {
    if !states_a_chance(def, subject) {
        return None;
    }
    let kind = world.schema.kinds.get(&def.kind)?;
    let mut params = def.params.clone();
    for value in params.values_mut() {
        // An attribute of the subject's card that no record changes.
        let Value::Text(name) = &*value else { continue };
        let card_only = kind
            .attributes
            .get(name.as_str())
            .is_some_and(|a| a.observer.is_none());
        if card_only && def.reads.contains(name) {
            *value = subject.stated.get(name.as_str())?.clone();
        }
    }
    forms::assumed::worked_out(def, &params, at, from, to)
}
