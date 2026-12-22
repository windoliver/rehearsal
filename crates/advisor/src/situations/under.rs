//! A situation's choices played under futures (issue 258), only when you ask: one run set
//! per future, made from the comparison's own plan, so each plays the same choices from
//! the same frame, seed, inputs and run counts. What it shows is one row per future
//! beside the comparison as played. It writes no forecast and changes no share, ranking
//! or recommendation of the comparison.

use kernel::nouns::{EntityId, Time};

use super::{Advisor, Error, FutureRun, Result, Situation};
use crate::futures::{self, Future, Row};
use crate::runs::Runner;

impl Advisor<'_> {
    /// Play a situation's choices under each future named for its subject's kind that is
    /// not yet played beside its current run set. Refused, with the reason, before any
    /// run set is made: when the situation is closed, its comparison is not done, its
    /// choices ask different people, no future is named for its kind, or one of them
    /// names a change its pack does not allow. Returns the situation and the run sets it
    /// made, for a worker to play.
    pub fn run_futures(
        &self,
        id: &str,
        named: &[Future],
        now: Time,
    ) -> Result<(Situation, Vec<String>)> {
        let mut s = self.situation(id)?;
        if let Some(why) = self.futures_held(&s, now)? {
            return Err(Error::Refused(why));
        }
        let Some(job) = s.job.clone() else {
            return Err(Error::Refused("there is no comparison".into()));
        };
        let runner = Runner::new(self.db, self.world)?;
        let Some(kind) = self.world.entities.get(&s.subject).map(|e| e.kind.clone()) else {
            return Err(Error::Invalid(format!("{} is not in the world", s.subject)));
        };
        let mine = futures::of_kind(named, &kind);
        if mine.is_empty() {
            return Err(Error::Invalid(format!("no future is named for {kind}")));
        }
        let plans = mine
            .into_iter()
            .take(futures::PER_KIND)
            .filter(|f| !s.futures.iter().any(|r| r.of == job && r.future == **f))
            .map(|f| Ok((f.clone(), runner.plan_under(&job, f)?)))
            .collect::<Result<Vec<_>>>()?;
        let mut made = Vec::new();
        for (future, plan) in plans {
            let run = format!("{}-future-{}", s.id, s.futures.len() + 1);
            runner.create_planned(&run, plan, now)?;
            s.futures.push(FutureRun {
                future,
                job: run.clone(),
                of: job.clone(),
                at: now,
            });
            made.push(run);
        }
        self.save(&s)?;
        Ok((s, made))
    }

    /// Why a situation's choices cannot be played under a future now, if they cannot:
    /// it is closed, it has no comparison, its comparison is still running, or its
    /// choices ask different people or teams.
    pub fn futures_held(&self, s: &Situation, now: Time) -> Result<Option<String>> {
        if !s.state.pending() {
            return Ok(Some(format!(
                "this decision is {}: its choices are no longer compared",
                s.state.name().replace('_', " ")
            )));
        }
        let Some(job) = &s.job else {
            return Ok(Some("there is no comparison to play under a future".into()));
        };
        if s.choices.iter().any(|c| c.candidate.is_some()) {
            return Ok(Some(
                "choices that ask different people or teams are not played under a future".into(),
            ));
        }
        if Runner::new(self.db, self.world)?.shown(job, now)?.state != "done" {
            return Ok(Some(
                "the comparison is still running: futures are played once it is done".into(),
            ));
        }
        Ok(None)
    }

    /// The person who holds back what the runs under its futures found, and why, if there
    /// is one: as for the comparison itself, a run set that has a person speak through a
    /// model, whose fidelity gate is closed.
    pub fn futures_closed(&self, s: &Situation, now: Time) -> Result<Option<(EntityId, String)>> {
        let runner = Runner::new(self.db, self.world)?;
        for job in s.job.iter().chain(s.futures.iter().map(|r| &r.job)) {
            if let Some(found) = self.closed(&runner.plan(job)?, now)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// One row per future played beside the situation's current run set, oldest first.
    pub fn future_rows(&self, s: &Situation, now: Time) -> Result<Vec<Row>> {
        let Some(job) = &s.job else {
            return Ok(Vec::new());
        };
        let current: Vec<&FutureRun> = s.futures.iter().filter(|r| r.of == *job).collect();
        if current.is_empty() {
            return Ok(Vec::new());
        }
        let runner = Runner::new(self.db, self.world)?;
        let base = runner.shown(job, now)?;
        current
            .into_iter()
            .map(|r| {
                let under = runner.shown(&r.job, now)?;
                Ok(Row::new(r.future.clone(), &base, &under))
            })
            .collect()
    }
}
