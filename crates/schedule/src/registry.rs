//! The registry of scheduled jobs, and the check every registry shares: a name is
//! registered by one module, and a second fails with a message that names both.
//!
//! A registry is a list of modules. A package adds its own module to the list and edits
//! no one else's (design §15, "How an agent builds one package").

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;

use kernel::nouns::{Span, Time};
use store::Db;

/// What a scheduled job is given when it runs.
pub struct JobContext<'a> {
    /// The data folder's database. `db.root()` is the data folder.
    pub db: &'a Db,
    /// When this run started.
    pub now: Time,
    stop: &'a dyn Fn() -> bool,
    heard: Cell<bool>,
}

impl<'a> JobContext<'a> {
    /// A run that is never asked to stop.
    pub fn new(db: &'a Db, now: Time) -> JobContext<'a> {
        JobContext::until(db, now, &|| false)
    }

    pub(crate) fn until(db: &'a Db, now: Time, stop: &'a dyn Fn() -> bool) -> JobContext<'a> {
        JobContext {
            db,
            now,
            stop,
            heard: Cell::new(false),
        }
    }

    /// True once the server is asked to stop. The server keeps its data folder until the
    /// running job ends, so a job that can run for long asks between two pieces of its
    /// work. On a yes it returns `Ok` and leaves the rest: a job that heard yes stays
    /// due, and runs again at the next start.
    pub fn stopping(&self) -> bool {
        let stop = (self.stop)();
        self.heard.set(self.heard.get() || stop);
        stop
    }

    /// The job asked, and was told to stop.
    pub(crate) fn heard_stop(&self) -> bool {
        self.heard.get()
    }
}

/// A scheduled job's work. An error is shown in `status` as the job's last error, so it
/// says what went wrong and carries no content from your records.
pub type JobFn = fn(&JobContext<'_>) -> Result<(), String>;

/// Where a job falls in the order missed jobs run at the next start (section 08):
/// sync, settle, consolidate, refit, review, then upkeep such as the snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    Sync,
    Settle,
    Consolidate,
    Refit,
    Review,
    Upkeep,
}

/// One scheduled job.
#[derive(Clone, Debug)]
pub struct JobSpec {
    /// Unique across every module.
    pub name: &'static str,
    /// How often it runs: one of [`cadence`](crate::cadence).
    pub every: Span,
    pub stage: Stage,
    pub run: JobFn,
}

/// The scheduled jobs one package registers.
#[derive(Clone, Debug)]
pub struct JobModule {
    /// The module's name, as error messages show it.
    pub name: &'static str,
    pub jobs: Vec<JobSpec>,
}

/// Every registered job, in the order missed jobs run: by stage, then as registered.
#[derive(Clone, Debug)]
pub struct Jobs {
    list: Vec<(&'static str, JobSpec)>,
}

impl Jobs {
    /// The jobs of these modules. A job name registered twice fails, naming both modules.
    pub fn new(modules: Vec<JobModule>) -> Result<Jobs, Duplicate> {
        let mut list = Vec::new();
        for module in modules {
            for job in module.jobs {
                list.push((module.name, job));
            }
        }
        unique(
            "scheduled job",
            list.iter()
                .map(|(module, job)| (job.name.to_owned(), *module)),
        )?;
        list.sort_by_key(|(_, job)| job.stage);
        Ok(Jobs { list })
    }

    /// The jobs, in the order missed jobs run.
    pub fn iter(&self) -> impl Iterator<Item = &JobSpec> {
        self.list.iter().map(|(_, job)| job)
    }

    pub fn get(&self, name: &str) -> Option<&JobSpec> {
        self.iter().find(|job| job.name == name)
    }

    /// The module that registered `name`.
    pub fn module_of(&self, name: &str) -> Option<&'static str> {
        self.list
            .iter()
            .find(|(_, job)| job.name == name)
            .map(|(module, _)| *module)
    }
}

/// A name registered by two modules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duplicate {
    /// What the registry holds: "route", "command" or "scheduled job".
    pub registry: &'static str,
    pub name: String,
    pub first: &'static str,
    pub second: &'static str,
}

impl fmt::Display for Duplicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "two modules register the {} `{}`: `{}` and `{}`. Each name is registered by one \
             module.",
            self.registry, self.name, self.first, self.second
        )
    }
}

impl std::error::Error for Duplicate {}

/// Check that each name comes from one module. `entries` are (name, module) in
/// registration order; the first name seen twice fails.
pub fn unique(
    registry: &'static str,
    entries: impl IntoIterator<Item = (String, &'static str)>,
) -> Result<(), Duplicate> {
    let mut seen: BTreeMap<String, &'static str> = BTreeMap::new();
    for (name, module) in entries {
        if let Some(first) = seen.get(&name) {
            return Err(Duplicate {
                registry,
                name,
                first,
                second: module,
            });
        }
        seen.insert(name, module);
    }
    Ok(())
}
