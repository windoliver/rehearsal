//! Futures (issue 258): a day that differs in kind from the one a comparison plays.
//!
//! The sensitivity runs move one saved number between the ends of its range: one world
//! with error bars. A future is a named world of its own, such as "the supplier slips a
//! week", for every entity of one kind. It is a short list of changes a choice of that
//! kind could already make: an input a behaviour declares settable, set to a value, or a
//! declared event put on the clock. A future names no change its pack does not allow; one
//! that does is refused with the reason.
//!
//! - A pack names futures in its `futures/` folder; you name yours in the browser. At most
//!   [`PER_KIND`] for one kind, the pack's and yours together, each of at most
//!   [`CHANGES`] changes.
//! - Compare plays the same choices under each future only when you ask
//!   ([`crate::situations::Advisor::run_futures`]): one run set per future, with the
//!   comparison's own frame, seed and run counts, and no sensitivity runs of its own.
//!   What it shows is one row per future: the lead holds, or it changes to another choice
//!   ([`Says`]).
//! - A future may name one trigger about its kind as its early sign. When that trigger
//!   raises a situation, Today says which future it points to ([`signs`]).
//!
//! In a run, a future's settings are put in the world, for every entity of its kind,
//! after the comparison's own inputs; a choice that sets the same input for its subject
//! still has its own value there. Its events are put on the clock after each choice's own,
//! for the comparison's subject. Nothing here changes a share, a ranking or a
//! recommendation of the comparison itself.

use std::collections::BTreeMap;
use std::fs;

use kernel::nouns::{ChoiceTemplateId, Inject, KindId, Setting, Time, Value};
use kernel::schema::{Pack, Schema};
use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

use crate::runs::{PairedOrder, Shown};
use crate::situations::{Error, Result};
use crate::triggers::{Raises, Template};

/// The most futures for one kind, a pack's and yours together.
pub const PER_KIND: usize = 3;
/// The most changes in one future.
pub const CHANGES: usize = 4;
/// The most characters of what a future is about.
pub const WORDS: usize = 120;
/// Yours are named `yours/1`, `yours/2`, and so on.
pub const YOURS: &str = "yours";

/// A future as a pack or you name it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Future {
    pub future: String,
    #[serde(rename = "for")]
    pub for_kind: KindId,
    /// What is different, in a few words.
    pub about: String,
    pub changes: Vec<FutureChange>,
    /// A trigger about its kind that is an early sign of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign: Option<String>,
}

/// One change of a future: what a choice may already do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FutureChange {
    Set(Setting),
    Inject(Inject),
}

impl Future {
    pub fn yours(&self) -> bool {
        self.future
            .strip_prefix(YOURS)
            .is_some_and(|rest| rest.starts_with('/'))
    }

    pub fn settings(&self) -> impl Iterator<Item = &Setting> {
        self.changes.iter().filter_map(|c| match c {
            FutureChange::Set(s) => Some(s),
            FutureChange::Inject(_) => None,
        })
    }

    pub fn injects(&self) -> impl Iterator<Item = &Inject> {
        self.changes.iter().filter_map(|c| match c {
            FutureChange::Inject(i) => Some(i),
            FutureChange::Set(_) => None,
        })
    }
}

/// A future you name in the browser, before it has a name of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    #[serde(rename = "for")]
    pub for_kind: KindId,
    pub about: String,
    pub changes: Vec<FutureChange>,
    #[serde(default)]
    pub sign: Option<String>,
}

/// Whether every change of `f` is one its kind's choices may already make: a settable
/// input of one of its kind's behaviours, to a value that behaviour still runs with, or a
/// declared event with declared fields. The reason when not.
pub fn allowed(f: &Future, schema: &Schema) -> std::result::Result<(), String> {
    let at = format!("future {}", f.future);
    if !schema.kinds.contains_key(&f.for_kind) {
        return Err(format!("{at}: kind {} is not declared", f.for_kind));
    }
    if f.changes.is_empty() {
        return Err(format!("{at}: it changes nothing"));
    }
    if f.changes.len() > CHANGES {
        return Err(format!(
            "{at}: it has {} changes, and a future has at most {CHANGES}",
            f.changes.len()
        ));
    }
    let forms = forms::voice::forms();
    for change in &f.changes {
        match change {
            FutureChange::Set(s) => {
                let Some(b) = schema.behaviours.get(&s.behaviour) else {
                    return Err(format!(
                        "{at}: it sets an input of {}, which is not declared",
                        s.behaviour
                    ));
                };
                if b.kind != f.for_kind {
                    return Err(format!(
                        "{at}: {} belongs to {}, not {}",
                        s.behaviour, b.kind, f.for_kind
                    ));
                }
                if !b.settable.contains(&s.input) {
                    return Err(format!(
                        "{at}: it sets `{}`, which {} does not declare settable",
                        s.input, s.behaviour
                    ));
                }
                if !matches!(s.value, Value::Number(n) if n.is_finite()) {
                    return Err(format!("{at}: `{}` takes a number", s.input));
                }
                let mut params = b.params.clone();
                params.insert(s.input.to_string(), s.value.clone());
                forms
                    .build(b, &params)
                    .map_err(|why| format!("{at}: {why}"))?;
            }
            FutureChange::Inject(i) => {
                let Some(et) = schema.event_types.get(&i.event) else {
                    return Err(format!(
                        "{at}: it puts in {}, which is not declared",
                        i.event
                    ));
                };
                if let Some(field) = i.fields.keys().find(|k| !et.fields.contains_key(*k)) {
                    return Err(format!("{at}: {} has no field `{field}`", i.event));
                }
            }
        }
    }
    Ok(())
}

/// Whether `f` may be named: a few words on one line, changes its pack allows, and an
/// early sign, if any, that is a trigger raising a situation about its kind.
pub fn check(
    f: &Future,
    schema: &Schema,
    triggers: &[Template],
) -> std::result::Result<(), String> {
    let about = f.about.trim();
    if about.is_empty() {
        return Err("say in a few words what is different".into());
    }
    if about.contains(['\n', '\r']) {
        return Err("what is different fits on one line".into());
    }
    if about.chars().count() > WORDS {
        return Err(format!("what is different fits in {WORDS} characters"));
    }
    allowed(f, schema)?;
    if let Some(sign) = &f.sign
        && !triggers
            .iter()
            .any(|t| t.trigger == *sign && t.about == f.for_kind && t.raises == Raises::Situation)
    {
        return Err(format!(
            "future {}: its early sign {sign} is no trigger that raises a situation about {}",
            f.future, f.for_kind
        ));
    }
    Ok(())
}

/// The futures of these packs, and why any did not load: one that does not read, is not
/// named for its pack, names a change its pack does not allow or an early sign that is no
/// trigger about its kind, or is past the [`PER_KIND`] of its kind, is left out with the
/// reason.
pub fn load(packs: &[Pack], triggers: &[Template]) -> (Vec<Future>, Vec<String>) {
    let mut found: Vec<Future> = Vec::new();
    let mut problems = Vec::new();
    for pack in packs {
        let Ok(entries) = fs::read_dir(pack.dir.join("futures")) else {
            continue;
        };
        let mut files: Vec<_> = entries
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
            .collect();
        files.sort();
        let own = format!("{}/", pack.manifest.pack);
        for path in files {
            let name = format!(
                "{}/futures/{}",
                pack.manifest.pack,
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            let parsed = fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| serde_saphyr::from_str::<Future>(&text).map_err(|e| e.to_string()))
                .and_then(|f| {
                    if !f.future.starts_with(&own) {
                        return Err(format!("{} is not named {own}…", f.future));
                    }
                    check(&f, &pack.full, triggers).map(|()| f)
                });
            match parsed {
                Ok(f) if found.iter().any(|g| g.future == f.future) => {
                    problems.push(format!("{name}: {} is named twice", f.future));
                }
                Ok(f) => found.push(f),
                Err(why) => problems.push(format!("{name}: {why}")),
            }
        }
    }
    found.sort_by(|a, b| a.future.cmp(&b.future));
    let mut per_kind: BTreeMap<KindId, usize> = BTreeMap::new();
    found.retain(|f| {
        let n = per_kind.entry(f.for_kind.clone()).or_default();
        *n += 1;
        if *n > PER_KIND {
            problems.push(format!(
                "{}: {} already has {PER_KIND} futures",
                f.future, f.for_kind
            ));
        }
        *n <= PER_KIND
    });
    (found, problems)
}

/// The futures named for one kind.
pub fn of_kind<'f>(named: &'f [Future], kind: &KindId) -> Vec<&'f Future> {
    named.iter().filter(|f| f.for_kind == *kind).collect()
}

/// The futures a trigger about `kind` is an early sign of.
pub fn signs<'f>(named: &'f [Future], trigger: &str, kind: &KindId) -> Vec<&'f Future> {
    named
        .iter()
        .filter(|f| f.for_kind == *kind && f.sign.as_deref() == Some(trigger))
        .collect()
}

// ---------------------------------------------------------------------------
// Yours

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS advisor_futures (
    future TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body)),
    named_at INTEGER NOT NULL,
    removed_at INTEGER
) STRICT;
";

fn present(db: &Db) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'advisor_futures')",
            [],
            |r| r.get(0),
        )
    })?)
}

fn body(text: String) -> rusqlite::Result<Future> {
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

/// The futures you named, oldest first.
pub fn yours(db: &Db) -> Result<Vec<Future>> {
    if !present(db)? {
        return Ok(Vec::new());
    }
    Ok(db.read_sql(|c| {
        c.prepare(
            "SELECT body FROM advisor_futures WHERE removed_at IS NULL ORDER BY named_at, future",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|text| text.and_then(body))
        .collect()
    })?)
}

/// A pack's futures, then yours.
pub fn named(db: &Db, packs: Vec<Future>) -> Result<Vec<Future>> {
    let mut all = packs;
    all.extend(yours(db)?);
    Ok(all)
}

/// Name a future of your own: checked as a pack's is, and refused once its kind has
/// [`PER_KIND`], `packs` among them. Nothing is written when it is refused.
pub fn name(
    db: &Db,
    schema: &Schema,
    triggers: &[Template],
    packs: &[Future],
    draft: Draft,
    now: Time,
) -> Result<Future> {
    let mut all = packs.to_vec();
    all.extend(yours(db)?);
    // A removed future keeps its name, so a run set played under it is never mistaken
    // for one played under a new one.
    let ever: Vec<String> = if present(db)? {
        db.read_sql(|c| {
            c.prepare("SELECT future FROM advisor_futures")?
                .query_map([], |r| r.get(0))?
                .collect()
        })?
    } else {
        Vec::new()
    };
    let next = ever
        .iter()
        .filter_map(|f| {
            f.strip_prefix(YOURS)?
                .strip_prefix('/')?
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or(0)
        + 1;
    let f = Future {
        future: format!("{YOURS}/{next}"),
        for_kind: draft.for_kind,
        about: draft.about.trim().to_owned(),
        changes: draft.changes,
        sign: draft.sign.filter(|s| !s.trim().is_empty()),
    };
    check(&f, schema, triggers).map_err(Error::Invalid)?;
    if of_kind(&all, &f.for_kind).len() >= PER_KIND {
        return Err(Error::Refused(format!(
            "{} already has {PER_KIND} futures: remove one of yours first",
            f.for_kind
        )));
    }
    let text = serde_json::to_string(&f).map_err(|e| Error::Store(e.to_string()))?;
    db.write_sql(|tx| {
        tx.execute_batch(SCHEMA)?;
        tx.execute(
            "INSERT INTO advisor_futures (future, kind, body, named_at) VALUES (?1, ?2, ?3, ?4)",
            params![f.future, f.for_kind.as_str(), text, now.0],
        )
    })?;
    Ok(f)
}

/// Remove a future of yours. A run set already played under it keeps it.
pub fn remove(db: &Db, future: &str, now: Time) -> Result<()> {
    let found: Option<String> = if present(db)? {
        db.read_sql(|c| {
            c.query_row(
                "SELECT future FROM advisor_futures WHERE future = ?1 AND removed_at IS NULL",
                [future],
                |r| r.get(0),
            )
            .optional()
        })?
    } else {
        None
    };
    if found.is_none() {
        return Err(Error::Invalid(format!(
            "{future} is not a future of yours: a pack's futures are changed in the pack"
        )));
    }
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE advisor_futures SET removed_at = ?2 WHERE future = ?1",
            params![future, now.0],
        )
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// One row per future

/// What the comparison under one future says of the lead.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "says", rename_all = "snake_case")]
pub enum Says {
    /// Its runs are not all played yet.
    Running,
    /// The choice that leads the comparison leads under this future too.
    Holds { leader: ChoiceTemplateId },
    /// Another choice leads under it. `from` is none when no single choice led the
    /// comparison.
    Changes {
        from: Option<ChoiceTemplateId>,
        to: ChoiceTemplateId,
    },
    /// No single choice leads under it: these share the top score, or none has a run.
    NoLead { tied: Vec<ChoiceTemplateId> },
}

/// The comparison's choices played under one future, beside the comparison as played.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub future: Future,
    pub job: String,
    pub state: String,
    pub needs_budget: Option<String>,
    /// Runs played and asked for under it.
    pub done: u32,
    pub asked: u32,
    pub says: Says,
    /// Each choice's share of the lead outcome under it, in the order asked.
    pub shares: Vec<(ChoiceTemplateId, f64)>,
    /// The top two under it, paired on matching runs.
    pub order: Option<PairedOrder>,
}

impl Row {
    pub fn new(future: Future, base: &Shown, under: &Shown) -> Row {
        Row {
            future,
            job: under.job.clone(),
            state: under.state.clone(),
            needs_budget: under.needs_budget.clone(),
            done: under.runs.done + under.runs.failed,
            asked: under.runs.asked,
            says: says(base, under),
            shares: under
                .choices
                .iter()
                .map(|c| (c.choice.clone(), c.lead.share))
                .collect(),
            order: under.order.clone(),
        }
    }
}

/// The choices with the top score, among those with a run.
fn top(s: &Shown) -> Vec<ChoiceTemplateId> {
    let played = s.choices.iter().filter(|c| c.done > 0);
    let Some(best) = played.clone().map(|c| c.score).reduce(f64::max) else {
        return Vec::new();
    };
    played
        .filter(|c| (c.score - best).abs() <= 1e-12)
        .map(|c| c.choice.clone())
        .collect()
}

/// Whether the lead holds under a future: the choice with the top score under it, beside
/// the one with the top score in the comparison.
pub fn says(base: &Shown, under: &Shown) -> Says {
    if under.state != "done" {
        return Says::Running;
    }
    let from = match &top(base)[..] {
        [one] => Some(one.clone()),
        _ => None,
    };
    match &top(under)[..] {
        [one] if Some(one) == from.as_ref() => Says::Holds {
            leader: one.clone(),
        },
        [one] => Says::Changes {
            from,
            to: one.clone(),
        },
        tied => Says::NoLead {
            tied: tied.to_vec(),
        },
    }
}
