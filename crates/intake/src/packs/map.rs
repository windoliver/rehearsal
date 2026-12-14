//! `map.yaml`, an optional file in a pack: how the map shows the pack's own kinds (issue
//! 172, point 7). It is data for the map alone. The kernel does not read it, and no run or
//! forecast does. Without the file, or without a line of it, the map's defaults apply.
//!
//! ```yaml
//! groups: {The waterfront: [harbour/berth, harbour/office]}
//! depends_on: [harbour/run_by]
//! lead: {harbour/berth: [stay]}
//! ```
use anyhow::{Context, Result, ensure};
use kernel::nouns::{KindId, RelationTypeId, namespace_of};
use kernel::schema::Schema;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub const FILE: &str = "map.yaml";

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OnMap {
    /// A group's name, and the kinds in it. Packs that name one group share it. A kind in
    /// no group is a group of its own.
    pub groups: BTreeMap<String, Vec<KindId>>,
    /// The relations that mean "depends on". When a pack lists any, its other relations
    /// do not count towards how much an entity matters. With none listed, all of them do.
    pub depends_on: Vec<RelationTypeId>,
    /// The attributes of a kind that lead its details, in this order.
    pub lead: BTreeMap<KindId, Vec<String>>,
}

/// The file of the pack `pack` in `dir`, if it has one. It may name only what the pack
/// itself declares.
pub fn read(dir: &Path, pack: &str, schema: &Schema) -> Result<Option<OnMap>> {
    let path = dir.join(FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&path)?;
    let file: OnMap = serde_saphyr::from_str(&text)
        .ok()
        .with_context(|| format!("pack {pack}: {FILE} has `groups`, `depends_on` and `lead`"))?;
    file.check(pack, schema)
        .with_context(|| format!("pack {pack}: {FILE}"))?;
    Ok(Some(file))
}

impl OnMap {
    fn check(&self, pack: &str, schema: &Schema) -> Result<()> {
        let own = |id: &str| namespace_of(id) == Some(pack);
        let kind = |id: &KindId| -> Result<()> {
            ensure!(
                own(id.as_str()) && schema.kinds.contains_key(id),
                "{id} is not a kind of this pack"
            );
            Ok(())
        };
        let mut placed = BTreeSet::new();
        for (name, kinds) in &self.groups {
            ensure!(
                !name.trim().is_empty() && !name.contains(['/', '\n', '\r']),
                "a group needs a name in words"
            );
            for id in kinds {
                kind(id)?;
                ensure!(placed.insert(id), "{id} is in two groups");
            }
        }
        for id in &self.depends_on {
            ensure!(
                own(id.as_str()) && schema.relation_types.contains_key(id),
                "{id} is not a relation of this pack"
            );
        }
        for (id, attributes) in &self.lead {
            kind(id)?;
            for name in attributes {
                ensure!(
                    schema.kinds[id].attributes.contains_key(name),
                    "{id} has no attribute {name}"
                );
            }
        }
        Ok(())
    }
}

/// What every installed pack says about the map, together.
#[derive(Clone, Debug, Default)]
pub struct Tuning {
    group: BTreeMap<KindId, String>,
    lead: BTreeMap<KindId, Vec<String>>,
    /// The packs that list relations, and the relations they list.
    choosy: BTreeSet<String>,
    depends_on: BTreeSet<RelationTypeId>,
}

impl Tuning {
    /// The packs in a data folder.
    pub fn read(root: &Path, schema: &Schema) -> Result<Tuning> {
        let mut out = Tuning::default();
        let Ok(entries) = fs::read_dir(root.join("packs")) else {
            return Ok(out);
        };
        let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs.iter().filter(|d| d.join(FILE).is_file()) {
            let pack = super::manifest(dir)?.pack;
            let Some(file) = read(dir, &pack, schema)? else {
                continue;
            };
            for (name, kinds) in file.groups {
                let name = name.trim();
                out.group
                    .extend(kinds.into_iter().map(|id| (id, name.to_owned())));
            }
            out.lead.extend(file.lead);
            if !file.depends_on.is_empty() {
                out.choosy.insert(pack);
                out.depends_on.extend(file.depends_on);
            }
        }
        Ok(out)
    }

    /// The group a pack puts this kind in.
    pub fn group(&self, kind: &KindId) -> Option<&str> {
        self.group.get(kind).map(String::as_str)
    }

    pub fn lead(&self, kind: &KindId) -> &[String] {
        self.lead.get(kind).map_or(&[], Vec::as_slice)
    }

    /// Whether what this relation points to matters more for it.
    pub fn depends(&self, relation: &RelationTypeId) -> bool {
        let choosy = namespace_of(relation.as_str()).is_some_and(|p| self.choosy.contains(p));
        !choosy || self.depends_on.contains(relation)
    }
}
