//! A method can supply words and their provenance, never a rule. Only the
//! normal pack loader can supply a template for a requested link.
use super::{Catalog, Compiled, Entry, Kind, Library, State, Statement};
use anyhow::{Context, Result, ensure};
use kernel::{
    ledger::digest,
    nouns::{Change, Time, namespace_of},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

const PREFIX: &str = "method_";

impl Catalog {
    pub(super) fn link(&self, s: &mut Statement, target: &str, about: &str) {
        if s.state != State::Note {
            return;
        }
        s.compiled = self.template(s.kind, target).filter(|item| match item {
            Compiled::Move(c) => c.for_kind.as_str() == about,
            Compiled::Cue(t) => t.about.as_str() == about,
            Compiled::Measure(q) => q.about.as_str() == about,
            Compiled::Claim(_) => false,
        });
        // Adding questions alone cannot turn a placeholder into a forecast.
        if let Some(Compiled::Move(c)) = &mut s.compiled
            && c.change == Change::Nothing
        {
            c.opens.clear();
        }
        if s.compiled.is_some() {
            s.state = State::InUse;
        }
    }
}

impl Library<'_> {
    /// Export only the notes selected in Methods. The caller supplies neither
    /// paths nor template bodies. A second draft cannot overwrite local edits.
    pub fn draft_pack(&self, ids: &[String], about: &str) -> Result<PathBuf> {
        let cat = self.catalog.context("Select an installed pack kind")?;
        ensure!(cat.kinds.contains(about), "Select an installed pack kind");
        let owner = namespace_of(about).context("Invalid kind")?;
        let notes: Vec<_> = self
            .statements()?
            .into_iter()
            .filter(|s| s.state == State::Note && ids.contains(&s.id))
            .collect();
        ensure!(
            !notes.is_empty() && notes.len() == ids.len(),
            "Select only accepted notes without a template"
        );
        let keys: Vec<_> = notes.iter().map(|s| &s.id).collect();
        let name = format!("{PREFIX}{}", &digest(&(about, keys))[..16]);
        let dir = tempfile::Builder::new()
            .prefix("method-draft-")
            .tempdir_in(self.db.root())?;
        let write = |path: &str, data: &Value| -> Result<()> {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, serde_saphyr::to_string(data)?)?;
            Ok(())
        };
        write(
            "pack.yaml",
            &json!({
                "pack":name, "version":"0.1.0", "kernel":">=1.0 <2.0",
                "purpose":"Reviewed guidance", "uses":[owner],
                "permissions":{"network":"none","model":"none"}, "code":"none"
            }),
        )?;

        let mut citations = BTreeMap::new();
        let mut links = Vec::new();
        for (i, s) in notes.iter().enumerate() {
            let n = i + 1;
            let (folder, stem, key, mut data) = match s.kind {
                Kind::Claim => anyhow::bail!("Claims stay assumptions"),
                Kind::Move => (
                    "choices",
                    format!("move_{n}"),
                    "choice",
                    json!({
                        "for":about, "about":s.text, "change":"nothing", "opens":[]
                    }),
                ),
                // The loader requires a real resolution rule and the advisor
                // needs a clock and a predicate. Keep incomplete YAML inert.
                Kind::Cue => (
                    "drafts/triggers",
                    format!("cue_{n}-v1"),
                    "trigger",
                    json!({
                        "about":about, "text":s.text, "after":null, "within":null,
                        "fires_unless":null, "raises":"situation", "opens":{"questions":[], "choices":[]}
                    }),
                ),
                Kind::Measure => (
                    "drafts/questions",
                    format!("measure_{n}-v1"),
                    "question",
                    json!({
                        "about":about, "text":s.text, "answer":null, "horizon":null,
                        "settle":null, "controlled_by":null
                    }),
                ),
            };
            let target = format!("{name}/{stem}");
            data[key] = json!(target);
            write(&format!("{folder}/{stem}.yaml"), &data)?;
            citations.insert(
                target.clone(),
                json!({
                    "id":s.id, "source":s.name, "origin":s.origin, "label":s.source_label(),
                    "chapter":s.chapter, "section":s.section, "passage":s.passage, "kind":s.kind, "text":s.text
                }),
            );
            links.push(Entry::Pack {
                id: s.id.clone(),
                target,
                about: about.into(),
            });
        }
        write("points.yaml", &json!(citations))?;
        fs::write(dir.path().join("README.md"), include_str!("pack-guide.md"))?;
        self.append(&links)?;
        Ok(dir.keep())
    }
}

/// Offer installed moves alongside a kind's existing choices. Keep the normal
/// advisor limit and its two required roles. Don't create another trigger
/// (which would raise a second situation) or modify a saved decision.
pub fn decision_templates(
    db: &store::Db,
    now: Time,
    world: &mut kernel::engine::World,
    packs: Vec<kernel::schema::Pack>,
) -> Result<Vec<advisor::triggers::Template>> {
    use advisor::triggers::{self, Raises};

    if !packs.iter().any(|p| p.manifest.pack.starts_with(PREFIX)) {
        return Ok(triggers::load(&packs).0);
    }
    let cat = Catalog::installed(db, packs)?;
    let history = Library::new(db, now).with_catalog(&cat).history()?;
    let mut templates: Vec<_> = cat.cues.into_values().collect();
    // For kinds with no situation trigger the advisor uses every choice in
    // the schema. Omit archived and retired moves on that path as well.
    world
        .schema
        .choices
        .retain(|id, _| !history.requested.contains_key(id.as_str()));
    for row in history.rows {
        if row.state != State::InUse {
            continue;
        }
        let Some(Compiled::Move(c)) = row.compiled else {
            continue;
        };
        // Only the point that drafted it supplies the current template.
        // A manual link elsewhere may contain an earlier pack version.
        if history.requested.get(c.choice.as_str()).map(|(id, _)| id) != Some(&row.id) {
            continue;
        }
        for t in &mut templates {
            if t.raises == Raises::Situation
                && t.about == c.for_kind
                && !t.opens.choices.contains(&c.choice)
            {
                t.opens.choices.push(c.choice.clone());
            }
        }
        world.schema.choices.insert(c.choice.clone(), c);
    }
    Ok(templates)
}
