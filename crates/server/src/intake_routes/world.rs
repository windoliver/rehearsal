//! The World graph, the kind list, record counts and the intake panel.
use super::access;
use crate::remember::Door;
use crate::{Shared, map::filter::Filter, views::Panel};
use anyhow::Result;
use intake::alike::{Alike, Choice};
use intake::{Intake, Mode, questions};
use kernel::nouns::Time;
use kernel::schema::{Grounding, Target};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn proposals<D: Door>(s: &Shared, i: &Intake) -> Result<intake::Counts> {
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

/// What waits in World beside the proposals, as the CLI and an agent list it. What a
/// record that stays on this machine says is left out.
pub(super) fn offered(s: &Shared, i: &Intake) -> Result<Vec<Value>> {
    let records = i.records()?;
    let offered = i.offered(&records)?;
    let stay = access::Stay::read(s)?;
    let kept = |id: &str| {
        let behind = offered.behind(id).unwrap_or_default();
        let cited = records.iter().filter(|e| behind.contains(e.id.as_str()));
        stay.here(&cited.collect::<Vec<_>>())
    };
    let row = |id: String, kind: &str, name: String, sentence: &str| {
        let kept = kept(&id);
        let (name, sentence) = if kept {
            let name = format!("A drafted {kind}");
            (
                name,
                "Its records stay on this machine. Review it in World.",
            )
        } else {
            (name, sentence)
        };
        let row = json!({"id":id,"input":{"kind":kind,"name":name,"sentence":sentence}});
        (kept, row)
    };
    let things = offered.things.iter().map(|t| {
        let kind = super::kind_name(t.kind.as_str());
        row(t.id(), kind, t.name.clone(), &t.summary)
    });
    let statuses = offered.statuses.iter().map(|w| {
        let name = format!("{} · {}", i.profiles[&w.about].name, w.said.status);
        row(w.id(), "statement", name, &w.quote)
    });
    let (kept, rows): (Vec<_>, _) = things.chain(statuses).unzip();
    let mut rows = reviewed(i, rows)?;
    // A pair has the name of its draft.
    for (row, _) in rows.iter_mut().zip(kept).filter(|(_, kept)| *kept) {
        row.as_object_mut().map(|row| row.remove("alike"));
    }
    Ok(rows)
}

/// Drafts as a client reviews them: each with the entities it may already be (#186). Any
/// row with the `id` of a draft that waits will do, whoever drafted it.
pub(super) fn reviewed(i: &Intake, mut rows: Vec<Value>) -> Result<Vec<Value>> {
    if rows.is_empty() {
        return Ok(rows);
    }
    let pairs = i.alike(&i.waiting()?)?;
    for row in &mut rows {
        let own = pairs
            .iter()
            .filter(|p| p.draft.as_deref() == row["id"].as_str());
        let alike: Vec<_> = own.map(|p| pair(p, json!(p))).collect();
        if !alike.is_empty() {
            row["alike"] = json!(alike);
        }
    }
    Ok(rows)
}

fn pair(p: &Alike, mut row: Value) -> Value {
    row["detail"] = json!(p.detail());
    row["actions"] = json!(Choice::ALL.map(Choice::label));
    row
}

pub(super) fn view<D: Door>(s: &Shared, i: &mut Intake<'_>, filter: Filter) -> Result<Value> {
    let db = s.db();
    let records = i.records()?;
    let mut model = crate::map::read(s, i, &records)?;
    model.draw(i, filter);
    let intake::Counts {
        drafts: proposals,
        once,
    } = proposals::<D>(s, i)?;
    let leads = model.discover(s, i, &proposals)?;
    let crate::map::Model { map, scored, .. } = model;
    let world = i.world();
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
        let fields: Vec<_> = intake::identifiers::fields(k).collect();
        kinds.push(json!({"name":id,"identifierFields":fields,"count":count,"about":k.about,"attributes":attributes,"notes":notes,"modelled":modelled,"badge":{"text":state,"tone":if n>0||exact{"good"}else{"neutral"}}}));
    }
    let mut items = vec![];
    let mut held = vec![];
    let mut unclassified = vec![];
    let offered = i.offered(&records)?;
    let mut new = i.adds(&proposals);
    new.extend(offered.things.iter().map(|t| t.adds()));
    let alike = i.alike(&new)?;
    let flagged = |id: &str| alike.iter().any(|p| p.draft.as_deref() == Some(id));
    let row = |d: &intake::Draft| json!({"id":d.id,"name":d.input.name,"detail":d.input.sentence,"sources":d.sources,"identifier":d.input.from});
    for d in proposals {
        // It is listed with the entity it may be.
        if flagged(&d.id) {
            continue;
        }
        let mut item = row(&d);
        if d.held_back {
            item["detail"] = json!(format!("{} · {} messages", d.input.sentence, d.count));
            item["actions"] = if d.unclassified {
                json!(["Define a kind", "Ignore"])
            } else {
                json!(["Add as team", "Ignore"])
            };
            held.push(item);
        } else if d.unclassified {
            item["actions"] = json!(["Define a kind", "Ignore"]);
            unclassified.push(item);
        } else {
            item["review"] = json!(kernel::ledger::digest(&d));
            item["kind"] = json!(d.input.kind);
            item["actions"] = json!(["Add", "Ignore"]);
            items.push(item);
        }
    }
    let mut picks = vec![];
    for d in &once.senders {
        let mut item = row(d);
        item["kind"] = json!(d.input.kind);
        item["actions"] = json!(["Add", "Ignore"]);
        picks.push(item);
    }
    let targets = i.identifier_targets()?;
    // A thread's own value is often a message id, so it goes by its newest subject.
    let identifiers: Vec<_> = i
        .identifier_suggestions(&records, &targets)?
        .iter()
        .map(|s| {
            let mut item = json!(s);
            let newest = s.records.iter().max_by_key(|e| (e.at, &e.id));
            let about = newest.map_or_else(String::new, |e| crate::map::detail::topic(e));
            if s.key.field == "thread_id" && !about.is_empty() && about != s.key.value {
                item["about"] = json!(about);
            }
            item
        })
        .collect();
    let things = offered.things.iter().filter(|t| !flagged(&t.id()));
    let things: Vec<_> = things.map(|t| {
        json!({"id":t.id(),"name":t.name,"kind":super::kind_name(t.kind.as_str()),"summary":t.summary,
            "count":t.records.len(),"identifiers":t.identifiers})
    }).collect();
    let statuses: Vec<_> = offered
        .statuses
        .iter()
        .map(|w| {
            let card = i.merged.get(&w.about).unwrap_or(&w.about);
            json!({"id":w.id(),"entity":card,"name":i.profiles[card].name,"status":w.said.status,
            "at":w.said.at,"quote":w.quote,"source":w.said.source})
        })
        .collect();
    let mut merges = vec![];
    for p in &alike {
        let name = format!("{} and {}", p.name, p.other_name);
        merges.push(pair(p, json!({"id":p.id,"name":name})));
    }
    for m in i.merges()? {
        if alike.iter().any(|p| p.id == m.id) {
            continue;
        }
        let (Some(a), Some(b)) = (i.profiles.get(&m.from), i.profiles.get(&m.into)) else {
            continue;
        };
        merges.push(json!({"id":m.id,"name":format!("{} and {}",a.name,b.name),"detail":m.signals.join(" · "),"actions":if m.active{vec!["Undo merge"]}else{vec!["Merge","Keep apart"]}}));
    }
    let drafts = i.drafts()?.into_iter().filter(|d| d.count == 0);
    let drafts = reviewed(i, drafts.map(|d| json!(d)).collect())?;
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
    let relations = map
        .links
        .iter()
        .filter(|l| l.known == crate::map::Known::Confirmed)
        .count();
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    // What the map says of each name and line. It goes to this screen alone: the questions an
    // agent asks of the map read the model, which has none of it.
    let knows = crate::decision::knows::all(i, &records, s.now())?;
    let mut graph = json!(map);
    if !knows.is_empty() {
        graph["knows"] = json!(knows);
    }
    let summary = [
        count(map.nodes.len(), "entity", "entities"),
        count(relations, "relation", "relations"),
        count(kinds.len(), "kind", "kinds"),
        count(drafts.len(), "draft", "drafts"),
    ]
    .join(" · ");
    let mut found = json!({"items":items,"held":held,"merges":merges,"unclassified":unclassified,"leads":leads,"identifiers":identifiers,"targets":targets,"things":things,"statuses":statuses});
    if !picks.is_empty() {
        found["once"] = json!({"why":once.why,"items":picks});
    }
    Ok(
        json!({"screen":"world","summary":summary,"settings":[],"panels":{
            "graph":Panel::ready(graph),
            "kinds":Panel::ready(json!({"items":kinds})),
            "found":Panel::ready(found),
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
