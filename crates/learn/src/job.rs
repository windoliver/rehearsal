//! The jobs learn registers on the scheduler (Build 15), through package 1.4's registry.
//!
//! - `refit`, weekly: every fitted base rate is refit, behind the gate.
//! - `calibrate`, weekly: every calibration map is refit, behind the gate.
//! - `propose`, weekly: the week's proposal, when a proposer and a replay are wired.
//! - `revise`, every 30 minutes: what must not wait a week. Demotion is immediate, so
//!   the ladder is evaluated; rules are checked against the records; memory's proposed
//!   card edits are reviewed and the edit applied last is watched, when a card replay is
//!   wired; assumed values are checked for misses; lessons are credited; and a kind that
//!   changed has the backtests of its readers re-run.
//!
//! What the jobs need beyond the data folder comes from a [`Wire`]. [`Packs`] reads the
//! schema from the folder's packs and wires no model: the persona that replays cards and
//! prompt sets is package 3.3's, so until it is wired those steps wait.
//!
//! A job's error says what failed and carries no text from your records.

use std::collections::BTreeSet;
use std::path::Path;

use kernel::api::StoreError;
use kernel::nouns::{EntityId, Time};
use kernel::schema::{Manifest, Pack, Schema, load_pack};
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence, scheduled, unpause};
use scoring::ledger::Ledger;
use store::Db;
use store::rusqlite::params;

use crate::Learn;
use crate::edit::CardReplay;
use crate::kinds::{Backtest, ByLedger};
use crate::proposal::{PromptReplay, PromptSet, Proposer};

/// What learn's jobs are wired to.
pub trait Wire {
    /// The schema of the folder's packs.
    fn schema(db: &Db) -> Result<Schema, String>;

    /// What replays a card on a settled forecast.
    fn card_replay(_db: &Db) -> Option<Box<dyn CardReplay + '_>> {
        None
    }

    /// The prompt set to start from, who proposes a change, and what replays a set.
    #[allow(clippy::type_complexity)]
    fn prompts(
        _db: &Db,
    ) -> Option<(
        PromptSet,
        Box<dyn Proposer + '_>,
        Box<dyn PromptReplay + '_>,
    )> {
        None
    }

    /// A behaviour's backtest, re-run when a kind it reads changes.
    fn backtest(_db: &Db) -> Box<dyn Backtest + '_> {
        Box::new(ByLedger)
    }
}

/// The folder's packs, and no model.
pub struct Packs;

/// The packs folder in a data folder.
const PACKS: &str = "packs";

impl Wire for Packs {
    fn schema(db: &Db) -> Result<Schema, String> {
        schema_of(&db.root().join(PACKS))
    }
}

/// Every pack in `dir`, each loaded after the packs its manifest uses and with only those,
/// as the server loads them, merged into one schema.
fn schema_of(dir: &Path) -> Result<Schema, String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(Schema::default());
    };
    let mut folders: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("pack.yaml").is_file())
        .collect();
    folders.sort();
    let mut waiting = Vec::new();
    for folder in folders {
        let uses = manifest_uses(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        waiting.push((folder, uses));
    }
    let mut loaded: Vec<Pack> = Vec::new();
    while !waiting.is_empty() {
        let ready = waiting.iter().position(|(_, uses)| {
            uses.iter()
                .all(|u| loaded.iter().any(|p| p.manifest.pack == *u))
        });
        let Some(i) = ready else {
            let names: Vec<String> = waiting
                .iter()
                .map(|(f, uses)| format!("{} (uses {})", f.display(), uses.join(", ")))
                .collect();
            return Err(format!(
                "these packs use a pack that is not there: {}",
                names.join("; ")
            ));
        };
        let (folder, uses) = waiting.remove(i);
        let used: Vec<&Pack> = loaded
            .iter()
            .filter(|p| uses.contains(&p.manifest.pack))
            .collect();
        let pack = load_pack(&folder, &used).map_err(|e| format!("{}: {e}", folder.display()))?;
        loaded.push(pack);
    }
    let mut schema = Schema::default();
    for pack in &loaded {
        let problems = schema.merge(&pack.schema);
        if !problems.is_empty() {
            return Err(format!(
                "pack {}: {}",
                pack.manifest.pack,
                problems.join("; ")
            ));
        }
    }
    Ok(schema)
}

fn manifest_uses(folder: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(folder.join("pack.yaml")).map_err(|e| e.to_string())?;
    let manifest: Manifest =
        serde_saphyr::from_str(&text).map_err(|e| format!("pack.yaml: {e}"))?;
    Ok(manifest.uses)
}

/// The once-only passes learn has run in this data folder.
const PASSES: &str = "CREATE TABLE IF NOT EXISTS learn_passes (
    name TEXT PRIMARY KEY,
    done_at INTEGER NOT NULL
) STRICT";

const PACKS_PASS: &str = "revise-packs-276";

/// #276: before the fix, `revise` handed every pack loaded so far to the next, so a folder
/// with three packs or more failed with "defined twice" and the job paused. Once per data
/// folder, at the server's start: a `revise` paused that way runs again. Any other paused
/// job, or a `revise` paused for another reason or later, stays paused. True if it was let
/// run again.
pub fn rerun_revise_paused_on_packs(db: &Db, now: Time) -> Result<bool, StoreError> {
    db.write_sql(|tx| tx.execute(PASSES, []))?;
    let done: bool = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) > 0 FROM learn_passes WHERE name = ?1",
            [PACKS_PASS],
            |r| r.get(0),
        )
    })?;
    if done {
        return Ok(false);
    }
    let on_packs = scheduled(db)?.into_iter().any(|job| {
        job.name == "revise"
            && job.state == "paused"
            && job.last_error.is_some_and(|e| {
                e.starts_with("learn: the packs: ") && e.contains("is defined twice")
            })
    });
    let rerun = on_packs && unpause(db, "revise", now)?;
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO learn_passes (name, done_at) VALUES (?1, ?2)",
            params![PACKS_PASS, now.0],
        )
    })?;
    Ok(rerun)
}

pub fn module<W: Wire>() -> JobModule {
    JobModule {
        name: "learn",
        jobs: vec![
            JobSpec {
                name: "refit",
                every: cadence::WEEKLY,
                stage: Stage::Refit,
                run: refit,
            },
            JobSpec {
                name: "calibrate",
                every: cadence::WEEKLY,
                stage: Stage::Refit,
                run: calibrate,
            },
            JobSpec {
                name: "propose",
                every: cadence::WEEKLY,
                stage: Stage::Review,
                run: propose::<W>,
            },
            JobSpec {
                name: "revise",
                every: cadence::EVERY_30_MINUTES,
                stage: Stage::Refit,
                run: revise::<W>,
            },
        ],
    }
}

fn opened<'a>(ctx: &JobContext<'a>) -> Result<(Learn<'a>, Ledger), String> {
    let learn = Learn::open(ctx.db).map_err(|e| format!("learn: {e}"))?;
    let ledger =
        Ledger::read(ctx.db, ctx.now).map_err(|e| format!("learn: the ledger: {}", e.0))?;
    Ok((learn, ledger))
}

fn refit(ctx: &JobContext<'_>) -> Result<(), String> {
    let (learn, ledger) = opened(ctx)?;
    learn
        .refit(&ledger, ctx.now)
        .map_err(|e| format!("learn: refit: {e}"))?;
    Ok(())
}

fn calibrate(ctx: &JobContext<'_>) -> Result<(), String> {
    let (learn, ledger) = opened(ctx)?;
    learn
        .recalibrate(&ledger, ctx.now)
        .map_err(|e| format!("learn: calibration: {e}"))?;
    Ok(())
}

fn propose<W: Wire>(ctx: &JobContext<'_>) -> Result<(), String> {
    let Some((base, proposer, replay)) = W::prompts(ctx.db) else {
        return Ok(());
    };
    let (learn, ledger) = opened(ctx)?;
    learn
        .propose_weekly(&ledger, &base, proposer.as_ref(), replay.as_ref(), ctx.now)
        .map_err(|e| format!("learn: the weekly proposal: {e}"))?;
    Ok(())
}

fn revise<W: Wire>(ctx: &JobContext<'_>) -> Result<(), String> {
    let (learn, ledger) = opened(ctx)?;
    let now: Time = ctx.now;
    let schema = W::schema(ctx.db).map_err(|e| format!("learn: the packs: {e}"))?;
    learn
        .evaluate_all(&schema, &ledger, now)
        .map_err(|e| format!("learn: the ladder: {e}"))?;
    learn
        .check_rules(&ledger, now)
        .map_err(|e| format!("learn: checking rules: {e}"))?;
    if let Some(replay) = W::card_replay(ctx.db) {
        let subjects: BTreeSet<EntityId> = ledger
            .forecasts()
            .iter()
            .map(|f| f.question.subject.clone())
            .collect();
        for entity in subjects {
            learn
                .watch(&ledger, &entity, replay.as_ref(), now)
                .map_err(|e| format!("learn: watching the card edit of {entity}: {e}"))?;
            learn
                .review(&ledger, &entity, replay.as_ref(), now)
                .map_err(|e| format!("learn: reviewing card edits of {entity}: {e}"))?;
        }
    }
    learn
        .check_misses(&schema, &ledger, now)
        .map_err(|e| format!("learn: assumed values: {e}"))?;
    learn
        .credit(&ledger, now)
        .map_err(|e| format!("learn: the playbook: {e}"))?;
    learn
        .kinds_changed(&schema, &ledger, W::backtest(ctx.db).as_ref(), now)
        .map_err(|e| format!("learn: kinds: {e}"))?;
    Ok(())
}
