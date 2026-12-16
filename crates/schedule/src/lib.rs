//! One job table and the scheduler (design §08 "Simulation job" and "Scheduled job",
//! package 1.4).
//!
//! - [`JobTable`]: run sets. A job is queued, running, done or failed; each seed has its
//!   own state and tries. A failed run is retried once on the same seed, then shown as
//!   failed; the report counts every seed asked for, done or failed. At start the server
//!   calls [`JobTable::resume`], which puts every run that was in flight back in the
//!   queue.
//! - [`Jobs`]: the registry of scheduled jobs. Each package adds one [`JobModule`]; a job
//!   name registered twice fails, and the message names both modules.
//! - [`Scheduler`]: each job on its cadence ([`cadence`]). A missed job runs once at the
//!   next start, in the order of its [`Stage`]: sync, settle, consolidate, refit, review.
//!   A job that fails [`PAUSE_AFTER`] times is paused and shown with its last error, and
//!   does not run again by itself.
//! - [`snapshot`]: the daily snapshot, the one scheduled job this package registers.
//!
//! The tables are the store's (`jobs`, `job_seeds`, `schedule`), reached through
//! [`store::Db::read_sql`] and [`store::Db::write_sql`]. The store has no column for a
//! scheduled job's last error, so this crate keeps one table of its own,
//! `schedule_errors`, made when the scheduler starts.

#![forbid(unsafe_code)]

pub mod cadence;
mod clock;
mod registry;
mod scheduler;
pub mod snapshot;
mod table;

pub use clock::{Clock, ManualClock, SystemClock};
pub use registry::{Duplicate, JobContext, JobFn, JobModule, JobSpec, Jobs, Stage, unique};
pub use scheduler::{PAUSE_AFTER, RETRY_AFTER, Ran, ScheduledJob, Scheduler, scheduled, unpause};
#[cfg(feature = "first-wording")]
pub use table::FirstWording;
pub use table::{JobTable, Lease, QueuedJob, Report, Seed, SeedRow, SeedState, TRIES_PER_SEED};
