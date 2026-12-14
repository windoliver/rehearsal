//! Package 3.6. Shipped files, CLI folders and browser uploads all use the
//! same snapshot, kernel checks and set-up keys.
mod folder;
pub mod map;
mod record;

pub use folder::Folder;
pub use record::list;

use anyhow::{Context, Result, ensure};
use kernel::schema::{
    Manifest, Pack, Schema,
    checks::{PointCheck, Tier, check_pack},
    load_pack,
};
use record::Pin;
use std::{collections::BTreeMap, fs, path::Path};
use store::Db;

/// Archived entities remain visible. The YAML and card write paths share
/// this guard, including an edit which would move an entity to a new kind.
pub(crate) fn writable(db: &Db, kind: &kernel::nouns::KindId) -> Result<()> {
    if let Some(name) = kernel::nouns::namespace_of(kind.as_str()) {
        ensure!(
            !db.archived_packs()?.contains(name),
            "Pack {name} is archived and read-only"
        );
    }
    Ok(())
}

static SHIPPED: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/packs.rs"));

fn manifest(path: &Path) -> Result<Manifest> {
    let raw = fs::read_to_string(path.join("pack.yaml"))
        .context("Select a folder containing pack.yaml")?;
    Ok(serde_saphyr::from_str(&raw).context("Invalid pack.yaml")?)
}

fn dependencies<'a>(m: &Manifest, installed: &'a [Pack]) -> Result<Vec<&'a Pack>> {
    m.uses
        .iter()
        .map(|name| {
            ensure!(name != &m.pack, "A pack cannot depend on itself");
            installed
                .iter()
                .find(|p| p.manifest.pack == *name)
                .with_context(|| format!("{} needs pack {name}", m.pack))
        })
        .collect()
}

fn check(db: &Db, folder: &Folder, installed: &[Pack]) -> Result<Pin> {
    folder.prepare_manifest()?;
    let dir = folder.path();
    let m = manifest(&dir)?;
    ensure!(m.pack != "yours", "yours is reserved for loose kind files");
    let used = dependencies(&m, installed)?;
    let pack = load_pack(&dir, &used)?;
    folder.check_fixture()?;
    let mut checks = vec![PointCheck {
        point: "source",
        check: &|pack, _| {
            sources::files::table::pack_mappings(pack)
                .err()
                .unwrap_or_default()
        },
    }];
    if dir.join("rubrics").is_dir() {
        checks.push(PointCheck {
            point: "rubric",
            check: &judge::point::check,
        });
    }
    let report = check_pack(&dir, &used, &forms::all(), &checks);
    ensure!(
        report.tier != Tier::Rejected,
        "{}",
        report.reasons.join("; ")
    );
    map::read(&dir, &m.pack, &pack.schema)?;

    // Validate consumers too. An upgrade cannot take away a kind another
    // installed pack still references, or introduce a cycle in uses.
    let mut schema = Schema::default();
    let mut loaded = Vec::new();
    let mut waiting: Vec<_> = installed
        .iter()
        .filter(|p| p.manifest.pack != m.pack)
        .chain([&pack])
        .collect();
    while !waiting.is_empty() {
        let index = waiting
            .iter()
            .position(|p| dependencies(&p.manifest, &loaded).is_ok())
            .context("Cyclic pack dependency")?;
        let next = waiting.remove(index);
        let used = dependencies(&next.manifest, &loaded)?;
        let checked = load_pack(&next.dir, &used)?;
        let conflicts = schema.merge(&checked.schema);
        ensure!(conflicts.is_empty(), "{}", conflicts.join("; "));
        loaded.push(checked);
    }
    Pin::new(db, &pack, folder.hash(), report.tier, &schema, &loaded)
}

pub fn add(db: &Db, folder: Folder, installed: &[Pack]) -> Result<(String, String)> {
    record::init(db)?;
    let pin = check(db, &folder, installed)?;
    let dir = db.root().join("packs");
    fs::create_dir_all(&dir)?;
    ensure!(
        dir.symlink_metadata()?.is_dir(),
        "Expected a local packs directory"
    );
    let dest = installed
        .iter()
        .find(|p| p.manifest.pack == pin.name)
        .map(|p| p.dir.clone())
        .unwrap_or_else(|| dir.join(&pin.name));
    ensure!(
        !dest.exists() || manifest(&dest)?.pack == pin.name,
        "Another pack occupies that folder"
    );
    folder.publish(&dest, || pin.save(db, true))?;
    Ok((pin.name, pin.hash))
}

/// Called under the server's folder lock, before publishing the port. Existing
/// installs (including archives and explicit upgrades) win over bundled data.
pub fn start(db: &Db, mut installed: Vec<Pack>) -> Result<()> {
    record::init(db)?;
    for pack in &installed {
        if !record::pinned(db, &pack.manifest.pack)? {
            let folder = Folder::copy(db, &pack.dir)?;
            check(db, &folder, &installed)?.save(db, false)?;
        }
    }
    let mut shipped = BTreeMap::new();
    for &(path, bytes) in SHIPPED {
        if let Some((name, file)) = path.split_once('/') {
            shipped
                .entry(name)
                .or_insert_with(Vec::new)
                .push((file, bytes));
        }
    }
    let mut waiting = Vec::new();
    for (name, files) in shipped {
        if record::pinned(db, name)? {
            continue;
        }
        let mut folder = Folder::new(db)?;
        for (file, bytes) in files {
            folder.put(file, bytes)?;
        }
        folder.prepare_manifest()?;
        let m = manifest(&folder.path())?;
        ensure!(m.pack == name, "Unexpected shipped pack name");
        waiting.push((m, folder));
    }
    while !waiting.is_empty() {
        let index = waiting
            .iter()
            .position(|(m, _)| dependencies(m, &installed).is_ok())
            .context("Missing dependency in shipped packs")?;
        let (m, folder) = waiting.remove(index);
        let (name, _) = add(db, folder, &installed)?;
        installed.push(load_pack(
            &db.root().join("packs").join(name),
            &dependencies(&m, &installed)?,
        )?);
    }
    Ok(())
}
