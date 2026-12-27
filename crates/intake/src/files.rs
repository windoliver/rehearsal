//! The database holds the revisions. YAML is the editable copy. A run pins
//! a revision number on insert, including when two edits share a timestamp.
use crate::Intake;
use anyhow::{Context, Result, ensure};
use ingest::Identities;
use kernel::engine::World;
use kernel::nouns::{Entity, EntityId, KindId, Relation, Time, Value, namespace_of};
use kernel::schema::{AssumedRange, KindDef, Schema, ValueType};
use memory::{Claim, Memory, MemoryError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use store::{
    Db,
    rusqlite::{OptionalExtension, params},
};

const TABLES:&str="
CREATE TABLE IF NOT EXISTS intake_versions (
 seq INTEGER PRIMARY KEY, object TEXT NOT NULL, file TEXT, body TEXT NOT NULL, recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS intake_by_object ON intake_versions(object,seq);
CREATE TABLE IF NOT EXISTS intake_runs (run INTEGER PRIMARY KEY, revision INTEGER NOT NULL, merges TEXT NOT NULL) STRICT;
CREATE TRIGGER IF NOT EXISTS intake_pin AFTER INSERT ON runs BEGIN
 INSERT INTO intake_runs VALUES (new.seq,(SELECT coalesce(max(seq),0) FROM intake_versions),
 (SELECT json_group_object(from_entity,into_entity) FROM ingest_merges WHERE unmerged_at IS NULL));
END;
CREATE TABLE IF NOT EXISTS intake_tags(forecast TEXT, merge_id TEXT, PRIMARY KEY(forecast,merge_id)) STRICT;
CREATE TRIGGER IF NOT EXISTS intake_tag AFTER INSERT ON forecasts BEGIN
 INSERT INTO intake_tags SELECT new.id,id FROM ingest_merges
 WHERE unmerged_at IS NULL AND new.subject IN (from_entity,into_entity);
END;";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    pub when: String,
    pub then: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub to: String,
    pub label: String,
    pub direction: String,
    pub strength: String,
    pub since: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub entity: Entity,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    /// Exact record identifiers scoped to a source account. They are not contact handles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identifiers: Vec<crate::world_import::ConfirmedIdentifier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<AssumedRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prediction: Option<String>,
    #[serde(default)]
    pub statements: Vec<Statement>,
    /// What records said of it, on the day they said it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statuses: Vec<crate::things::Status>,
    /// Inferred rows closed on screen, kept by immutable belief id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<kernel::nouns::BeliefId>,
    #[serde(default)]
    pub links: Vec<Link>,
}

fn described(s: &str) -> bool {
    !s.contains(['\n', '\r'])
        && ["e.g.", "such as", "example", "e.g.,", "like "]
            .iter()
            .any(|word| {
                s.to_lowercase()
                    .split_once(word)
                    .is_some_and(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty())
            })
}

pub(crate) fn validate_kind(d: &KindDef) -> Result<()> {
    ensure!(
        namespace_of(d.kind.as_str()) == Some("yours"),
        "Loose kinds belong to yours/"
    );
    ensure!(
        described(&d.about),
        "Give {} a one-line description with an example (e.g. …)",
        d.kind
    );
    let mut names = BTreeSet::new();
    for k in &d.keys {
        ensure!(
            !k.is_empty() && names.insert(k.to_lowercase()),
            "Duplicate or empty key"
        );
    }
    names.clear();
    for (name, a) in &d.attributes {
        ensure!(
            !name.is_empty()
                && names.insert(name.to_lowercase())
                && !["seq", "entity", "erased"].contains(&name.to_lowercase().as_str())
                && !name.to_lowercase().starts_with("key:"),
            "Invalid attribute name {name}"
        );
        ensure!(
            described(&a.about),
            "Give {name} a one-line description with an example (e.g. …)"
        );
        ensure!(
            a.value_type != ValueType::Number
                || a.unit.as_ref().is_some_and(|u| !u.trim().is_empty()),
            "{name} needs a unit"
        );
        ensure!(
            a.value_type != ValueType::Enum || !a.values.is_empty(),
            "{name} needs allowed values"
        );
    }
    Ok(())
}

impl Profile {
    pub(crate) fn validate(&self, schema: &Schema, ids: &BTreeSet<String>) -> Result<()> {
        let e = &self.entity;
        ensure!(
            !e.id.as_str().is_empty()
                && e.id
                    .as_str()
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "Use letters, digits, underscores and hyphens for entity ids"
        );
        ensure!(!self.name.trim().is_empty(), "Give the entity a name");
        let kind = schema
            .kinds
            .get(&e.kind)
            .context("Entity has an unknown kind")?;
        // Existing world files allow account-scoped thread and channel changes
        // on any card. Other identifiers must be declared by this kind.
        for entry in &self.identifiers {
            if !kind.keys.contains(&entry.key.field) {
                entry.key.check()?;
            }
        }
        crate::identifiers::validate(
            kind,
            self.identifiers
                .iter()
                .map(|i| &i.key)
                .filter(|k| kind.keys.contains(&k.field)),
        )?;
        for (k, v) in &e.keys {
            ensure!(
                kind.keys.contains(k) && !v.trim().is_empty(),
                "Invalid key {k} for {}",
                e.kind
            );
        }
        for (k, v) in &e.stated {
            let a = kind
                .attributes
                .get(k)
                .with_context(|| format!("Unknown attribute {k}"))?;
            let ok = match (&a.value_type, v) {
                (ValueType::Number, Value::Number(n)) => n.is_finite(),
                (ValueType::Text, Value::Text(_)) | (ValueType::Bool, Value::Bool(_)) => true,
                (ValueType::Date, Value::Text(s)) => Time::parse(&format!("{s}T00:00:00Z")).is_ok(),
                (ValueType::Enum, Value::Text(s)) => a.values.contains(s),
                _ => false,
            };
            ensure!(ok, "Invalid value for {k}");
        }
        if let Some(r) = &self.range {
            ensure!(
                r.low.is_finite()
                    && r.high.is_finite()
                    && r.low < r.best
                    && r.best < r.high
                    && r.sure > 0.
                    && r.sure <= 1.,
                "Invalid assumed range"
            );
        }
        for s in &self.statements {
            if let Some(why) = memory::checkable::uncheckable(&s.when, &s.then) {
                anyhow::bail!(why)
            }
        }
        for l in &self.links {
            ensure!(
                l.to != e.id.as_str()
                    && ids.contains(&l.to)
                    && !l.label.trim().is_empty()
                    && matches!(l.direction.as_str(), "up" | "down")
                    && matches!(l.strength.as_str(), "weak" | "medium" | "strong"),
                "Invalid relation to {}",
                l.to
            );
        }
        Ok(())
    }
}

fn put_def(schema: &mut Schema, def: KindDef) {
    let kind = def.kind.clone();
    schema.event_types.extend(def.events.clone());
    for (id, r) in &def.relations {
        let mut relation = r.clone();
        relation.from = kind.clone();
        schema.relation_types.insert(id.clone(), relation);
    }
    schema.kinds.insert(kind, def);
}

impl<'a> Intake<'a> {
    pub fn open(db: &'a Db, schema: Schema, now: Time) -> Result<Self> {
        // From the rows read to the files stored, so no erasure comes in between.
        let _reading = db.read_kinds();
        let mut i = Self::load(db, schema, now, true)?;
        i.load_files()?;
        Ok(i)
    }

    /// The cards and kinds as last saved, for a read that must change neither: the files
    /// in `kinds/` are not read, and a card with no saved version is not saved now.
    pub fn stored(db: &'a Db, schema: Schema, now: Time) -> Result<Self> {
        Self::load(db, schema, now, false)
    }

    fn load(db: &'a Db, mut schema: Schema, now: Time, save: bool) -> Result<Self> {
        Identities::open(db)?;
        db.write_sql(|tx| tx.execute_batch(TABLES))?;
        db.write_sql(|tx| tx.execute_batch(crate::things::TABLES))?;
        db.write_sql(|tx| tx.execute_batch(crate::insights::TABLES))?;
        let kinds: Vec<String> = db.read_sql(|c| {
            c.prepare(
                "SELECT definition FROM kinds k
                       WHERE version=(SELECT max(version) FROM kinds WHERE kind=k.kind)",
            )?
            .query_map([], |r| r.get(0))?
            .collect()
        })?;
        for text in kinds {
            let def: KindDef = serde_json::from_str(&text)?;
            if !schema.kinds.contains_key(&def.kind) {
                put_def(&mut schema, def);
            }
        }
        let mut i = Self {
            db,
            now,
            schema,
            profiles: BTreeMap::new(),
            merged: BTreeMap::new(),
            merged_at: BTreeMap::new(),
            asked: BTreeSet::new(),
        };
        i.refresh_merges()?;
        let rows: Vec<(String, String, String, String)> = db.read_sql(|c| {
            c.prepare("SELECT id,kind,keys,stated FROM entities WHERE erased=0 AND id IS NOT NULL")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
        })?;
        for (id, kind, keys, stated) in rows {
            let object = format!("entity:{id}");
            let p = if let Some((_, body)) = i.last(&object)? {
                serde_json::from_str(&body)?
            } else {
                let e = Entity {
                    id: EntityId::new(&id),
                    kind: KindId::new(kind),
                    keys: serde_json::from_str(&keys)?,
                    stated: serde_json::from_str(&stated)?,
                };
                let name = e.keys.get("name").cloned().unwrap_or_else(|| id.clone());
                let p: Profile =
                    serde_json::from_value(serde_json::json!({"name":name,"entity":e}))?;
                if save {
                    i.record(&object, None, &p)?;
                }
                p
            };
            i.profiles.insert(id, p);
        }
        Ok(i)
    }

    fn last(&self, object: &str) -> Result<Option<(Option<String>, String)>> {
        Ok(self.db.read_sql(|c| {
            c.query_row(
                "SELECT file,body FROM intake_versions WHERE object=?1 ORDER BY seq DESC LIMIT 1",
                [object],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?)
    }

    fn record(&self, object: &str, file: Option<&str>, data: &impl Serialize) -> Result<()> {
        let body = serde_json::to_string(data)?;
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO intake_versions(object,file,body,recorded_at) VALUES (?,?,?,?)",
                params![object, file, body, self.now.0],
            )
        })?;
        Ok(())
    }

    pub(crate) fn destination(&self, object: &str, default: String) -> Result<String> {
        let known = self.last(object)?.and_then(|(file, _)| file);
        let dir = self.db.root().join("kinds");
        let file = known.clone().unwrap_or(default);
        let path = dir.join(&file);
        ensure!(
            known.is_some() || !path.exists(),
            "A different definition uses {file}"
        );
        Ok(file)
    }

    fn write(&self, object: &str, default: String, data: &impl Serialize) -> Result<String> {
        let file = self.destination(object, default)?;
        let dir = self.db.root().join("kinds");
        let path = dir.join(&file);
        let text = serde_saphyr::to_string(data)?;
        let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
        tmp.write_all(text.as_bytes())?;
        tmp.persist(path)?;
        Ok(file)
    }

    fn load_files(&mut self) -> Result<()> {
        let mut defs = BTreeMap::new();
        let mut profiles = BTreeMap::new();
        for entry in fs::read_dir(self.db.root().join("kinds"))? {
            let entry = entry?;
            let path = entry.path();
            if !entry.file_type()?.is_file()
                || !matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("yaml" | "yml")
                )
            {
                continue;
            }
            let file = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Invalid YAML file name"))?;
            let mut doc: serde_json::Value = serde_saphyr::from_str(&fs::read_to_string(&path)?)
                .with_context(|| format!("Invalid YAML in {file}"))?;
            if doc.get("entity").is_some() {
                let p: Profile = serde_json::from_value(doc)
                    .with_context(|| format!("Invalid entity in {file}"))?;
                ensure!(
                    profiles
                        .insert(p.entity.id.to_string(), (p, file))
                        .is_none(),
                    "Duplicate entity file"
                );
            } else {
                if let Some(k) = doc.get("kind").and_then(|v| v.as_str())
                    && !k.contains('/')
                {
                    doc["kind"] = format!("yours/{k}").into();
                }
                if doc.get("version").is_none() && doc.is_object() {
                    doc["version"] = 1.into();
                }
                let d: KindDef = serde_json::from_value(doc)
                    .with_context(|| format!("Invalid kind in {file}"))?;
                validate_kind(&d)?;
                ensure!(
                    defs.insert(d.kind.clone(), (d, file)).is_none(),
                    "Duplicate kind file"
                );
            }
        }
        let mut next = self.schema.clone();
        for (d, _) in defs.values() {
            put_def(&mut next, d.clone());
        }
        for (d, _) in defs.values() {
            for attr in d.attributes.values() {
                if let Some(obs) = &attr.observer {
                    ensure!(
                        obs.reads().iter().all(|e| next.event_types.contains_key(e)
                            || kernel::schema::records::is_record_type(e)),
                        "Unknown observer event"
                    );
                }
            }
            for r in d.relations.values() {
                ensure!(next.kinds.contains_key(&r.to), "Unknown relation target");
            }
        }
        let ids = self
            .profiles
            .keys()
            .chain(profiles.keys())
            .cloned()
            .collect();
        for (p, file) in profiles.values() {
            p.validate(&next, &ids)
                .with_context(|| format!("Invalid entity in {file}"))?;
        }
        for (id, p) in &self.profiles {
            if !profiles.contains_key(id) && defs.contains_key(&p.entity.kind) {
                p.validate(&next, &ids)?;
            }
        }
        for (d, file) in defs.into_values() {
            self.apply_kind(d, Some(file))?;
        }
        for (p, file) in profiles.into_values() {
            self.apply_profile(p, Some(file))?;
        }
        Ok(())
    }

    pub(crate) fn save_kind(&mut self, d: KindDef) -> Result<()> {
        self.apply_kind(d, None)
    }
    fn apply_kind(&mut self, mut d: KindDef, file: Option<String>) -> Result<()> {
        validate_kind(&d)?;
        let object = format!("kind:{}", d.kind);
        if let Some(old) = self.schema.kinds.get(&d.kind) {
            d.version = old.version;
            if old == &d && self.last(&object)?.is_some() {
                return Ok(());
            }
            if old != &d {
                d.version += 1;
            }
        } else {
            d.version = 1;
        }
        let file = match file {
            Some(f) => f,
            None => self.write(&object, format!("{}.yaml", &d.kind.as_str()[6..]), &d)?,
        };
        self.db.put_kind(&d, self.now)?;
        self.record(&object, Some(&file), &d)?;
        put_def(&mut self.schema, d);
        Ok(())
    }

    pub fn save_profile(&mut self, p: Profile) -> Result<()> {
        let id = p.entity.id.as_str();
        if !self.profiles.contains_key(id) {
            self.ask_first(id, &p.entity.kind, &p.name)?;
        }
        self.apply_profile(p, None)
    }
    fn apply_profile(&mut self, p: Profile, file: Option<String>) -> Result<()> {
        let id = &p.entity.id;
        let old = self.profiles.get(id.as_str());
        if old == Some(&p) {
            return Ok(());
        }
        crate::packs::writable(self.db, &p.entity.kind)?;
        if let Some(old) = old
            && old.entity.kind != p.entity.kind
        {
            crate::packs::writable(self.db, &old.entity.kind)?;
        }
        if file.is_none() {
            p.validate(&self.schema, &self.profiles.keys().cloned().collect())?;
        }
        let previous_closed = old.map_or(&[][..], |o| o.closed.as_slice());
        let closing: Vec<_> = p
            .closed
            .iter()
            .filter(|b| !previous_closed.contains(b))
            .collect();
        if !closing.is_empty() {
            let memory = Memory::open(self.db)?;
            for belief in &closing {
                ensure!(
                    memory.belief(belief)?.is_some_and(|b| b.claim.about == *id),
                    "That belief belongs to a different entity"
                );
            }
        }
        let prior = old.map(|o| o.statements.as_slice()).unwrap_or_default();
        let from_file = file.is_some();
        if !from_file {
            // Before the file: one written with a row that is then refused would stop
            // every later read of the folder.
            for s in p.statements.iter().filter(|s| !prior.contains(s)) {
                self.particular(id, &p.name, s)?;
            }
        }
        let object = format!("entity:{id}");
        let file = match file {
            Some(f) => f,
            None => self.write(&object, format!("entity-{id}.yaml"), &p)?,
        };
        self.db
            .put_kind(&self.schema.kinds[&p.entity.kind], self.now)?;
        let mut projected = p.entity.clone();
        if self.merged.contains_key(id.as_str()) {
            projected.keys.clear();
        }
        for (alias, into) in &self.merged {
            if into == id.as_str()
                && let Some(other) = self.profiles.get(alias)
            {
                projected.keys.extend(known_by(alias, other));
            }
        }
        self.db.put_entity(&projected, self.now)?;
        let links = Identities::open(self.db)?;
        for handle in p.entity.keys.values() {
            if links.entity_of(handle)?.is_none() {
                links.link(handle, id, &["confirmed identifier"], self.now)?;
            }
        }
        if prior != p.statements || !closing.is_empty() {
            let memory = Memory::open(self.db)?;
            for s in &p.statements {
                if !prior.contains(s) {
                    let claim = Claim {
                        about: id.clone(),
                        situation: s.when.clone(),
                        behaviour: s.then.clone(),
                    };
                    let row = match memory.state(&claim, self.now) {
                        // A row that fits anyone is left out of a card read from a file.
                        // One row must not keep the folder from opening.
                        Err(MemoryError::Refused(_)) if from_file => continue,
                        row => row?,
                    };
                    // Memory tells statements apart by their words alone. An edit of only
                    // capitals or punctuation gives back the row it replaces, which closes
                    // below: close it first, so the new wording gets a row of its own.
                    let was = memory.belief(&row)?.map(|b| Statement {
                        when: b.claim.situation,
                        then: b.claim.behaviour,
                    });
                    if was.is_some_and(|was| !p.statements.contains(&was)) {
                        memory.contradict(&row, self.now)?;
                        memory.state(&claim, self.now)?;
                    }
                }
            }
            for belief in closing {
                memory.contradict(belief, self.now)?;
            }
            for b in memory.beliefs(id, self.now)? {
                let s = Statement {
                    when: b.claim.situation,
                    then: b.claim.behaviour,
                };
                if b.origin == memory::BeliefOrigin::Stated
                    && b.belief.state != kernel::nouns::BeliefState::Closed
                    && prior.contains(&s)
                    && !p.statements.contains(&s)
                {
                    memory.contradict(&b.belief.id, self.now)?;
                }
            }
            memory.write_card(
                id,
                memory.rows_of(id, self.now)?,
                "You updated the card",
                self.now,
            )?;
        }
        self.record(&object, Some(&file), &p)?;
        self.profiles.insert(id.to_string(), p);
        Ok(())
    }

    /// Refuses a row that most of the other people in your data are held to as well, those
    /// on cards not saved yet among them.
    pub(crate) fn particular(&self, id: &EntityId, name: &str, s: &Statement) -> Result<()> {
        let claim = |about: &EntityId, s: &Statement| Claim {
            about: about.clone(),
            situation: s.when.clone(),
            behaviour: s.then.clone(),
        };
        let cards = self.profiles.values();
        let on_cards: Vec<_> = cards
            .flat_map(|p| p.statements.iter().map(|s| claim(&p.entity.id, s)))
            .collect();
        if let Some((n, others)) = Memory::open(self.db)?.held_of_most(&claim(id, s), &on_cards)? {
            anyhow::bail!(
                "“{} → {}” fits {n} of the {others} other people in your data, so it says \
                 nothing particular about {name}. Write what {name} does that they do not.",
                s.when,
                s.then
            );
        }
        Ok(())
    }

    pub fn world(&self) -> World {
        build(self.schema.clone(), &self.profiles, &self.merged)
    }

    pub fn world_for_run(&self, run: i64) -> Result<World> {
        let (revision, merges): (i64, String) = self.db.read_sql(|c| {
            c.query_row(
                "SELECT revision,merges FROM intake_runs i JOIN runs r ON i.run=r.seq
                         WHERE i.run=? AND r.replayable=1",
                [run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })?;
        let rows: Vec<(String, String)> = self.db.read_sql(|c| {
            c.prepare(
                "SELECT object,body FROM intake_versions WHERE seq IN
                       (SELECT max(seq) FROM intake_versions WHERE seq<=? GROUP BY object)",
            )?
            .query_map([revision], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
        })?;
        let mut schema = self.schema.clone();
        schema
            .kinds
            .retain(|k, _| !k.as_str().starts_with("yours/"));
        schema
            .event_types
            .retain(|k, _| !k.as_str().starts_with("yours/"));
        schema
            .relation_types
            .retain(|k, _| !k.as_str().starts_with("yours/"));
        let mut profiles = BTreeMap::new();
        for (object, body) in rows {
            if let Some(id) = object.strip_prefix("entity:") {
                profiles.insert(id.to_owned(), serde_json::from_str(&body)?);
            } else {
                put_def(&mut schema, serde_json::from_str(&body)?);
            }
        }
        Ok(build(schema, &profiles, &serde_json::from_str(&merges)?))
    }
}

/// What a merged entity adds to the one that keeps it: its keys, and its name. A
/// person's name identifies no one, so it is not added.
fn known_by(from: &str, alias: &Profile) -> impl Iterator<Item = (String, String)> {
    let name = (!crate::alike::is_person(&alias.entity.kind)).then_some(("alias", &alias.name));
    let keys = alias.entity.keys.iter().map(|(k, v)| (k.as_str(), v));
    keys.chain(name)
        .map(move |(k, v)| (format!("{from}:{k}"), v.clone()))
}

fn build(
    mut schema: Schema,
    profiles: &BTreeMap<String, Profile>,
    merged: &BTreeMap<String, String>,
) -> World {
    let mut entities: BTreeMap<_, _> = profiles
        .values()
        .map(|p| (p.entity.id.clone(), p.entity.clone()))
        .collect();
    let mut relations = vec![];
    for (from, into) in merged {
        if entities.remove(&EntityId::new(from)).is_some()
            && let Some(target) = entities.get_mut(&EntityId::new(into))
        {
            target.keys.extend(known_by(from, &profiles[from]));
        }
    }
    for (id, p) in profiles {
        for l in &p.links {
            let from = EntityId::new(merged.get(id).unwrap_or(id));
            let to = EntityId::new(merged.get(&l.to).unwrap_or(&l.to));
            if from == to || !entities.contains_key(&from) || !entities.contains_key(&to) {
                continue;
            }
            let kind = kernel::nouns::RelationTypeId::new(format!(
                "yours/{}-{}-{}",
                from,
                to,
                crate::interview::slug(&l.label)
            ));
            schema.relation_types.insert(
                kind.clone(),
                kernel::schema::RelationTypeDef {
                    version: 1,
                    from: entities[&from].kind.clone(),
                    to: entities[&to].kind.clone(),
                    about: format!("{} · {} {}", l.label, l.direction, l.strength),
                    carries: vec![],
                    reads: vec![],
                },
            );
            relations.push(Relation {
                kind,
                from,
                to,
                since: l.since,
                until: None,
            });
        }
    }
    World {
        schema,
        entities,
        relations,
    }
}
