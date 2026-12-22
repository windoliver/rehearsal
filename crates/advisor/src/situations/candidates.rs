//! Whom to ask (issues #134 and #197): one ask, put to two to four candidates, each a
//! person or a team, compared on whether each replies inside the window, from their own
//! record.
//!
//! - A candidate is someone the packs let you ask: their kind has a choice that asks
//!   first, a yes-or-no question about the kind is settled by an event of theirs
//!   (`event_by`), and an active behaviour of their kind emits that event when they are
//!   asked. The choice need not open that question: when it does not, a candidate's
//!   choice opens it alone.
//! - Candidates may be of different kinds of one pack, such as a person and a team. Each
//!   is ranked on the question of their own kind, and those questions must have one window
//!   and the same outcomes, or the ask is refused and nothing is stored.
//! - Their own record: each ask you sent them (an event that such a behaviour answers)
//!   whose window has passed and been read, by the question's own rule, as a forecast of
//!   it would be settled: answered inside the window, or not. A void one does not count.
//! - Each candidate with a record is played at their own reply rate. One with none is
//!   held back, with the reason, and not played: it is never ranked. With no candidate
//!   played there is no run set, and so no pick.
//! - A rate counted from few asks could be far off, however many runs are played at it.
//!   The interval on the gap between two candidates holds that too, so a lead is clear
//!   only when the asks bear it out against every other candidate.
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
    Change, EntityId, Event, EventType, KindId, QuestionTemplateId, Time, Value, namespace_of,
};
use kernel::questions::{AnswerShape, Log, Predicate, QuestionTemplate, Reading};
use kernel::schema::ChoiceTemplate;

use super::asks::{ANSWERS, first_id};
use super::choices::{self, Candidate, Drafted, Role};
use super::{Advisor, DESCRIBED_EVENT, Error, Raise, Result, Situation, display_name};
use crate::runs::candidate_choice;
use crate::triggers::{self, DESCRIBED, Raises};

/// The outcome of the reply question that is a reply inside the window.
const REPLIED: &str = "yes";

/// What asking someone of one kind is, in the packs loaded.
pub(super) struct Asking {
    /// The choice that asks them, with the questions a candidate's choice opens.
    pub choice: ChoiceTemplate,
    /// The question they are ranked on: do they reply inside the window?
    pub question: QuestionTemplateId,
    /// The events that count as an ask: those a behaviour that answers reacts to.
    pub asks: BTreeSet<EventType>,
}

/// What asking someone of `kind` is: the first choice for the kind that asks first, and
/// the first yes-or-no question settled by an event that an active behaviour of the kind
/// emits when the choice's question reaches them. A question such a choice opens comes
/// before one that none does.
pub(super) fn asking(world: &World, kind: &KindId) -> std::result::Result<Asking, String> {
    let schema = &world.schema;
    let ask_first = || {
        schema
            .choices
            .values()
            .filter(|c| c.for_kind == *kind && choices::asks_first(c))
    };
    let opened = ask_first().flat_map(|c| {
        let opens = c.opens.iter().filter_map(|q| schema.questions.get(q));
        opens.map(move |q| (c, q))
    });
    let not_opened = ask_first().flat_map(|c| {
        let about = schema.questions.values().filter(|q| q.about == *kind);
        about
            .filter(|q| !c.opens.contains(&q.question))
            .map(move |q| (c, q))
    });
    for (c, q) in opened.chain(not_opened) {
        let Change::Inject(injects) = &c.change else {
            continue;
        };
        let (Some(Predicate::EventBy { event }), AnswerShape::Outcomes(names)) =
            (&q.settle, &q.answer)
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
            let mut choice = c.clone();
            if !choice.opens.contains(&q.question) {
                choice.opens = vec![q.question.clone()];
            }
            return Ok(Asking {
                choice,
                question: q.question.clone(),
                asks: replies.iter().flat_map(|b| b.on.iter().cloned()).collect(),
            });
        }
    }
    Err(format!(
        "no one of kind {kind} replies when asked, in the packs loaded: the candidates are \
         people and teams you can ask"
    ))
}

/// Why two candidates' questions cannot rank them against each other, if they cannot:
/// they close after different times, or end in different ways.
fn differ(world: &World, a: (&EntityId, &Asking), b: (&EntityId, &Asking)) -> Option<String> {
    let of = |asking: &Asking| world.schema.questions.get(&asking.question);
    let ((one, a), (other, b)) = ((a.0, of(a.1)?), (b.0, of(b.1)?));
    if a.horizon != b.horizon {
        return Some(format!(
            "{one} has {} to reply and {other} has {}: candidates are compared on one window",
            a.horizon, b.horizon
        ));
    }
    let names = |q: &QuestionTemplate| match &q.answer {
        AnswerShape::Outcomes(names) => names.clone(),
        AnswerShape::Number { .. } => Vec::new(),
    };
    let (a, b) = (names(a), names(b));
    let same = a.iter().collect::<BTreeSet<_>>() == b.iter().collect();
    (!same).then(|| {
        format!(
            "an ask to {one} ends in {} and one to {other} in {}: candidates are compared on \
             the same outcomes",
            a.join(", "),
            b.join(", ")
        )
    })
}

/// The reply `e` says which asks it answers, and `ask` is none of them.
fn answers_another(e: &Event, ask: &Event) -> bool {
    let named = e.fields.get(ANSWERS).and_then(Value::as_text);
    named
        .and_then(|t| serde_json::from_str::<Vec<String>>(t).ok())
        .is_some_and(|asks| !asks.iter().any(|a| a == first_id(&ask.id)))
}

/// A candidate's own record as `log` holds it: the asks you sent them whose window has
/// passed and been read, and how many they answered inside it. A reply that says which
/// asks it answers, as a team's does, counts for those only.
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
        // What happened to them in this ask's window, but for replies to other asks.
        let in_window = |r: &&Event| e.at < r.at && r.at <= q.due && r.touches(who);
        let window = Log {
            events: log
                .events
                .iter()
                .filter(in_window)
                .filter(|r| !answers_another(r, e))
                .cloned()
                .collect(),
            read_to: log.read_to,
            now: log.now,
        };
        if let Reading::Value { value, .. } = observer.read(&window) {
            asks += 1;
            if value.as_text() == Some(REPLIED) {
                replied += 1;
            }
        }
    }
    (asks, replied)
}

impl Advisor<'_> {
    /// One ask from your own words, put to two to four candidates, each a person or a
    /// team: one choice per candidate, asking them, ranked on whether they reply inside
    /// the window.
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
        let kind = |c: &EntityId| &self.world.entities[c].kind;
        // An outcome's name means one thing within a pack. Across packs "yes" may not.
        let pack = |c| namespace_of(kind(c).as_str());
        if let Some(other) = candidates
            .iter()
            .find(|c| kind(c) != kind(first) && pack(c) != pack(first))
        {
            return Err(Error::Invalid(format!(
                "{first} is a {} and {other} a {}: the candidates are all of one pack",
                kind(first),
                kind(other)
            )));
        }
        let mut asked: Vec<(&EntityId, Asking)> = Vec::new();
        for c in candidates {
            let asking = asking(self.world, kind(c)).map_err(Error::Invalid)?;
            if let Some(why) = asked
                .first()
                .and_then(|(one, a)| differ(self.world, (*one, a), (c, &asking)))
            {
                return Err(Error::Invalid(why));
            }
            asked.push((c, asking));
        }
        let weights = asked
            .iter()
            .map(|(_, a)| (format!("{}/{REPLIED}", a.question), 1.0))
            .collect();
        // Draft before your action is stored: a refusal stores nothing.
        let drafted = self.draft_candidates(&asked, now)?;

        let mut fields = BTreeMap::new();
        fields.insert("words".to_owned(), Value::Text(words.to_owned()));
        fields.insert("subject".to_owned(), Value::Text(first.as_str().to_owned()));
        let names: Vec<&str> = candidates.iter().map(EntityId::as_str).collect();
        fields.insert("candidates".to_owned(), Value::Text(names.join(", ")));
        let event = self.append_action(DESCRIBED_EVENT, Vec::new(), fields, now, now)?;
        // The day your words name, else the soonest of their kinds', whoever is named
        // first.
        let stated = candidates
            .iter()
            .filter_map(|c| {
                self.templates
                    .iter()
                    .filter(|t| t.about == *kind(c) && t.raises == Raises::Situation)
                    .find_map(|t| t.decide_within)
            })
            .min_by_key(|within| within.0);
        let decide_within = self.due_in(words, stated, now);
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
                own: Default::default(),
            },
            drafted,
        )
    }

    /// One choice per candidate, asking them, with their own record.
    fn draft_candidates(&self, asked: &[(&EntityId, Asking)], now: Time) -> Result<Vec<Drafted>> {
        let (events, read_to) = triggers::observed(self.db, now)?;
        let log = Log {
            events,
            read_to,
            now,
        };
        let beliefs = choices::beliefs(self.db, now)?;
        let mut out = Vec::new();
        for (who, asking) in asked {
            let template = &asking.choice;
            let weights = BTreeMap::from([(format!("{}/{REPLIED}", asking.question), 1.0)]);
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
                &weights,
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
                subject: (*who).clone(),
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
