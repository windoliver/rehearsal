//! Timing is distinct from a persona reply. A linked choice uses the same
//! completed, code-only comparison as Compare. Standalone practice gives what their own
//! answers to you give, or your starting estimate before there are enough of those, worked
//! out as Compare does. Any other timing behaviour is played, and the label says over how
//! many runs.

use std::collections::BTreeMap;

use kernel::engine::{Frame, World, simulate_run};
use kernel::nouns::{
    BehaviourId, Change, Choice, ChoiceTemplateId, Entity, EntityId, Event, Inject, Span, Time,
};
use kernel::questions::time_unit;
use kernel::schema::{BehaviourDef, Grounding};
use scoring::own::{Answers, Marks};
use serde::Serialize;

use crate::runs::{Counted, starts_from};
use crate::situations::choices::asks_first;

/// Runs the timing layer is played for.
pub const RUNS: u64 = 20;
/// The window when no question the message opens names one.
pub const WINDOW: Span = Span(2 * 86_400);

/// What is expected of the reply to one message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    Reply,
    Silence,
}

/// Timing, as a turn shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Timing {
    /// Shared by the browser, terminal and proposed follow-up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip)]
    pub(super) window: Span,
    /// Retained for existing clients. A tie favours neither outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect: Option<Expect>,
    /// The window, in words.
    pub within: String,
    /// Median conditional on getting a reply, even when replies are rare.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay_seconds: Option<i64>,
    /// The behaviour that decides it, and how it is grounded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub behaviour: Option<BehaviourId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grounding: Option<Grounding>,
    /// What it is drawn from, in words: the timing layer, never a persona.
    pub basis: String,
}

impl Timing {
    fn none(within: Span, why: String) -> Timing {
        Timing {
            summary: None,
            window: within,
            expect: None,
            within: span_words(within),
            delay: None,
            delay_seconds: None,
            behaviour: None,
            grounding: None,
            basis: why,
        }
    }
}

fn percent(share: f64) -> String {
    format!("{}%", (share * 1000.0).round() / 10.0)
}

/// What a share is a share of.
enum Of {
    Runs,
    /// Worked out, so it counts no runs: from someone's own answers to you, or from the
    /// chance and delay you or the pack stated.
    Cases(Option<Counted>),
}

impl Timing {
    fn measured(
        within: Span,
        share: f64,
        of: Of,
        hours: Option<f64>,
        behaviour: BehaviourId,
        grounding: Grounding,
        basis: String,
    ) -> Timing {
        let delay = hours.map(|h| Span((h * 3600.0).round() as i64));
        let mut summary = format!(
            "Reply within {} in {}",
            span_words(within),
            match of {
                Of::Cases(None) => format!("{} of cases, your starting estimate", percent(share)),
                Of::Cases(from) =>
                    format!("{} of cases, from {}", percent(share), starts_from(from)),
                Of::Runs => format!("{} of runs", percent(share)),
            }
        );
        if let Some(d) = delay {
            summary.push_str(&format!(" · median among replies {}", span_words(d)));
            if matches!(of, Of::Cases(Some(c)) if !c.timed) {
                summary.push_str(", your starting estimate");
            }
        }
        Timing {
            summary: Some(summary),
            window: within,
            expect: if share > 0.5 {
                Some(Expect::Reply)
            } else if share < 0.5 {
                Some(Expect::Silence)
            } else {
                None
            },
            within: span_words(within),
            delay: delay.map(span_words),
            delay_seconds: delay.map(|d| d.0),
            behaviour: Some(behaviour),
            grounding: Some(grounding),
            basis,
        }
    }
}

/// Use the stored question and choice. A changed goal must not turn
/// an unrelated lead share (e.g. "no") into a reply rate.
pub(super) fn linked(
    plan: &crate::runs::Plan,
    shown: &crate::runs::Shown,
    person: &EntityId,
    choice: &ChoiceTemplateId,
) -> Option<Timing> {
    const REPLY: &str = "people/replies_within-v1";
    // The choice by its name in the run set, played for this person.
    let index = (0..plan.choices.len())
        .find(|&i| plan.name(i) == *choice && plan.choices[i].subject == *person)?;
    let question = plan
        .questions
        .get(index)?
        .iter()
        .find(|q| q.template.as_str() == REPLY)?;
    let row = shown
        .choices
        .iter()
        .find(|c| &c.choice == choice && c.done > 0)?;
    let reply = row
        .questions
        .iter()
        .find(|q| q.template == question.template)?;
    let share = *reply.raw.get("yes")?;
    let delay = row
        .questions
        .iter()
        .find(|q| q.template.as_str() == "people/reply_after-v1")
        .and_then(|q| q.spread.as_ref())
        .filter(|s| s.unit == "hours")
        .map(|s| s.median);
    let model = plan
        .behaviours()
        .find(|b| b.behaviour.as_str().starts_with("people/reply"))?;
    let mut basis = format!("From Compare choices · {:?} timing", model.class);
    if let Some(&adjusted) = reply.shares.get("yes").filter(|&&x| x != share) {
        basis.push_str(&format!(
            " · {} after adjustment for past results",
            percent(adjusted)
        ));
    }
    if *plan.ranked(index) == question.template && shown.lead.outcome == "yes" {
        basis.push_str(&format!(
            " · 80% interval {}–{}",
            percent(row.lead.low),
            percent(row.lead.high)
        ));
    }
    Some(Timing::measured(
        question.due.since(question.opened),
        share,
        if reply.stated {
            Of::Cases(Counted::of(plan))
        } else {
            Of::Runs
        },
        delay,
        model.behaviour.clone(),
        model.class,
        basis,
    ))
}

/// A span in words: 50 minutes, about 3 hours, about 2 days. Compare writes its times in
/// the same steps: `amount` in web/src/screens/decision/shared.tsx.
pub fn span_words(span: Span) -> String {
    let s = span.0.max(0);
    if s < 90 * 60 {
        let n = ((s + 30) / 60).max(1);
        format!("{n} minute{}", if n == 1 { "" } else { "s" })
    } else if s < 36 * 3_600 {
        format!("about {} hours", (s + 1_800) / 3_600)
    } else {
        format!("about {} days", (s + 43_200) / 86_400)
    }
}

/// An amount of time in words, as `amount` in web/src/screens/decision/shared.tsx writes
/// it: 65 minutes, about 6 hours, 7 days 10 hours. `None` when the unit is not one of time.
pub fn amount_words(value: f64, unit: &str) -> Option<String> {
    let seconds = time_unit(unit)?;
    Some(if seconds >= 86_400 || value < 0.0 {
        duration(value, seconds)
    } else {
        span_words(Span((value * seconds as f64).round() as i64))
    })
}

/// A range of times in words, as `range` in web/src/screens/decision/shared.tsx writes it:
/// 21 minutes to 17 hours 13 minutes, 3 to 26 days. `None` when the unit is not one of time.
pub fn range_words(low: f64, high: f64, unit: &str) -> Option<String> {
    let seconds = time_unit(unit)?;
    let (a, b) = (duration(low, seconds), duration(high, seconds));
    if a == b {
        return Some(a);
    }
    let single = |s: &str| {
        let (n, name) = s.split_once(' ')?;
        (n.parse::<u64>().is_ok() && !name.contains(' ')).then(|| (n.to_owned(), name.to_owned()))
    };
    Some(match (single(&a), single(&b)) {
        (Some((n, name)), Some((_, same))) if name == same => format!("{n} to {b}"),
        _ => format!("{a} to {b}"),
    })
}

/// To the minute, or to the hour when the unit is days or longer.
fn duration(value: f64, seconds: i64) -> String {
    let (step, scale, major, minor, none) = if seconds >= 86_400 {
        (3_600.0, 24, "day", "hour", "under an hour")
    } else {
        (60.0, 60, "hour", "minute", "under a minute")
    };
    let total = (value.abs() * seconds as f64 / step).round() as i64;
    if total == 0 && value != 0.0 {
        return none.into();
    }
    let count = |n: i64, name: &str| format!("{n} {name}{}", if n == 1 { "" } else { "s" });
    let words = match (total / scale, total % scale) {
        (0, n) => count(n, minor),
        (n, 0) => count(n, major),
        (n, m) => format!("{} {}", count(n, major), count(m, minor)),
    };
    format!("{}{words}", if value < 0.0 { "\u{2212}" } else { "" })
}

/// The message a rehearsal turn is: the choice given, when it puts an event on the clock
/// for one of the person's kind; else the first of the kind's choices that sends one, not
/// counting one that asks first. `None` when nothing of the kind sends a message.
pub fn message(
    world: &World,
    person: &EntityId,
    choice: Option<&ChoiceTemplateId>,
) -> Option<Choice> {
    let kind = &world.entities.get(person)?.kind;
    let sends = |c: &&kernel::schema::ChoiceTemplate| {
        c.for_kind == *kind && matches!(&c.change, Change::Inject(i) if !i.is_empty())
    };
    let given = choice
        .and_then(|id| {
            let template = crate::runs::candidate_template(id).unwrap_or_else(|| id.clone());
            world.schema.choices.get(&template)
        })
        .filter(|c| sends(c));
    let template = given
        .or_else(|| {
            world
                .schema
                .choices
                .values()
                .find(|c| sends(c) && !asks_first(c))
        })
        .or_else(|| world.schema.choices.values().find(|c| sends(c)))?;
    Some(template.fill(person.clone()))
}

/// The window a message's reply is read over: when the questions it opens that a
/// predicate settles are due, else [`WINDOW`].
pub fn window(world: &World, choice: &Choice, at: Time) -> Span {
    let Some(template) = world.schema.choices.get(&choice.template) else {
        return WINDOW;
    };
    template
        .opens
        .iter()
        .filter_map(|q| world.schema.questions.get(q))
        .map(|q| q.fill(choice.subject.clone(), at, Vec::new()))
        .filter(|q| q.predicate_observer().is_some())
        .map(|q| q.due.since(at))
        .max()
        .unwrap_or(WINDOW)
}

/// Play the timing layer on a message to `person`, on the streams of `frame`'s seed, with
/// each source read as far as `marks` says.
pub fn timing(
    world: &World,
    history: &[Event],
    marks: &Marks,
    choice: Option<&Choice>,
    frame: &Frame,
) -> Timing {
    let within = frame.horizon.since(frame.as_of);
    let Some(choice) = choice else {
        return Timing::none(
            within,
            "no choice of this kind sends a message, so no timing is played".into(),
        );
    };
    let Change::Inject(injects) = &choice.change else {
        return Timing::none(within, "the choice sends nothing".into());
    };
    let person = &choice.subject;
    let Some(entity) = world.entities.get(person) else {
        return Timing::none(within, format!("{person} is not in the world"));
    };
    let answers = Answers::count(world, person, history, Some(marks), frame.as_of);
    let theirs = answers.as_ref().map(|a| a.world(world));
    let world = theirs.as_ref().unwrap_or(world);
    // The person alone, and their behaviours that are not a voice: timing is code.
    let mut schema = world.schema.clone();
    schema
        .behaviours
        .retain(|_, b| b.grounding != Grounding::Voice);
    let alone = World {
        schema,
        entities: BTreeMap::from([(person.clone(), entity.clone())]),
        relations: Vec::new(),
    };
    let sent: Vec<_> = injects.iter().map(|i| i.event.clone()).collect();
    let answering = alone
        .schema
        .behaviours_of(&entity.kind)
        .find(|b| b.on.iter().any(|e| sent.contains(e)) && !b.emits.is_empty());
    let Some(answering) = answering else {
        return Timing::none(
            within,
            format!("no active behaviour of {} answers the message", entity.kind),
        );
    };
    let basis = match answering.grounding {
        Grounding::Assumed if answers.is_some() => format!(
            "the timing layer: {}, on how they wrote back to you before, not yet scored in Ledger",
            answering.behaviour
        ),
        Grounding::Assumed => format!(
            "the timing layer: {}, on figures you or the pack stated, not yet scored on your \
             record",
            answering.behaviour
        ),
        Grounding::Fitted => format!(
            "the timing layer: {}, fitted on your history with them",
            answering.behaviour
        ),
        _ => format!("the timing layer: {}", answering.behaviour),
    };
    // A few runs would draw another figure from your estimate for every draft, and none of
    // them the one Compare gives.
    if let Some(worked) = estimate(&alone, answering, entity, injects, frame) {
        return Timing::measured(
            within,
            worked.follows * worked.inside,
            Of::Cases(answers.as_ref().map(Counted::from)),
            worked.wait.map(|[_, median, _]| median / 3600.0),
            answering.behaviour.clone(),
            answering.grounding,
            format!("Worked out as in Compare choices · {basis}"),
        );
    }
    let forms = forms::all();
    let sent_at = frame.as_of.plus(injects[0].after);
    let mut delays = Vec::new();
    for run in 0..RUNS {
        let played = match simulate_run(&alone, &forms, history, frame, choice, run) {
            Ok(r) => r,
            Err(e) => return Timing::none(within, format!("the timing layer did not play: {e}")),
        };
        if let Some(reply) = played
            .events
            .iter()
            .find(|e| !sent.contains(&e.kind) && e.touches(person))
        {
            delays.push(reply.at.since(sent_at).0);
        }
    }
    let replies = delays.len() as u64;
    delays.sort_unstable();
    let hours: Vec<_> = delays.iter().map(|&s| s as f64 / 3600.0).collect();
    let median = (!hours.is_empty()).then(|| kernel::questions::quantile(&hours, 0.5));
    Timing::measured(
        within,
        replies as f64 / RUNS as f64,
        Of::Runs,
        median,
        answering.behaviour.clone(),
        answering.grounding,
        format!("A separate timing check over {RUNS} runs · {basis}"),
    )
}

/// What an estimate you stated gives, when it alone decides whether and when they answer
/// and the message sets it off once.
fn estimate(
    alone: &World,
    answering: &BehaviourDef,
    person: &Entity,
    injects: &[Inject],
    frame: &Frame,
) -> Option<forms::assumed::WorkedOut> {
    let mut sets_off = injects.iter().filter(|i| answering.on.contains(&i.event));
    let (first, None) = (sets_off.next()?, sets_off.next()) else {
        return None;
    };
    let voices = alone.schema.behaviours_of(&person.kind);
    if voices.filter(|b| !b.emits.is_empty()).count() > 1 {
        return None;
    }
    let window = (frame.as_of, frame.horizon);
    let at = frame.as_of.plus(first.after);
    crate::runs::worked_out(alone, answering, person, at, window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_approximate_reply_median_does_not_imply_minute_precision_for_long_waits() {
        let measured = Timing::measured(
            Span(172800),
            0.6,
            Of::Runs,
            Some(6.05),
            BehaviourId::new("people/reply_assumed-v1"),
            Grounding::Assumed,
            String::new(),
        );
        assert_eq!(measured.delay.as_deref(), Some("about 6 hours"));
        assert_eq!(measured.delay_seconds, Some(21780));
    }

    #[test]
    fn spans_in_words() {
        assert_eq!(span_words(Span(50 * 60)), "50 minutes");
        assert_eq!(span_words(Span(20)), "1 minute");
        assert_eq!(span_words(Span(3 * 3_600 + 1_000)), "about 3 hours");
        assert_eq!(span_words(Span(2 * 86_400)), "about 2 days");
    }

    /// #218: the terminal ledger read "0.34305–17.2167 hours" and "1.0833333333333333 hours".
    /// The ranges of days and of six hours are those of web/test/decision.test.tsx.
    #[test]
    fn times_and_ranges_read_as_the_screens_write_them() {
        let range = |low, high, unit| range_words(low, high, unit).unwrap();
        assert_eq!(
            range(0.34305, 17.2167, "hours"),
            "21 minutes to 17 hours 13 minutes"
        );
        assert_eq!(
            range(5.9, 6.2, "hours"),
            "5 hours 54 minutes to 6 hours 12 minutes"
        );
        assert_eq!(
            range(2.6, 25.7, "days"),
            "2 days 14 hours to 25 days 17 hours"
        );
        assert_eq!(range(3.0, 26.0, "days"), "3 to 26 days");
        assert_eq!(range(1.0, 3.0, "hours"), "1 hour to 3 hours");
        assert_eq!(range(0.001, 2.0, "hours"), "under a minute to 2 hours");
        assert_eq!(range(3.0, 3.0, "days"), "3 days");
        let amount = |value, unit| amount_words(value, unit).unwrap();
        assert_eq!(amount(1.0833333333333333, "hours"), "65 minutes");
        assert_eq!(amount(6.05, "hours"), "about 6 hours");
        assert_eq!(amount(7.4, "days"), "7 days 10 hours");
        assert_eq!(amount_words(1.5, "litres"), None);
        assert_eq!(range_words(1.5, 2.0, "litres"), None);
    }

    /// #204: the summary read "median among replies 6.05 hours".
    #[test]
    fn a_summary_says_the_median_in_words() {
        let timing = Timing::measured(
            WINDOW,
            0.6,
            Of::Runs,
            Some(6.05),
            BehaviourId::new("people/reply_assumed-v1"),
            Grounding::Assumed,
            String::new(),
        );
        assert_eq!(
            timing.summary.as_deref(),
            Some("Reply within about 2 days in 60% of runs · median among replies about 6 hours")
        );
        assert_eq!(timing.delay_seconds, Some(21_780));
    }

    /// A share worked out from your estimate was called a share of runs, beside a Compare
    /// screen that called it your starting estimate.
    #[test]
    fn a_summary_of_your_estimate_counts_no_runs() {
        let timing = Timing::measured(
            WINDOW,
            0.49,
            Of::Cases(None),
            Some(0.98),
            BehaviourId::new("people/reply_assumed-v1"),
            Grounding::Assumed,
            String::new(),
        );
        assert_eq!(
            timing.summary.as_deref(),
            Some(
                "Reply within about 2 days in 49% of cases, your starting estimate · median \
                 among replies 59 minutes"
            )
        );
    }

    /// Figures counted from what someone did are not called an estimate of yours.
    #[test]
    fn a_summary_of_their_own_answers_says_how_many_messages_it_comes_from() {
        let summary = |timed, hours| {
            let from = Counted {
                asks: 12,
                replies: 11,
                timed,
            };
            let timing = Timing::measured(
                WINDOW,
                0.8333,
                Of::Cases(Some(from)),
                Some(hours),
                BehaviourId::new("people/reply_assumed-v1"),
                Grounding::Assumed,
                String::new(),
            );
            timing.summary.unwrap()
        };
        let theirs = "Reply within about 2 days in 83.3% of cases, from the 12 messages you sent \
                      only to them · median among replies";
        assert_eq!(summary(true, 0.05), format!("{theirs} 3 minutes"));
        // Too few of them were answered to say how long a reply takes.
        assert_eq!(
            summary(false, 1.0),
            format!("{theirs} 60 minutes, your starting estimate")
        );
    }
}
