//! Whom to ask (issue #134): one ask, put to two to four candidates, compared on whether
//! each replies inside the window, from their own record.
//!
//! - A candidate is someone the packs let you ask: their kind has a choice that asks
//!   first, it opens a yes-or-no question settled by an event of theirs (`event_by`),
//!   and an active behaviour of their kind emits that event when they are asked. Every
//!   candidate is of one kind, so one question ranks them all.
//! - Their own record: each ask you sent them (an event that such a behaviour answers)
//!   whose window has passed and been read, by the question's own rule, as a forecast of
//!   it would be settled: answered inside the window, or not. A void one does not count.
//! - Each candidate with a record is played at their own reply rate. One with none is
//!   held back, with the reason, and not played: it is never ranked. With no candidate
//!   played there is no run set, and so no pick.
//! - A pick comes only from the gate every situation goes through ([`super::gate`]).
//!   Taking a candidate commits their forecasts only; the others go void.
//! - No "do nothing" is among them: an ask put to nobody by its deadline ends there, and
//!   every candidate's forecasts go void.
//!
//! The situation's subject is the first candidate named.

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::Observer;
use kernel::engine::World;
use kernel::nouns::{
    Change, ChoiceTemplateId, EntityId, EventType, KindId, QuestionTemplateId, Time, Value,
};
use kernel::questions::{AnswerShape, Log, Predicate, Reading};

use super::choices::{self, Candidate, Drafted, Role};
use super::{Advisor, DESCRIBED_EVENT, Error, Raise, Result, Situation, display_name};
use crate::runs::candidate_choice;
use crate::triggers::{self, DESCRIBED, Raises};

/// The outcome of the reply question that is a reply inside the window.
const REPLIED: &str = "yes";

/// What asking someone of one kind is, in the packs loaded.
pub(super) struct Asking {
    /// The choice template that asks them.
    pub choice: ChoiceTemplateId,
    /// The question it opens: do they reply inside the window?
    pub question: QuestionTemplateId,
    /// The events that count as an ask: those a behaviour that answers reacts to.
    pub asks: BTreeSet<EventType>,
}

/// What asking someone of `kind` is: the first choice for the kind that asks first and
/// opens a yes-or-no question settled by an event that an active behaviour of the kind
/// emits when the choice's question reaches them.
pub(super) fn asking(world: &World, kind: &KindId) -> std::result::Result<Asking, String> {
    let schema = &world.schema;
    let ask_first = schema
        .choices
        .values()
        .filter(|c| c.for_kind == *kind && choices::asks_first(c));
    for c in ask_first {
        let Change::Inject(injects) = &c.change else {
            continue;
        };
        for q in &c.opens {
            let Some(qt) = schema.questions.get(q) else {
                continue;
            };
            let (Some(Predicate::EventBy { event }), AnswerShape::Outcomes(names)) =
                (&qt.settle, &qt.answer)
            else {
                continue;
            };
            if !names.iter().any(|n| n == REPLIED) {
                continue;
            }
            let replies: Vec<_> = schema
                .behaviours
                .values()
                .filter(|b| b.kind == *kind && b.active && b.emits.contains(event))
                .collect();
            let answers = replies
                .iter()
                .any(|b| injects.iter().any(|i| b.on.contains(&i.event)));
            if answers {
                return Ok(Asking {
                    choice: c.choice.clone(),
                    question: q.clone(),
                    asks: replies.iter().flat_map(|b| b.on.iter().cloned()).collect(),
                });
            }
        }
    }
    Err(format!(
        "no one of kind {kind} replies when asked, in the packs loaded: the candidates are \
         people you can ask"
    ))
}

/// A candidate's own record as `log` holds it: the asks you sent them whose window has
/// passed and been read, and how many they answered inside it.
pub(super) fn record(world: &World, asking: &Asking, who: &EntityId, log: &Log) -> (u32, u32) {
    let Some(qt) = world.schema.questions.get(&asking.question) else {
        return (0, 0);
    };
    let (mut asks, mut replied) = (0, 0);
    let sent = log
        .events
        .iter()
        .filter(|e| asking.asks.contains(&e.kind) && e.touches(who));
    for e in sent {
        let q = qt.fill(who.clone(), e.at, Vec::new());
        // A reply is known at once, silence only when the window has been read to its end.
        // An ask counts from then on, so the rate is not only of those answered.
        if q.due > log.now.min(log.read_to) {
            continue;
        }
        let Some(observer) = q.predicate_observer() else {
            continue;
        };
        if let Reading::Value { value, .. } = observer.read(log) {
            asks += 1;
            if value.as_text() == Some(REPLIED) {
                replied += 1;
            }
        }
    }
    (asks, replied)
}

impl Advisor<'_> {
    /// One ask from your own words, put to two to four candidates of one kind: one choice
    /// per candidate, asking them, ranked on whether they reply inside the window.
    pub fn describe_candidates(
        &self,
        words: &str,
        candidates: &[EntityId],
        now: Time,
    ) -> Result<Situation> {
        let words = words.trim();
        if words.is_empty() {
            return Err(Error::Invalid("describe the ask in a few words".into()));
        }
        if !(choices::FEWEST..=choices::MOST).contains(&candidates.len()) {
            return Err(Error::Invalid(format!(
                "an ask is put to two to four candidates, not {}",
                candidates.len()
            )));
        }
        let mut seen = BTreeSet::new();
        for c in candidates {
            if !seen.insert(c) {
                return Err(Error::Invalid(format!("{c} is named twice")));
            }
            if !self.world.entities.contains_key(c) {
                return Err(Error::Invalid(format!("{c} is not in your world")));
            }
        }
        let first = &candidates[0];
        let kind = &self.world.entities[first].kind;
        if let Some(other) = candidates
            .iter()
            .find(|c| self.world.entities[*c].kind != *kind)
        {
            return Err(Error::Invalid(format!(
                "{first} is a {kind} and {other} a {}: the candidates are all of one kind",
                self.world.entities[other].kind
            )));
        }
        let asking = asking(self.world, kind).map_err(Error::Invalid)?;
        let weights = BTreeMap::from([(format!("{}/{REPLIED}", asking.question), 1.0)]);
        // Draft before your action is stored: a refusal stores nothing.
        let drafted = self.draft_candidates(&asking, candidates, &weights, now)?;

        let mut fields = BTreeMap::new();
        fields.insert("words".to_owned(), Value::Text(words.to_owned()));
        fields.insert("subject".to_owned(), Value::Text(first.as_str().to_owned()));
        let names: Vec<&str> = candidates.iter().map(EntityId::as_str).collect();
        fields.insert("candidates".to_owned(), Value::Text(names.join(", ")));
        let event = self.append_action(DESCRIBED_EVENT, Vec::new(), fields, now, now)?;
        let decide_within = self
            .templates
            .iter()
            .filter(|t| t.about == *kind && t.raises == Raises::Situation)
            .find_map(|t| t.decide_within);
        self.open(
            Raise {
                trigger: DESCRIBED,
                text: words.to_owned(),
                choices: &[],
                weights: &weights,
                decide_within,
                subject: first,
                raised_by: Some(&event),
                now,
            },
            drafted,
        )
    }

    /// One choice per candidate, asking them, with their own record.
    fn draft_candidates(
        &self,
        asking: &Asking,
        candidates: &[EntityId],
        weights: &BTreeMap<String, f64>,
        now: Time,
    ) -> Result<Vec<Drafted>> {
        let template = &self.world.schema.choices[&asking.choice];
        let (events, read_to) = triggers::observed(self.db, now)?;
        let log = Log {
            events,
            read_to,
            now,
        };
        let beliefs = choices::beliefs(self.db, now)?;
        let mut out = Vec::new();
        for who in candidates {
            let (asks, replied) = record(self.world, asking, who, &log);
            let held_back = (asks == 0).then(|| {
                "no record of their own: no ask you sent them has a reply window that has \
                 passed and been read"
                    .to_owned()
            });
            let why = match &held_back {
                Some(reason) => format!("held back, not ranked: {reason}"),
                None => format!(
                    "a candidate: replied inside the window to {replied} of {asks} asks you \
                     sent them, and their runs play at that rate"
                ),
            };
            let held = choices::held(&beliefs, who, now);
            let mut c = choices::fill_choice(
                self.world,
                template,
                who,
                weights,
                now,
                &held,
                Role::AskFirst,
                why,
            );
            c.choice = candidate_choice(&template.choice, who);
            c.about = format!(
                "{}: {}",
                display_name(self.db, self.world, who)?,
                template.about
            );
            c.candidate = Some(Candidate {
                subject: who.clone(),
                template: template.choice.clone(),
                asks,
                replied,
                held_back,
            });
            out.push(c);
        }
        Ok(out)
    }
}
