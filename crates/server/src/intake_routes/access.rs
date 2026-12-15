//! What may leave this machine. Every entity is judged by where the records about it
//! came from, before any of their text is read. The card and the map use this one rule.
use crate::{Shared, settings};
use anyhow::Result;
use intake::Intake;
use kernel::nouns::Event;
use memory::Memory;
use privacy::SourceScope;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The entities kept on this machine. `also` gives the entities a record names in ways
/// the handles of its people do not show, such as a key a pack declares.
pub(crate) fn local<'a>(
    s: &Shared,
    i: &'a Intake<'_>,
    records: &[Event],
    also: impl Fn(usize) -> Vec<&'a str>,
) -> Result<BTreeSet<String>> {
    let sources = sources(s, i, records, also)?;
    let rules = Rules::read(s)?;
    Ok(sources
        .into_iter()
        .filter(|(_, from)| rules.keep(from))
        .map(|(id, _)| id.to_owned())
        .collect())
}

/// Every source with something about each entity. A merged entity has those of both.
fn sources<'a>(
    s: &Shared,
    i: &'a Intake<'_>,
    records: &[Event],
    also: impl Fn(usize) -> Vec<&'a str>,
) -> Result<BTreeMap<&'a str, BTreeSet<String>>> {
    let db = s.db();
    // Each of these makes its tables if this folder has none yet.
    Memory::open(db)?;
    ingest::Ingest::open(db)?;
    let links = ingest::Identities::open(db)?.links()?;
    let root = |id: &str| -> Option<&'a str> {
        let (id, _) = i.profiles.get_key_value(id)?;
        Some(i.merged.get(id).unwrap_or(id).as_str())
    };
    let mut from: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    // A handle two entities claim restricts both, so none is left out here.
    let mut handles: HashMap<String, BTreeSet<&str>> = HashMap::new();
    for (id, p) in &i.profiles {
        let Some(id) = root(id) else { continue };
        from.entry(id)
            .or_default()
            .extend(p.sources.iter().cloned());
        from.entry(id)
            .or_default()
            .extend(p.identifiers.iter().map(|entry| entry.key.source.clone()));
        for key in p.entity.keys.values() {
            handles.entry(privacy::handle(key)).or_default().insert(id);
        }
    }
    for (handle, entity) in links {
        if let Some(id) = entity.and_then(|e| root(e.as_str())) {
            handles.entry(handle).or_default().insert(id);
        }
    }
    let pairs = |sql: &str| -> Result<Vec<(String, String)>> {
        Ok(db.read_sql(|c| {
            c.prepare(sql)?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })?)
    };
    for (entity, source) in pairs(
        "SELECT DISTINCT p.entity, l.source FROM memory_people p JOIN memory_lines l ON p.episode=l.episode",
    )? {
        if let Some(id) = root(&entity) {
            from.entry(id).or_default().insert(source);
        }
    }
    let seen_via = seen_via(s)?;
    for (n, e) in records.iter().enumerate() {
        let people = privacy::author(e).into_iter().chain(privacy::others(e));
        let named: BTreeSet<&str> = people
            .filter_map(|h| handles.get(&h))
            .flatten()
            .copied()
            .chain(e.entities.iter().filter_map(|id| root(id.as_str())))
            .chain(also(n))
            .collect();
        if named.is_empty() {
            continue;
        }
        let mut via = intake::sources(e);
        via.extend(seen_via.get(e.id.as_str()).into_iter().flatten().cloned());
        for id in named {
            from.entry(id).or_default().extend(via.iter().cloned());
        }
    }
    Ok(from)
}

/// Every source each record came by.
fn seen_via(s: &Shared) -> Result<HashMap<String, BTreeSet<String>>> {
    let lines: Vec<(String, String)> = s.db().read_sql(|c| {
        c.prepare("SELECT DISTINCT record, source FROM ingest_lines")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    })?;
    let mut via: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (record, source) in lines {
        via.entry(record).or_default().insert(source);
    }
    Ok(via)
}

/// The same rule for records that name no entity yet.
pub(crate) struct Stay {
    rules: Rules,
    via: HashMap<String, BTreeSet<String>>,
}

impl Stay {
    pub(crate) fn read(s: &Shared) -> Result<Stay> {
        ingest::Ingest::open(s.db())?;
        Ok(Stay {
            rules: Rules::read(s)?,
            via: seen_via(s)?,
        })
    }

    /// Every source of these records, with each other one a record also came by.
    pub(crate) fn sources(&self, records: &[&Event]) -> BTreeSet<String> {
        let mut sources = BTreeSet::new();
        for e in records {
            sources.extend(intake::sources(e));
            sources.extend(self.via.get(e.id.as_str()).into_iter().flatten().cloned());
        }
        sources
    }

    /// What these records say stays on this machine.
    pub(crate) fn here(&self, records: &[&Event]) -> bool {
        self.rules.keep(&self.sources(records))
    }
}

/// The scopes and endpoints you set. Settings that do not read keep everything here.
struct Rules {
    settings: Option<settings::Settings>,
    scopes: Vec<SourceScope>,
}

impl Rules {
    fn read(s: &Shared) -> Result<Rules> {
        Ok(Rules {
            settings: settings::read(s.root()).ok(),
            scopes: privacy::Book::stored(s.db())?,
        })
    }

    /// One source that stays here keeps the whole entity here.
    fn keep(&self, sources: &BTreeSet<String>) -> bool {
        let Some(settings) = &self.settings else {
            return true;
        };
        let keeps = |name: &str| {
            let scope = self.scopes.iter().find(|sc| sc.source.as_str() == name);
            if scope.is_some_and(|sc| sc.marks.sensitive || !sc.enabled) {
                return true;
            }
            let fallback = if scope.is_some_and(|sc| sc.marks.work) {
                "work"
            } else {
                "default"
            };
            let endpoint = settings
                .endpoints
                .get(name)
                .or_else(|| settings.endpoints.get(fallback));
            endpoint.is_none_or(|v| v.trim().eq_ignore_ascii_case("local"))
        };
        if sources.is_empty() {
            return keeps("default");
        }
        sources.iter().any(|name| keeps(name))
    }
}
