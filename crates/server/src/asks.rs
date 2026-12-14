//! The scheduled job `read-asks` (issue #127): every 30 minutes in the sync stage, before
//! the situations pass, a model reads for an ask each message from a person you model to
//! you that the rule found none in, through the door `D`. Without a door that allows
//! records, nothing is read here and the pass reads by the rule alone.
//!
//! A run calls the model at most [`asks::MODEL_READS`] times; the rest wait for the next
//! run. It holds the situations lock, so the pass never reads the same message at once.
//! The pass, not this job, writes the people events.

use advisor::situations::Advisor;
use advisor::situations::asks::{self, ByGateway};
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};

use crate::remember::Door;
use crate::{situations, wire};

fn read<D: Door>(cx: &JobContext<'_>) -> Result<(), String> {
    let Some(gateway) = D::gateway(cx.db)? else {
        return Ok(());
    };
    let lock = situations::writing(cx.db.root());
    let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
    let world = wire::world(cx.db)?;
    let advisor = Advisor::new(cx.db, &world, Vec::new()).map_err(|e| e.to_string())?;
    advisor
        .read_asks(Some(&ByGateway(&gateway)), cx.now)
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", asks::ASKS))
}

/// The job, with the model door `D`. Registered before the situations pass.
pub fn jobs<D: Door>() -> JobModule {
    JobModule {
        name: "read-asks",
        jobs: vec![JobSpec {
            name: "read-asks",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Sync,
            run: read::<D>,
        }],
    }
}
