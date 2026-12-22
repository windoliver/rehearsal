//! Drafting a situation's choices (Builds 4 and 5; design §08 "From a situation to a
//! scored choice").
//!
//! Each situation gets 2 to 4 choices, drafted from the pack's choice templates its
//! trigger opens, each with why it is there. "Do nothing" (a choice whose change is
//! nothing) and "ask for information first" (one that puts a question to the subject: it
//! injects an event of a pack's `question` type) are always among them; a trigger whose
//! choices lack either drafts nothing. With more than 4, the first others in the
//! template's order are kept.
//!
//! Each choice template lists the questions it opens. Each is filled for the subject and
//! must pass its template's schema, or no forecast is made for it: the template is
//! declared, about the subject's kind, has a well-formed answer, and the app can settle
//! it (by a predicate, or by the reply observer). A number question is shown as a
//! spread and not committed. An outcome the situation weighs that none of a choice's
//! forecast questions covers is shown as "not forecast": never ranked, never scored.
//!
//! A choice cites the beliefs about the subject, active when the situation was raised,
//! that estimate a parameter of a behaviour the choice sets or starts.

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::{Cut, LogId, Row, Store, StoreError};
use kernel::engine::World;
use kernel::nouns::{
    Belief, BeliefId, BeliefState, Change, ChoiceTemplateId, EntityId, QuestionTemplateId, Time,
};
use kernel::questions::{AnswerShape, Question};
use kernel::schema::{ChoiceTemplate, Undo};
use scoring::observe::REPLY;
use serde::{Deserialize, Serialize};

/// The fewest and most choices a situation lists.
pub const FEWEST: usize = 2;
pub const MOST: usize = 4;

/// Why a choice is always there, or that it is the pack's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// "Do nothing": taken at the deadline if nothing else is.
    DoNothing,
    /// "Ask for information first".
    AskFirst,
    /// Another move the pack drafts for this kind of situation.
    Move,
}

/// One question a choice opens, and whether a forecast is made for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    pub template: QuestionTemplateId,
    pub forecast: bool,
    /// Why no forecast is made for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
}

/// The person or team a choice asks, when a situation's choices ask different ones
/// (issues #134 and #197), and their own record: the asks you sent them whose reply window has
/// passed, and how many they answered inside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub subject: EntityId,
    /// The choice template that asks them.
    pub template: ChoiceTemplateId,
    pub asks: u32,
    pub replied: u32,
    /// Why they are held back: no record of their own. A held-back candidate is not
    /// played, and so never ranked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_back: Option<String>,
}

/// A drafted choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drafted {
    /// Its name among the situation's choices: its template, or `template@entity` when
    /// the choices ask different people or teams.
    pub choice: ChoiceTemplateId,
    /// What it does, in the template's words.
    pub about: String,
    /// Your words for it, when the situation is from your words and one of the options
    /// they name was matched to it (issue #266).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    pub role: Role,
    /// Why it is among the choices.
    pub why: String,
    pub opens: Vec<Opened>,
    /// Outcomes the situation weighs that none of this choice's forecasts covers.
    pub not_forecast: Vec<String>,
    /// The beliefs it cites.
    pub cites: Vec<BeliefId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<Candidate>,
    /// How hard it is to take back, when its template says (#255). Shown beside it; the
    /// ranking does not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Undo>,
}

impl Drafted {
    /// What a screen calls it: your words when you wrote them, or the template's.
    pub fn words(&self) -> &str {
        self.said.as_deref().unwrap_or(&self.about)
    }

    /// The choice template it fills.
    pub fn template(&self) -> &ChoiceTemplateId {
        self.candidate
            .as_ref()
            .map_or(&self.choice, |c| &c.template)
    }

    /// Whom it is for: its candidate, or the situation's subject.
    pub fn subject<'s>(&'s self, situation: &'s EntityId) -> &'s EntityId {
        self.candidate.as_ref().map_or(situation, |c| &c.subject)
    }

    /// The questions it opens that get a forecast.
    pub fn forecast(&self) -> impl Iterator<Item = &QuestionTemplateId> {
        self.opens
            .iter()
            .filter(|o| o.forecast)
            .map(|o| &o.template)
    }
}

/// Whether a choice puts a message to them: it injects a pack's `message` or `question`.
pub fn writes_to_them(c: &ChoiceTemplate) -> bool {
    matches!(&c.change, Change::Inject(events)
        if events.iter().any(|e| matches!(e.event.as_str().rsplit('/').next(), Some("message" | "question"))))
}

/// Whether a choice template asks the subject first: it injects an event of a pack's
/// `question` type.
pub fn asks_first(c: &ChoiceTemplate) -> bool {
    matches!(&c.change, Change::Inject(events)
        if events.iter().any(|e| e.event.as_str().rsplit('/').next() == Some("question")))
}

/// Draft the choices `ids` open for `subject`, with the questions each opens filled as
/// of `opened`, the outcomes the situation weighs, and the beliefs held then.
pub fn draft(
    world: &World,
    trigger: &str,
    ids: &[ChoiceTemplateId],
    subject: &EntityId,
    weights: &BTreeMap<String, f64>,
    opened: Time,
    beliefs: &[Belief],
) -> Result<Vec<Drafted>, String> {
    let schema = &world.schema;
    let entity = world
        .entities
        .get(subject)
        .ok_or_else(|| format!("{subject} is not in the world"))?;
    let mut templates: Vec<&ChoiceTemplate> = Vec::new();
    for id in ids {
        let c = schema
            .choices
            .get(id)
            .ok_or_else(|| format!("no choice {id}"))?;
        if c.for_kind != entity.kind {
            return Err(format!("{id} is not a choice for one {}", entity.kind));
        }
        if !templates.iter().any(|t| t.choice == c.choice) {
            templates.push(c);
        }
    }
    // An unfinished move also has no change. Prefer the actual baseline,
    // even if a pack's name puts its unfinished move first.
    let nothing = templates
        .iter()
        .position(|c| c.change == Change::Nothing && !c.opens.is_empty())
        .or_else(|| templates.iter().position(|c| c.change == Change::Nothing));
    let ask = templates.iter().position(|c| asks_first(c));
    let (Some(nothing), Some(ask)) = (nothing, ask) else {
        return Err(format!(
            "{trigger} opens no {} choice, so it raises nothing",
            if nothing.is_none() {
                "\"do nothing\""
            } else {
                "\"ask for information first\""
            }
        ));
    };
    // Both always kept; then the pack's other moves in order, to four in all.
    let mut keep: BTreeSet<usize> = [nothing, ask].into();
    for i in 0..templates.len() {
        if keep.len() >= MOST {
            break;
        }
        keep.insert(i);
    }
    let held = held(beliefs, subject, opened);
    let mut out = Vec::new();
    for (i, c) in templates.iter().enumerate() {
        if !keep.contains(&i) {
            continue;
        }
        let role = if i == nothing {
            Role::DoNothing
        } else if i == ask {
            Role::AskFirst
        } else {
            Role::Move
        };
        let why = match role {
            Role::DoNothing => "always listed: if nothing else is done by the deadline, this \
                                is the choice taken"
                .to_owned(),
            Role::AskFirst => "always listed: asking is cheap, and it tests what the app \
                               assumes about them"
                .to_owned(),
            Role::Move => format!("a move the pack lists for {trigger}"),
        };
        out.push(fill_choice(
            world, c, subject, weights, opened, &held, role, why,
        ));
    }
    if out.len() < FEWEST {
        return Err(format!("{trigger} drafts fewer than {FEWEST} choices"));
    }
    Ok(out)
}

/// One choice template drafted for `subject`: the questions it opens, each checked
/// against its template's schema; the outcomes it does not forecast; the beliefs it
/// cites.
#[allow(clippy::too_many_arguments)]
pub(super) fn fill_choice(
    world: &World,
    c: &ChoiceTemplate,
    subject: &EntityId,
    weights: &BTreeMap<String, f64>,
    opened: Time,
    held: &[&Belief],
    role: Role,
    why: String,
) -> Drafted {
    let opens: Vec<Opened> = c
        .opens
        .iter()
        .map(|q| match check_question(world, q, subject, opened) {
            Ok(()) => Opened {
                template: q.clone(),
                forecast: true,
                why_not: None,
            },
            Err(why) => Opened {
                template: q.clone(),
                forecast: false,
                why_not: Some(why),
            },
        })
        .collect();
    let not_forecast = weights
        .keys()
        .filter(|key| !covers(world, &opens, key))
        .cloned()
        .collect();
    Drafted {
        choice: c.choice.clone(),
        about: c.about.clone(),
        said: None,
        role,
        why,
        opens,
        not_forecast,
        cites: cites(world, c, held),
        candidate: None,
        undo: c.undo,
    }
}

/// Whether one of the forecast questions answers `template/outcome`.
fn covers(world: &World, opens: &[Opened], key: &str) -> bool {
    let Some((template, outcome)) = key.rsplit_once('/') else {
        return false;
    };
    opens.iter().filter(|o| o.forecast).any(|o| {
        o.template.as_str() == template
            && world.schema.questions.get(&o.template).is_some_and(
                |q| matches!(&q.answer, AnswerShape::Outcomes(n) if n.iter().any(|n| n == outcome)),
            )
    })
}

/// Fill `template` for the subject as of `opened` and check it against its template's
/// schema. `Ok` means a forecast can be made and settled here.
pub fn check_question(
    world: &World,
    template: &QuestionTemplateId,
    subject: &EntityId,
    opened: Time,
) -> Result<(), String> {
    let q = fill(world, template, subject, opened)?;
    match &q.answer {
        AnswerShape::Outcomes(names) => {
            let distinct: BTreeSet<&String> = names.iter().collect();
            if names.is_empty() || distinct.len() != names.len() {
                return Err("its outcomes are empty or repeated".into());
            }
        }
        AnswerShape::Number { .. } => {
            return Err(
                "It is a number: Compare shows its range, and the Ledger scores none.".into(),
            );
        }
    }
    if q.due <= q.opened {
        return Err("it is due before it opens".into());
    }
    let settles = matches!(
        (&q.settle, q.observer.as_deref()),
        (Some(_), _) | (None, Some(REPLY))
    );
    if !settles {
        return Err("Nothing in your records shows the answer, so it could not be scored.".into());
    }
    Ok(())
}

/// The question `template` asked of `subject`, opened at `opened`.
pub fn fill(
    world: &World,
    template: &QuestionTemplateId,
    subject: &EntityId,
    opened: Time,
) -> Result<Question, String> {
    let qt = world
        .schema
        .questions
        .get(template)
        .ok_or_else(|| format!("{template} is not declared"))?;
    let entity = world
        .entities
        .get(subject)
        .ok_or_else(|| format!("{subject} is not in the world"))?;
    if qt.about != entity.kind {
        return Err(format!(
            "{template} is about {}, not {}",
            qt.about, entity.kind
        ));
    }
    Ok(qt.fill(subject.clone(), opened, Vec::new()))
}

/// The latest version of each belief about `subject` that was active at `at`.
pub(super) fn held<'b>(beliefs: &'b [Belief], subject: &EntityId, at: Time) -> Vec<&'b Belief> {
    let mut latest: BTreeMap<&BeliefId, &Belief> = BTreeMap::new();
    for b in beliefs
        .iter()
        .filter(|b| b.about == *subject && b.recorded_at <= at)
    {
        match latest.get(&b.id) {
            Some(have) if have.version >= b.version => {}
            _ => {
                latest.insert(&b.id, b);
            }
        }
    }
    latest
        .into_values()
        .filter(|b| {
            b.state == BeliefState::Active
                && b.valid_from <= at
                && b.valid_until.is_none_or(|u| u > at)
        })
        .collect()
}

/// The beliefs a choice cites: those that estimate a parameter of a behaviour it sets,
/// or of one that reacts to an event it injects.
fn cites(world: &World, c: &ChoiceTemplate, held: &[&Belief]) -> Vec<BeliefId> {
    let behaviours: BTreeSet<String> = match &c.change {
        Change::Nothing => BTreeSet::new(),
        Change::Set(settings) => settings
            .iter()
            .map(|s| s.behaviour.as_str().to_owned())
            .collect(),
        Change::Inject(events) => world
            .schema
            .behaviours
            .values()
            .filter(|b| b.kind == c.for_kind && events.iter().any(|e| b.on.contains(&e.event)))
            .map(|b| b.behaviour.as_str().to_owned())
            .collect(),
    };
    held.iter()
        .filter(|b| {
            let of = b.of.split(':').next().unwrap_or_default();
            behaviours.contains(of)
        })
        .map(|b| b.id.clone())
        .collect()
}

/// Every belief version stored by `at`.
pub fn beliefs(store: &dyn Store, at: Time) -> Result<Vec<Belief>, StoreError> {
    Ok(store
        .read(LogId::Beliefs, &Cut { recorded_at: at })?
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Belief(b) => Some(b),
            _ => None,
        })
        .collect())
}
