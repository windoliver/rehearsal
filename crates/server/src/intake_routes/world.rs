//! The World graph, the kind list, record counts and the intake panel.
use super::kind_name;
use crate::remember::Door;
use crate::{Shared, views::Panel};
use anyhow::Result;
use intake::{Intake, Mode, questions};
use kernel::nouns::Time;
use kernel::schema::{Grounding, Target};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn proposals<D: Door>(s: &Shared, i: &Intake) -> Result<Vec<intake::Draft>> {
    match D::gateway(s.db()).map_err(anyhow::Error::msg)? {
        None => i.discover(),
        Some(gateway) => i.discover_with(|request| {
            Ok(match gateway.lookup::<intake::Naming>(&request) {
                Ok(Some(name)) => gateway::Outcome::Value(name),
                _ => gateway::Outcome::Failed(vec![]),
            })
        }),
    }
}

pub(super) fn view<D: Door>(s: &Shared, i: &mut Intake<'_>) -> Result<Value> {
    let db = s.db();
    let scored: BTreeSet<String> = db.read_sql(|c| {
        c.prepare(
            "SELECT DISTINCT f.subject FROM forecasts f JOIN scores s ON f.id=s.forecast
                   WHERE f.erased=0 AND f.origin!='backtest' AND f.subject IS NOT NULL",
        )?
        .query_map([], |r| r.get(0))?
        .collect()
    })?;
    let world = i.world();
    let mut nodes = vec![];
    let mut edges = vec![];
    let mut description = vec![];
    for (n, (id, e)) in world.entities.iter().enumerate() {
        let p = &i.profiles[id.as_str()];
        let kind = kind_name(e.kind.as_str());
        let is_scored = scored.contains(id.as_str())
            || i.schema
                .behaviours_of(&e.kind)
                .any(|b| b.grounding == Grounding::Rule);
        description.push(format!(
            "{} ({kind}, {})",
            p.name,
            if is_scored {
                "scored or exact"
            } else {
                "assumed"
            }
        ));
        nodes.push(
            json!({"id":id,"label":p.name,"kind":kind,"col":n%4,"row":n/4,"scored":is_scored}),
        );
    }
    // Use the same projected endpoints as the engine, including links
    // originally attached to either half of a merged identity.
    for relation in &world.relations {
        let from = relation.from.as_str();
        let to = relation.to.as_str();
        let label = &world.schema.relation_types[&relation.kind].about;
        description.push(format!(
            "{} → {} ({label})",
            i.profiles[from].name, i.profiles[to].name
        ));
        edges.push(json!({"from":from,"to":to,"label":label}));
    }
    let mut kinds = vec![];
    let reads = last_reads(s, i)?;
    for (id, k) in &i.schema.kinds {
        let count = world.entities.values().filter(|e| e.kind == *id).count();
        let mut modelled = vec![];
        let mut exact = false;
        for b in i.schema.behaviours_of(id) {
            let part = match &b.governs {
                Target::Event(e) => e.to_string(),
                Target::Variable(v) => v.clone(),
            };
            modelled.push(json!({"part":part,"grounding":b.grounding,"detail":b.form}));
            exact |= b.grounding == Grounding::Rule;
        }
        let n = world
            .entities
            .iter()
            .filter(|(key, e)| e.kind == *id && scored.contains(key.as_str()))
            .count();
        if modelled.is_empty() {
            modelled.push(json!({"part":"Your statements","grounding":"assumed"}));
        }
        let mut notes = vec![];
        if k.attributes.len() > 10 {
            notes.push(format!(
                "{} attributes exceed the suggested limit of 10.",
                k.attributes.len()
            ));
        }
        let age = s.now().0 - 30 * 86400;
        let first:BTreeMap<String,i64>=db.read_sql(|c| {
            c.prepare("SELECT a.key,min(k.recorded_at) FROM kinds k,json_each(k.definition,'$.attributes') a
                       WHERE k.kind=? GROUP BY a.key")?
                .query_map([id.as_str()],|r|Ok((r.get(0)?,r.get(1)?)))?.collect()
        })?;
        let attributes:Vec<_>=k.attributes.iter().map(|(key,a)|{
            let last=reads.get(&(id.to_string(),key.clone())).map_or_else(||first.get(key).copied().unwrap_or(s.now().0),|t|t.0);
            if last<=age{notes.push(format!("{key} has not been read in 30 days."));}
            json!({"label":key,"value":if a.about.is_empty(){"No description supplied"}else{&a.about}})
        }).collect();
        let state = if n > 0 {
            format!("Scored · {n} of {count}")
        } else if exact {
            "Exact".into()
        } else {
            "Assumed".into()
        };
        kinds.push(json!({"name":id,"count":count,"about":k.about,"attributes":attributes,"notes":notes,"modelled":modelled,"badge":{"text":state,"tone":if n>0||exact{"good"}else{"neutral"}}}));
    }
    let mut items = vec![];
    let mut unclassified = vec![];
    for d in proposals::<D>(s, i)? {
        let mut item = json!({"id":d.id,"name":d.input.name,"detail":d.input.sentence,"sources":d.sources,"identifier":d.input.from});
        if d.unclassified {
            item["actions"] = json!(["Define a kind", "Ignore"]);
            unclassified.push(item);
        } else {
            item["kind"] = json!(d.input.kind);
            item["actions"] = json!(["Add", "Ignore"]);
            items.push(item);
        }
    }
    let mut merges = vec![];
    for m in i.merges()? {
        let (Some(a), Some(b)) = (i.profiles.get(&m.from), i.profiles.get(&m.into)) else {
            continue;
        };
        merges.push(json!({"id":m.id,"name":format!("{} and {}",a.name,b.name),"detail":m.signals.join(" · "),"actions":if m.active{vec!["Undo merge"]}else{vec!["Merge","Keep apart"]}}));
    }
    let drafts: Vec<_> = i.drafts()?.into_iter().filter(|d| d.count == 0).collect();
    let prompts: BTreeMap<_, _> = [
        Mode::Kind,
        Mode::Thing,
        Mode::Person,
        Mode::Link,
        Mode::Number,
    ]
    .into_iter()
    .map(|m| {
        (
            serde_json::to_value(m)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned(),
            questions(m),
        )
    })
    .collect();
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let summary = [
        count(nodes.len(), "entity", "entities"),
        count(edges.len(), "relation", "relations"),
        count(kinds.len(), "kind", "kinds"),
        count(drafts.len(), "draft", "drafts"),
    ]
    .join(" · ");
    Ok(
        json!({"screen":"world","summary":summary,"settings":[],"panels":{
            "graph":Panel::ready(json!({"nodes":nodes,"edges":edges,"activity":super::connections::overview(i,&i.records()?,None).0,"description":if description.is_empty(){"No entities".into()}else{description.join(". ")}})),
            "kinds":Panel::ready(json!({"items":kinds})),
            "found":Panel::ready(json!({"items":items,"merges":merges,"unclassified":unclassified})),
            "intake":Panel::ready(json!({"messages":[],"draft":[],"footnote":"A draft stays out of forecasts until you confirm it.","pending":drafts,"prompts":prompts,"folder":s.root().join("kinds")})),
            "packs":crate::pack_routes::panel(db, &i.schema)?,"methods":Panel::ready(json!({"items":[],"playbook":[]})),
        }}),
    )
}

// Count reads by the behaviours in an actual run or forecast set-up.
// Merely viewing an attribute on World never refreshes it.
fn last_reads(s: &Shared, i: &Intake<'_>) -> Result<BTreeMap<(String, String), Time>> {
    let used:Vec<(String,i64)>=s.db().read_sql(|c|c.prepare(
        "SELECT json_extract(j.value,'$.behaviour'),max(t) FROM
        (SELECT frame,committed_at t FROM forecasts WHERE erased=0 UNION ALL SELECT frame,recorded_at FROM runs WHERE replayable=1) f,
        json_each(f.frame,'$.setup.behaviours') j GROUP BY 1")?.query_map([],|r|Ok((r.get(0)?,r.get(1)?)))?.collect())?;
    let mut out = BTreeMap::new();
    for (id, t) in used {
        if let Some(b) = i.schema.behaviours.get(&id.as_str().into()) {
            for field in &b.reads {
                let (kind, key) = field.split_once('.').unwrap_or((b.kind.as_str(), field));
                let last = out
                    .entry((kind.to_owned(), key.to_owned()))
                    .or_insert(Time(t));
                *last = (*last).max(Time(t));
            }
        }
    }
    Ok(out)
}
