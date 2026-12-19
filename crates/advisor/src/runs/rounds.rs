//! Rounds: what came back after your move, and what your next move did from there. A few
//! rounds read off the runs, never a game solved: no one is given a payoff, and what
//! each person does comes from the behaviours the runs play.
//!
//! - Round 1 is your move: each choice of the comparison.
//! - Round 2 is what came back by the next round, halfway from the move to the date the
//!   ranked question is due: in each completed base run, the first thing anyone did that
//!   your move did not put on the clock, or nothing yet. Each response is a share of the
//!   choice's completed base runs, with the share of them that reached the goal if you
//!   wait. The [`RESPONSES`] most common are kept; the rest are counted.
//! - Round 3 is your next move from there: each choice of the comparison for the same
//!   person that puts something on the clock, played at that time on the same runs. A
//!   run is the same draw for draw until then (`engine::simulate_run_then`), so a next
//!   move and waiting are compared on the same runs. A response whose runs all reached
//!   the goal has no next move.
//! - Who is involved: everyone who did something in the runs, and in how many.
//! - Next moves are played only when no behaviour speaks through a model: a voice would
//!   make a model call in every follow-up run. Then the rounds say why.
//!
//! Information only. Nothing here changes a share, a ranking, a recommendation or the
//! ledger, and nothing is kept.

use std::collections::BTreeMap;

use kernel::engine::FollowUp;
use kernel::nouns::{Change, ChoiceTemplateId, EntityId, Event, EventType, Span, Time, Value};
use kernel::schema::Grounding;
use schedule::SeedState;
use serde::{Deserialize, Serialize};

use super::plan::{Plan, Variant};
use super::shown::{Answer, SeedNow};
use super::tables::Kept;
use super::{Error, Lead};

/// The most responses kept for one move.
pub const RESPONSES: usize = 3;

/// Who did something in the runs, and what.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub entity: EntityId,
    /// Each thing they did, with the number of runs they did it in, most runs first.
    pub did: Vec<Did>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Did {
    pub event: EventType,
    pub runs: u32,
}

/// Your next move, played from a response on its runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NextMove {
    pub choice: ChoiceTemplateId,
    /// The response's runs it was played on, and how many of them failed.
    pub runs: u32,
    pub failed: u32,
    /// The share of the response's runs that reached the goal.
    pub reached: f64,
}

/// What came back after a move by the next round.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Response {
    /// Who did what first, as a path names a step; none: nothing yet.
    pub step: Option<String>,
    pub runs: u32,
    /// Its share of the move's completed base runs.
    pub share: f64,
    /// The share of its runs that reached the goal with no further move.
    pub wait: f64,
    pub next: Vec<NextMove>,
}

/// One move over its rounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoveRounds {
    pub choice: ChoiceTemplateId,
    /// When round 2 is read and round 3 is played.
    pub next_at: Time,
    /// Completed base runs.
    pub runs: u32,
    /// The most common responses, most runs first.
    pub responses: Vec<Response>,
    /// Runs whose response is not among them.
    pub other: u32,
}

/// What a comparison's runs show over a few rounds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rounds {
    pub job: String,
    /// The goal: the question and outcome the choices are ranked on.
    pub lead: Lead,
    pub players: Vec<Player>,
    pub moves: Vec<MoveRounds>,
    /// Why no next move was played, when none was.
    pub unplayed: Option<String>,
}

/// One response's runs: what came back first, and each run's number and whether it
/// reached the goal with no further move.
type Group = (Option<String>, Vec<(u64, bool)>);

/// Plays one follow-up on one run of a choice: `(choice, run, follow-up)` to the answers
/// that run's questions read, or why it failed.
pub(crate) type Play<'a> =
    dyn Fn(usize, u64, &FollowUp) -> Result<BTreeMap<String, Answer>, String> + 'a;

/// The events a choice put on the clock at the start of a run, as `(kind, at, who)`.
fn moved(plan: &Plan, i: usize) -> Vec<(EventType, Time, Vec<EntityId>)> {
    let c = &plan.choices[i];
    match &c.change {
        Change::Inject(injects) => injects
            .iter()
            .map(|j| {
                (
                    j.event.clone(),
                    plan.frame.as_of.plus(j.after),
                    vec![c.subject.clone()],
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn step(e: &Event) -> String {
    let who: Vec<&str> = e.entities.iter().map(|x| x.as_str()).collect();
    format!("{} {}", who.join(", "), e.kind)
}

/// Halfway from the move to when the ranked question is due; the horizon when no
/// question of the choice is.
fn next_at(plan: &Plan, i: usize) -> Time {
    let ranked = plan.ranked(i);
    let due = plan.questions[i]
        .iter()
        .find(|q| q.template == *ranked)
        .map(|q| q.due)
        .unwrap_or(plan.frame.horizon)
        .min(plan.frame.horizon);
    let from = plan.frame.as_of;
    from.plus(Span(due.since(from).0.max(0) / 2))
}

fn reached(plan: &Plan, i: usize, answers: &BTreeMap<String, Answer>) -> bool {
    matches!(
        answers.get(plan.ranked(i).as_str()),
        Some(Answer::Value(Value::Text(t))) if *t == plan.lead.outcome
    )
}

/// Why next moves cannot be played here, if so.
fn unplayable(plan: &Plan, kept: &BTreeMap<u32, Kept>) -> Option<String> {
    if plan.behaviours().any(|b| b.class == Grounding::Voice)
        || kept.values().any(|k| !k.said.is_empty())
    {
        return Some(
            "Next moves are not played here: a person in these runs speaks through a language \
             model, and every next move would call it again."
                .into(),
        );
    }
    None
}

pub(crate) fn rounds(
    job: &str,
    plan: &Plan,
    seeds: &[SeedNow<'_>],
    kept: &BTreeMap<u32, Kept>,
    play: &Play<'_>,
) -> Result<Rounds, Error> {
    if plan.future.is_some() {
        return Err(Error::Invalid(
            "rounds are read from a comparison, not from its choices under a future".into(),
        ));
    }
    let unplayed = unplayable(plan, kept);
    let mut did: BTreeMap<EntityId, BTreeMap<EventType, u32>> = BTreeMap::new();
    let mut moves = Vec::new();
    for i in 0..plan.choices.len() {
        let at = next_at(plan, i);
        let own = moved(plan, i);
        // Each completed base run of this move: its run number, what came back first by
        // the next round, and whether it reached the goal with no further move.
        let mut runs: Vec<(u64, Option<String>, bool)> = Vec::new();
        for s in seeds {
            let of = &s.of;
            if of.variant != Variant::Base || of.choice != i || s.state != SeedState::Done {
                continue;
            }
            let Some(k) = s.kept else {
                continue;
            };
            let theirs: Vec<&Event> = k
                .events
                .iter()
                .filter(|e| {
                    !own.iter()
                        .any(|(kind, t, who)| e.kind == *kind && e.at == *t && e.entities == *who)
                })
                .collect();
            let mut once: std::collections::BTreeSet<(&EntityId, &EventType)> =
                std::collections::BTreeSet::new();
            for e in &theirs {
                for who in &e.entities {
                    if once.insert((who, &e.kind)) {
                        *did.entry(who.clone())
                            .or_default()
                            .entry(e.kind.clone())
                            .or_default() += 1;
                    }
                }
            }
            let first = theirs.iter().find(|e| e.at < at).map(|e| step(e));
            runs.push((of.run, first, reached(plan, i, &k.answers)));
        }
        let total = runs.len() as u32;
        let mut by: BTreeMap<Option<String>, Vec<(u64, bool)>> = BTreeMap::new();
        for (run, first, hit) in runs {
            by.entry(first).or_default().push((run, hit));
        }
        let mut grouped: Vec<Group> = by.into_iter().collect();
        grouped.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
        let other: u32 = grouped
            .iter()
            .skip(RESPONSES)
            .map(|(_, r)| r.len() as u32)
            .sum();
        grouped.truncate(RESPONSES);
        let mut responses = Vec::new();
        for (first, members) in grouped {
            let n = members.len() as u32;
            let hits = members.iter().filter(|(_, hit)| *hit).count() as u32;
            let mut next = Vec::new();
            if hits < n && unplayed.is_none() {
                for j in followers(plan, i) {
                    let then = FollowUp {
                        at,
                        choice: plan.choices[j].clone(),
                    };
                    let (mut done, mut failed) = (0u32, 0u32);
                    for (run, _) in &members {
                        match play(i, *run, &then) {
                            Ok(answers) => done += u32::from(reached(plan, i, &answers)),
                            Err(_) => failed += 1,
                        }
                    }
                    next.push(NextMove {
                        choice: plan.name(j),
                        runs: n,
                        failed,
                        reached: f64::from(done) / f64::from(n),
                    });
                }
            }
            responses.push(Response {
                step: first,
                runs: n,
                share: f64::from(n) / f64::from(total.max(1)),
                wait: f64::from(hits) / f64::from(n),
                next,
            });
        }
        moves.push(MoveRounds {
            choice: plan.name(i),
            next_at: at,
            runs: total,
            responses,
            other,
        });
    }
    let mut players: Vec<Player> = did
        .into_iter()
        .map(|(entity, events)| {
            let mut did: Vec<Did> = events
                .into_iter()
                .map(|(event, runs)| Did { event, runs })
                .collect();
            did.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| a.event.cmp(&b.event)));
            Player { entity, did }
        })
        .collect();
    let subject = &plan.ask.subject;
    if !players.iter().any(|p| p.entity == *subject) {
        players.push(Player {
            entity: subject.clone(),
            did: Vec::new(),
        });
    }
    players.sort_by(|a, b| {
        let runs = |p: &Player| p.did.iter().map(|d| d.runs).sum::<u32>();
        runs(b).cmp(&runs(a)).then_with(|| a.entity.cmp(&b.entity))
    });
    Ok(Rounds {
        job: job.to_owned(),
        lead: plan.lead.clone(),
        players,
        moves,
        unplayed,
    })
}

/// The choices that can follow move `i`: those of the comparison for the same person that
/// put something on the clock, each template once, in the order asked.
fn followers(plan: &Plan, i: usize) -> Vec<usize> {
    let subject = &plan.choices[i].subject;
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for (j, c) in plan.choices.iter().enumerate() {
        if c.subject == *subject
            && matches!(&c.change, Change::Inject(v) if !v.is_empty())
            && !seen.contains(&&c.template)
        {
            seen.push(&c.template);
            out.push(j);
        }
    }
    out
}
