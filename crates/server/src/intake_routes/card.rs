//! One card for the page and terminal. Access is resolved from provenance
//! before reading the text of any belief, episode or commitment.
use super::kind_name;
use crate::{
    Shared,
    context_items::{Access, ContextItems},
    decision::{citation::Asked, doing, facts, guidance, knows},
    map::{
        Wanted,
        filter::{self, Filter},
    },
    views::{Figure, Panel, Part, Words},
};
use advisor::triggers;
use anyhow::{Context, Result, ensure};
use intake::{Intake, Profile};
use kernel::api::StoreError;
use kernel::engine::World;
use kernel::ledger::Loss;
use kernel::nouns::{BeliefState, KindId, Span, Time};
use kernel::schema::Target;
use learn::{
    Learn,
    fidelity::{Fidelity, Verdict},
    ladder::Rungs,
};
use memory::{BeliefOrigin, Memory};
use scoring::ledger::Ledger;
use scoring::own::Answers;
use serde_json::{Value, json};
use sources::files::{by_program, quoted::own_text};
use std::collections::{BTreeMap, BTreeSet};
use store::rusqlite::params;

/// How long what you stated stands before the card asks whether it still holds.
const STANDS: Span = Span(90 * 86_400);
/// How far ahead a card looks for the next meeting: as far as Sync now reads a calendar.
const READ: Span = Span(14 * 86_400);

fn resolve<'a>(i: &'a Intake, query: &str) -> Result<&'a Profile> {
    let mut found = i
        .profiles
        .iter()
        .filter(|(_, p)| p.name.eq_ignore_ascii_case(query));
    let id = if i.profiles.contains_key(query) {
        query
    } else {
        let (id, _) = found.next().context("No such entity")?;
        ensure!(
            found.next().is_none(),
            "More than one entity has that name. Use its id"
        );
        id
    };
    i.profiles
        .get(i.merged.get(id).map_or(id, String::as_str))
        .context("Unknown entity")
}

fn access(s: &Shared, i: &Intake, p: &Profile) -> Result<Access> {
    let id = &p.entity.id;
    let records = i.records()?;
    let index = i.record_index();
    let kept = super::access::Kept::read(s, i, &records, |n| {
        index.named(&records[n]).into_iter().collect()
    })?;
    if !kept.here([id.as_str()], &[]) {
        return Ok(Access::Text);
    }
    let url = format!(
        "http://127.0.0.1:{}/world/{}/{}",
        s.info().port,
        kind_name(p.entity.kind.as_str()),
        id
    );
    Ok(Access::LocalOnly(url.parse()?))
}

/// The page a query asks for: `page=N`, from 1.
pub(crate) fn page(query: Option<&str>) -> Result<usize> {
    let page = query.and_then(|q| q.split('&').find_map(|p| p.strip_prefix("page=")));
    page.map_or(Ok(1), |n| n.parse().context("page takes a whole number"))
}

/// One page of the records behind an entity, newest first. `query` is `page=N`, from 1, and
/// `with=` another entity for the records behind a link between the two.
pub(super) fn records(s: &Shared, i: &Intake, of: &str, query: Option<&str>) -> Result<Value> {
    let fields = filter::fields(query)?;
    let field = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| &**v);
    let page = field("page").map_or(Ok(1), |n| n.parse().context("page takes a whole number"))?;
    let id = |name: &str| resolve(i, name).map(|p| p.entity.id.as_str());
    let with = field("with").map(id).transpose()?;
    let records = i.records()?;
    let model = crate::map::read(s, i, &records)?;
    Ok(json!(model.page(i, id(of)?, with, page)?))
}

pub(super) fn context(s: &Shared, i: &Intake, query: &str, items: ContextItems) -> Result<Value> {
    let p = resolve(i, query)?;
    let access = access(s, i, p)?;
    let text = items.context(s.db(), &p.entity.id, access, || {
        let records = i.records().map_err(|e| StoreError(e.to_string()))?;
        let card =
            base(s, i, p, ContextItems::Absent, &records).map_err(|e| StoreError(e.to_string()))?;
        Ok(render(&card))
    })?;
    Ok(json!(text))
}

/// Words as text for an agent: a day as `YYYY-MM-DD` and a moment as UTC, as the card
/// is written in Markdown.
fn words(v: &Value) -> Option<String> {
    let part = |p: &Value| match (p.as_str(), p["on"].as_str(), p["at"].as_str()) {
        (Some(text), ..) => text.to_owned(),
        (None, Some(on), _) => on.get(..10).unwrap_or(on).to_owned(),
        (None, None, at) => at.unwrap_or_default().to_owned(),
    };
    match v {
        Value::String(text) => Some(text.clone()),
        Value::Array(parts) => Some(parts.iter().map(part).collect()),
        _ => None,
    }
}

// Explicit allow-list of display fields. No ids, private interview notes,
// hidden history, raw source data or other view metadata are serialised.
fn render(v: &Value) -> String {
    let mut lines = vec![];
    let mut add = |v: &Value| {
        if let Some(text) = words(v) {
            lines.push(text)
        }
    };
    for key in ["name", "kind", "summary"] {
        add(&v[key]);
    }
    for part in v["modelled"].as_array().into_iter().flatten() {
        add(&part["part"]);
        add(&part["grounding"]);
    }
    let panels = &v["panels"];
    for row in panels["beliefs"]["data"]["rows"]
        .as_array()
        .into_iter()
        .flatten()
    {
        for key in ["when", "then", "evidence"] {
            add(&row[key]);
        }
        add(&json!([{"on": row["lastSeen"]}]));
        add(&json!(format!(
            "{:.2}",
            row["confidence"].as_f64().unwrap_or_default()
        )));
        add(&row["state"]["text"]);
        for line in row["citations"].as_array().into_iter().flatten() {
            add(line);
        }
    }
    for goal in panels["goals"]["data"]["items"]
        .as_array()
        .into_iter()
        .flatten()
    {
        for k in ["title", "quote", "source"] {
            add(&goal[k]);
        }
    }
    for key in ["communicates", "between", "fidelity"] {
        for f in panels[key]["data"]["figures"]
            .as_array()
            .into_iter()
            .flatten()
        {
            add(&f["label"]);
            add(&f["value"]);
        }
    }
    lines.join("\n")
}

pub(super) fn view(
    s: &Shared,
    i: &Intake,
    query: &str,
    filter: Filter,
    items: ContextItems,
) -> Result<Value> {
    let p = resolve(i, query)?;
    let records = i.records()?;
    let mut card = base(s, i, p, items, &records)?;
    // Keep message excerpts local. The agent context path uses base() behind
    // its own access checks and does not include the local relationship view.
    let mut model = crate::map::read(s, i, &records)?;
    model.draw(i, filter);
    let mut overview = json!(model.entity(s, i, p.entity.id.as_str())?);
    let person = kind_name(p.entity.kind.as_str()) == "person";
    let work = model.work(s, p.entity.id.as_str(), person);
    if work.total > 0 {
        overview["work"] = json!(work);
    }
    if person && let Some(profile) = model.profile(s, p.entity.id.as_str()) {
        overview["profile"] = json!(profile);
    }
    let knows = knows::card(&knows::all(i, &records, s.now())?, p.entity.id.as_str());
    if !knows.is_empty() {
        overview["knows"] = json!(knows);
    }
    // What the next step is about, for the guidance that fits it.
    let mut asked = None;
    if advisor::situations::present(s.db())? {
        let world = i.world();
        let advisor = advisor::situations::Advisor::new(s.db(), &world, vec![])?;
        let situations = advisor.situations()?;
        let for_entity = || situations.iter().filter(|sit| sit.subject == p.entity.id);
        if let Some(existing) = for_entity()
            .filter(|sit| crate::map::waiting(sit, s.now()))
            .max_by_key(|sit| sit.raised_at)
        {
            overview["decision"] = json!({"id":existing.id,"text":existing.text,"at":existing.raised_at.to_string(),"simulated":existing.job.is_some() && existing.cannot_choose().is_none()});
            asked = Some(Asked::of(s.db(), existing, s.now())?);
        }
        if let Some(past) = for_entity()
            .filter(|sit| sit.taken.is_some())
            .max_by_key(|sit| sit.taken.as_ref().map(|t| t.at))
            && let Some(taken) = &past.taken
        {
            let choice = past
                .choices
                .iter()
                .find(|c| Some(&c.choice) == taken.choice.as_ref())
                .map(|c| c.words())
                .unwrap_or("Another choice");
            overview["recorded"] =
                json!({"id":past.id,"text":past.text,"at":taken.at.to_string(),"choice":choice});
        }
    }
    // The next step looks up the guidance you accepted, and what disagrees (issue 337).
    let world = i.world();
    if advisor::rehearse::is_person(&world, &p.entity.id) {
        let asked = match asked {
            Some(asked) => asked,
            None => facts::newest_ask(s, &world, &p.entity.id)?,
        };
        let found = guidance::look(s, &world, guidance::About::Person(&p.entity.id))?
            .fitting(&asked.hand(), guidance::MOST);
        if let Some(found) = guidance::shown(&found) {
            overview["guidance"] = found;
        }
        let them = std::collections::BTreeSet::from([&p.entity.id]);
        let told = facts::told(s, &world, &them)?;
        if let Some(away) = told.near().into_values().next() {
            overview["away"] = json!(away);
        }
        if let Some(items) = doing::told(s, &world, i, &them)?.into_values().next() {
            // What their report gives to you is yours to see to, and no work of theirs.
            let (yours, theirs): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| i.yours);
            for (key, items) in [("doing", theirs), ("yours", yours)] {
                if !items.is_empty() {
                    overview[key] = json!(items);
                }
            }
        }
        if let Some(meets) = facts::meets(s, &world, &p.entity.id, READ, &told)? {
            overview["meets"] = json!(meets);
        }
    }
    let statements = statements(&card, &stated_on(s, p)?, i, p);
    let attached = model.attached(s, i, p.entity.id.as_str(), &statements, None)?;
    overview["attached"] = json!(attached);
    overview["statements"] = json!(statements);
    overview["identifiers"] = json!(i.identifiers_of(p.entity.id.as_str()));
    overview["statuses"] = json!(i.statuses_of(p.entity.id.as_str()));
    if let Some(kind) = i.schema.kinds.get(&p.entity.kind) {
        overview["identifierFields"] = json!(intake::identifiers::fields(kind).collect::<Vec<_>>());
    }
    if let Some(range) = &p.range {
        overview["estimate"] = json!(range);
    }
    if !p.links.is_empty() {
        overview["outgoing"] = json!(
            p.links
                .iter()
                .filter_map(|l| {
                    let to = i.profiles.get(&l.to)?;
                    (!i.merged.contains_key(&l.to)).then(|| json!({"name":to.name,"previous":l}))
                })
                .collect::<Vec<_>>()
        );
    }
    let history: Vec<(i64, String)> = s.db().read_sql(|c| {
        c.prepare("SELECT recorded_at,body FROM intake_versions WHERE object=? AND recorded_at<=? ORDER BY seq DESC LIMIT 51")?
        .query_map(store::rusqlite::params![format!("entity:{}",p.entity.id),s.now().0], |r| Ok((r.get(0)?,r.get(1)?)))?.collect()
    })?;
    if let Some(changes) = card["panels"]["changes"]["data"]["items"].as_array_mut() {
        for pair in history.windows(2) {
            let (Ok(current), Ok(old)) = (
                serde_json::from_str::<Profile>(&pair[0].1),
                serde_json::from_str::<Profile>(&pair[1].1),
            ) else {
                continue;
            };
            let (title, detail) = if old.range != current.range || old.links != current.links {
                let title = if old.range != current.range {
                    "Estimate revised"
                } else {
                    "Connection revised"
                };
                let found = crate::decision::attention::difference(&old, &current);
                let Some(detail) = found else { continue };
                (title, detail)
            } else if (&old.name, old.about()) != (&current.name, current.about()) {
                let said = [old.name.as_str(), old.about()];
                let said: Vec<&str> = said.into_iter().filter(|s| !s.is_empty()).collect();
                ("Described again", format!("Before: {}", said.join(" · ")))
            } else {
                continue;
            };
            changes.push(
                json!({"title":[{"on":Time(pair[0].0)},format!(" · {title}")],"detail":[detail]}),
            );
        }
    }
    if kind_name(p.entity.kind.as_str()) != "person"
        && let Some(note) =
            crate::decision::attention::list(s.db(), s.now(), Some(p.entity.id.as_str()), &[])?
                .first()
    {
        if note.reviewed {
            if let Some(recent) = overview["recent"].as_array_mut() {
                recent.insert(0, note.reading());
            }
        } else {
            overview["update"] = json!(note);
        }
    }
    card["overview"] = overview;
    Ok(card)
}

/// One page of one type of what is attached to it, under the total the map shows.
pub(super) fn attached(
    s: &Shared,
    i: &Intake,
    query: &str,
    filter: Filter,
    items: ContextItems,
    page: &Wanted,
) -> Result<Value> {
    let p = resolve(i, query)?;
    let records = i.records()?;
    let card = base(s, i, p, items, &records)?;
    let statements = statements(&card, &stated_on(s, p)?, i, p);
    let mut model = crate::map::read(s, i, &records)?;
    model.draw(i, filter);
    let mut found = model.attached(s, i, p.entity.id.as_str(), &statements, Some(page))?;
    Ok(json!(found.remove(0)))
}

/// When you stated each part you did: that of the oldest version since which it has
/// stood unchanged. The first version is from when the app first read the entity, which
/// can be after it was added.
fn stated_on(s: &Shared, p: &Profile) -> Result<BTreeMap<String, Time>> {
    let parts = |p: &Profile| -> BTreeSet<String> {
        let stated = stated(p).into_iter();
        stated
            .filter_map(|m| m["part"].as_str().map(str::to_owned))
            .collect()
    };
    let (mut open, mut on) = (parts(p), BTreeMap::new());
    if open.is_empty() {
        return Ok(on);
    }
    let id = p.entity.id.as_str();
    let (added, versions): (i64, Vec<(i64, String)>) = s.db().read_sql(|c| {
        Ok((
            c.query_row("SELECT recorded_at FROM entities WHERE id=?", [id], |r| r.get(0))?,
            c.prepare("SELECT recorded_at,body FROM intake_versions WHERE object=? AND recorded_at<=? ORDER BY seq DESC")?
                .query_map(params![format!("entity:{id}"), s.now().0], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?,
        ))
    })?;
    let first = versions.len().saturating_sub(1);
    for (n, (at, body)) in versions.into_iter().enumerate() {
        let Ok(version) = serde_json::from_str::<Profile>(&body) else {
            break;
        };
        let at = if n == first { at.min(added) } else { at };
        let then = parts(&version);
        open.retain(|part| then.contains(part));
        on.extend(open.iter().map(|part| (part.clone(), Time(at))));
        if open.is_empty() {
            break;
        }
    }
    Ok(on)
}

/// Every statement the map counts for an entity: what memory holds about it, most
/// confident first, then what you stated. What its kind takes for granted is none, as
/// nobody said it: the card has it with the rest of the model.
fn statements(
    card: &Value,
    stated_on: &BTreeMap<String, Time>,
    i: &Intake,
    p: &Profile,
) -> Vec<Value> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut rows = list(&card["panels"]["beliefs"]["data"]["rows"]);
    rows.sort_by(|a, b| {
        let confidence = |v: &Value| v["confidence"].as_f64().unwrap_or_default();
        confidence(b)
            .total_cmp(&confidence(a))
            .then_with(|| b["lastSeen"].as_str().cmp(&a["lastSeen"].as_str()))
    });
    let held = rows.iter().map(|r| {
        // The state is words, or words with the day it expires.
        let state = &r["state"]["text"];
        let mut basis = vec![json!(format!(
            "{} · ",
            r["evidence"].as_str().unwrap_or_default()
        ))];
        basis.extend(
            state
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![state.clone()]),
        );
        let confidence = 100. * r["confidence"].as_f64().unwrap_or_default();
        basis.push(json!(format!(" · {confidence:.0}% confidence")));
        json!({"when":r["when"],"then":r["then"],"grounding":r["grounding"],"at":r["lastSeen"],
            "basis":basis})
    });
    let stated = stated(p).into_iter().map(|m| {
        let at = m["part"].as_str().and_then(|part| stated_on.get(part));
        json!({"then":m["part"],"grounding":m["grounding"],"at":at,"basis":"Your statement"})
    });
    let confirmed = i.confirmed_of(p.entity.id.as_str());
    let confirmed = confirmed.iter().map(|(text, at, source)| {
        json!({"then":text, "grounding":"assumed",
            "at":at, "basis":format!("Your statement · {source}")})
    });
    held.chain(confirmed).chain(stated).collect()
}

fn figure(label: impl Into<String>, value: impl Into<Words>) -> Figure {
    Figure {
        label: label.into(),
        value: value.into(),
    }
}

fn base(
    s: &Shared,
    i: &Intake,
    p: &Profile,
    items: ContextItems,
    records: &[kernel::nouns::Event],
) -> Result<Value> {
    let db = s.db();
    let now = s.now();
    let id = &p.entity.id;
    let kind = kind_name(p.entity.kind.as_str());
    let memory = Memory::open(db)?;
    let mut rows = vec![];
    let untested = if advisor::situations::present(db)? {
        advisor::situations::untested_beliefs(db, now)?
    } else {
        vec![]
    };
    let mut untested_count = 0;
    let mut changes = vec![];
    let cards = memory.cards(id)?;
    let version = cards.last().map_or(0, |c| c.version);
    for c in cards.into_iter().rev() {
        let mut detail = vec![c.reason];
        detail.extend(c.rows.iter().map(|r| {
            format!(
                " · When {}, then {} ({:.2})",
                r.situation.strip_prefix("When ").unwrap_or(&r.situation),
                r.behaviour,
                r.confidence
            )
        }));
        changes.push(
            json!({"title":[{"on":c.recorded_at},format!(" · Card v{}",c.version)],"detail":detail}),
        );
    }
    for flag in memory.flags(id)? {
        changes.push(json!({"title":[{"on":flag.recorded_at}," · Rebuild flagged"],"detail":flag.differences}));
    }
    for b in memory.beliefs(id, now)? {
        let belief = &b.belief;
        for (v, why) in memory
            .versions(&belief.id)?
            .iter()
            .zip(memory.changes(&belief.id)?)
            .rev()
        {
            changes.push(json!({"title":[{"on":v.recorded_at},format!(" · {} · {:.2}",b.claim.behaviour,v.confidence)],"detail":[why]}));
        }
        if belief.state == BeliefState::Closed {
            continue;
        }
        let last = b.last_seen.unwrap_or(belief.valid_from);
        let old = b.origin == BeliefOrigin::Stated && last.plus(STANDS) <= now;
        let (state, tone) = if let Some(t) = b.expires {
            (json!(["Candidate · expires ", {"on": t}]), "warn")
        } else if old {
            (json!("Stated · check that it still holds"), "warn")
        } else if b.origin == BeliefOrigin::Stated {
            (json!("Stated · active"), "neutral")
        } else if belief.state == BeliefState::Candidate {
            (json!("Candidate"), "warn")
        } else {
            (json!("Active"), "good")
        };
        let citations: Vec<Value> = db.read_sql(|c| {
            c.prepare(
                "SELECT DISTINCT l.source,l.at,l.text,x.against FROM memory_links x
             JOIN memory_lines l ON l.record=x.record AND l.episode=x.episode
             WHERE x.belief=? AND x.recorded_at<=? ORDER BY l.at DESC",
            )?
            .query_map(params![belief.id.as_str(), now.0], |r| {
                let said = format!(
                    " · {} · {} · {}",
                    r.get::<_, String>(0)?,
                    if r.get::<_, bool>(3)? {
                        "against"
                    } else {
                        "for"
                    },
                    r.get::<_, String>(2)?
                );
                Ok(json!([{"on": Time(r.get(1)?)}, said]))
            })?
            .collect()
        })?;
        let evidence = if b.origin == BeliefOrigin::Stated && b.support + b.against == 0 {
            "Your statement".into()
        } else {
            format!("{} for, {} against", b.support, b.against)
        };
        if untested.contains(&belief.id) {
            untested_count += 1;
        }
        let grounding = if b.support > 0 { "observed" } else { "assumed" };
        rows.push(json!({"id":belief.id,"when":b.claim.situation,"then":b.claim.behaviour,"confidence":belief.confidence,"grounding":grounding,
            "state":{"text":state,"tone":tone},"evidence":evidence,"citations":citations,"lastSeen":last,"old":old}));
    }
    let goals:Vec<_>=memory.goals(id,now)?.into_iter().map(|g|json!({"title":g.goal,"quote":g.quote,"source":[{"on":g.said_at},format!(" · {}",g.record)]})).collect();
    let mut figures = vec![];
    let mut modelled = stated(p);
    behaviours(s, i, p, records, &mut figures, &mut modelled)?;
    if modelled.is_empty() {
        modelled.push(json!({"part":"Behaviour","grounding":"assumed"}));
    }
    let mut between = vec![];
    if kind == "person" {
        let tie = memory.tie("me", id.as_str(), now)?;
        between.push(figure("Tie strength", format!("{:.2}", tie.strength)));
        between.push(figure("Words exchanged", tie.words.to_string()));
    }
    let mut hours = [0.; 24];
    let handles = ingest::Identities::open(db)?.handles_of(id)?;
    let mut count = 0;
    let mut words = 0;
    for e in records {
        let written = |f| e.fields.get(f).and_then(kernel::nouns::Value::as_text);
        if e.kind.as_str() == "message"
            && privacy::author(e).is_some_and(|h| {
                handles.contains(&h)
                    || h == id.as_str()
                    || p.entity.keys.values().any(|v| privacy::handle(v) == h)
            })
            && !by_program(
                written("subject").unwrap_or_default(),
                written("body_text").unwrap_or_default(),
            )
        {
            count += 1;
            words += written("body_text").map_or(0, |v| own_text(v).split_whitespace().count());
            hours[e.at.0.rem_euclid(86400) as usize / 3600] += 1.;
        }
    }
    if count > 0 {
        figures.push(figure("Messages received", count.to_string()));
        figures.push(figure(
            "Mean message length",
            format!("{:.1} words", words as f64 / count as f64),
        ));
        for h in &mut hours {
            *h = *h * 100. / count as f64;
        }
    }
    track(s, p, &mut figures)?;
    between.extend(items.between(db, id)?);
    let (note, fidelity) = fidelity(s, p)?;
    let initials: String = p
        .name
        .split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .collect();
    let summary = match p.about().trim_end_matches('.') {
        "" => format!("Card v{version}"),
        about => format!("{about} · Card v{version}"),
    };
    let mut card = json!({"screen":"entity","name":p.name,"initials":initials,"kind":kind,"summary":summary,"settings":[],"modelled":modelled,"panels":{
        "beliefs":Panel::ready(json!({"note":format!("Card v{version} · confidence and evidence"),"rows":rows,"untested":{"count":untested_count,"text":"A choice you passed over cited these rows. Nothing has settled against them since."},"footnote":"Edits are kept as your statements. Deleting closes the row and preserves its history."})),
        "goals":Panel::ready(json!({"items":goals})),
        "changes":Panel::ready(json!({"items":changes})),
        "communicates":Panel::ready(json!({"figures":figures,"hours":hours})),
        "between":Panel::ready(json!({"figures":between})),
        "fidelity":Panel::ready(json!({"note":note,"figures":fidelity})),
    }});
    if !p.about().is_empty() {
        card["about"] = json!(p.about());
    }
    Ok(card)
}

fn track(s: &Shared, p: &Profile, figures: &mut Vec<Figure>) -> Result<()> {
    let tags: BTreeSet<String> = s.db().read_sql(|c| {
        c.prepare("SELECT forecast FROM intake_tags")?
            .query_map([], |r| r.get(0))?
            .collect()
    })?;
    let mut losses: BTreeMap<_, Vec<Loss>> = BTreeMap::new();
    let (mut total, mut scored, mut merged) = (0, 0, 0);
    for r in Ledger::read(s.db(), s.now())?.rows() {
        if !r.live || r.subject != p.entity.id {
            continue;
        }
        total += 1;
        if tags.contains(r.id.as_str()) {
            merged += 1;
        }
        if let Some(loss) = r.score {
            scored += 1;
            losses.entry(r.template).or_default().push(loss);
        }
    }
    figures.push(figure(
        "Track record",
        format!("{scored} of {total} forecasts scored"),
    ));
    if merged > 0 {
        figures.push(figure("Made while merged", merged.to_string()));
    }
    for (template, values) in losses {
        if let Some(mean) = Loss::mean(&values) {
            figures.push(figure(format!("{template} · mean loss"), mean.to_string()));
        }
    }
    Ok(())
}

/// What you stated about an entity, as the first parts of its model.
pub(crate) fn stated(p: &Profile) -> Vec<Value> {
    let mut parts = vec![];
    if let Some(r) = &p.range {
        parts.push(json!({"range":true,"part":format!("{} · {} to {}, best {} ({:.0}% stated confidence)",r.param,r.low,r.high,r.best,r.sure*100.),"grounding":"assumed"}));
    } else if let Some(prediction) = &p.prediction {
        parts.push(json!({"part":prediction,"grounding":"assumed"}));
    }
    for (key, value) in &p.entity.stated {
        if key != "estimate" || p.range.is_none() {
            parts.push(json!({"part":format!("{key} · {value}"),"grounding":"assumed"}));
        }
    }
    parts
}

/// What the packs model for every entity of a kind: the targets with a behaviour that can
/// answer for them.
pub(crate) fn targets<'a>(i: &'a Intake, kind: &KindId) -> BTreeSet<&'a Target> {
    let behaviours = i.schema.behaviours.values();
    behaviours
        .filter(|b| b.kind == *kind)
        .map(|b| &b.governs)
        .filter(|target| {
            let rungs = Rungs::of(&i.schema, kind, target);
            rungs.rule.is_some() || !rungs.steps.is_empty()
        })
        .collect()
}

fn behaviours(
    s: &Shared,
    i: &Intake,
    p: &Profile,
    records: &[kernel::nouns::Event],
    figures: &mut Vec<Figure>,
    modelled: &mut Vec<Value>,
) -> Result<()> {
    let learn = Learn::open(s.db())?;
    let kind = &p.entity.kind;
    let entity = &p.entity.id;
    let answers = answered(s, i, p, records)?;
    for target in targets(i, kind) {
        let Some(id) = learn.active(&i.schema, entity, kind, target, s.now())? else {
            continue;
        };
        let name = match target {
            Target::Event(e) => e.to_string(),
            Target::Variable(v) => v.clone(),
        };
        let b = &i.schema.behaviours[&id];
        let theirs = answers.as_ref().filter(|a| a.behaviour == id);
        modelled.push(json!({
            "part":name, "grounding":b.grounding,
            "method": {
                "id":id, "form":b.form, "about":b.about, "reads":b.reads, "on":b.on,
                "chance":theirs.map(|a|a.chance).or_else(||b.params.get("chance")?.as_number()),
                "counted":theirs.map(|a|json!({"asks":a.asks,"replies":a.replies,
                    "days":a.window.0 as f64/86_400.,"median":a.delay.as_ref().map(|d|d.best)})),
                "unit":b.params.get("unit").and_then(|v|v.as_text()), "range":theirs.and_then(|a|a.delay.as_ref()).or(b.assumed.as_ref()),
                "measure":b.assumed.as_ref().map(|_|forms::assumed::measure(b,p.range.as_ref()))
            }
        }));
        let beside = learn.beside(&i.schema, entity, kind, target, s.now())?;
        for q in i.schema.questions.values().filter(|q| q.about == *kind) {
            if let Some(fit) = learn.fit_in_force(&id, &q.question, entity, s.now())? {
                let fitted = format!("{:.3} fitted · {} observations", fit.rate, fit.n);
                let text = match &beside {
                    Some(r) => Words::Parts(vec![
                        format!("{fitted} · {} stated until ", r.stated.best).into(),
                        Part::On { on: r.until },
                    ]),
                    None => fitted.into(),
                };
                figures.push(figure(format!("{name} · {}", q.question), text));
            }
        }
    }
    Ok(())
}

/// What their own answers to you show, as a comparison about them would start from.
fn answered(
    s: &Shared,
    i: &Intake,
    p: &Profile,
    records: &[kernel::nouns::Event],
) -> Result<Option<Answers>> {
    let entity = &p.entity;
    let world = World {
        schema: i.schema.clone(),
        entities: BTreeMap::from([(entity.id.clone(), entity.clone())]),
        relations: Vec::new(),
    };
    let marks = triggers::marks(s.db())?;
    Ok(Answers::count(
        &world,
        &entity.id,
        records,
        Some(&marks),
        s.now(),
    ))
}

fn fidelity(s: &Shared, p: &Profile) -> Result<(String, Vec<Figure>)> {
    if kind_name(p.entity.kind.as_str()) != "person" {
        return Ok(("For people only".into(), vec![]));
    }
    let gate = Fidelity::open(s.db())?.decide(&p.entity.id, None, s.now())?;
    let verdict = match gate.status.verdict {
        Verdict::Passed => "Passed",
        Verdict::Failed => "Failed",
        _ => "Not tested yet",
    };
    let mut figures = vec![figure("Test", verdict)];
    // Only a check that has a model counts them. Before that, 0 would say they never replied.
    if gate.status.messages > 0 {
        figures.push(figure("Replies", gate.status.replies.to_string()));
    }
    if let Some(n) = gate.status.result.as_ref().and_then(|r| r.numbers.as_ref()) {
        figures.push(figure(
            "Accuracy / baseline",
            format!(
                "{:.1}% / {:.1}%",
                100. * n.accuracy,
                100. * n.baseline_accuracy
            ),
        ));
        figures.push(figure(
            "Gain and interval",
            format!(
                "{:.3} ({:.3} to {:.3})",
                n.gain.estimate, n.gain.low, n.gain.high
            ),
        ));
        figures.push(figure("Spread ratio", format!("{:.2}", n.spread.ratio)));
        figures.push(figure(
            "Card swaps worse",
            format!(
                "{} of {}",
                n.swaps.iter().filter(|s| s.worse).count(),
                n.swaps.len()
            ),
        ));
    }
    if let Some(next) = gate.status.next {
        figures.push(figure(
            "Next eligible",
            Words::Parts(vec![Part::On { on: next }]),
        ));
    }
    Ok((gate.why(), figures))
}
