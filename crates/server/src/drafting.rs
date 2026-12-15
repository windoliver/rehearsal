//! The scheduled job `draft-things` (#184): every 30 minutes in the sync stage, a model
//! drafts the projects, teams and other things your new records name, through the door `D`.
//! They wait in World for your yes. Without a door that allows records nothing is drafted.

use intake::Intake;
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};

use crate::remember::Door;
use crate::wire;

fn draft<D: Door>(cx: &JobContext<'_>) -> Result<(), String> {
    let Some(gateway) = D::gateway(cx.db)? else {
        return Ok(());
    };
    let schema = wire::schema(&wire::packs(cx.db.root())?)?;
    Intake::open(cx.db, schema, cx.now)
        .and_then(|i| i.draft_with(|request| gateway.call(request)))
        .map_err(|e| format!("{e:#}"))
}

/// The job, with the model door `D`.
pub fn jobs<D: Door>() -> JobModule {
    JobModule {
        name: "draft-things",
        jobs: vec![JobSpec {
            name: "draft-things",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Sync,
            run: draft::<D>,
        }],
    }
}
