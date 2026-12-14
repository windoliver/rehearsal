//! One card for the page and terminal. Access is resolved from provenance
//! before reading the text of any belief, episode or commitment.
use super::attached::{self, Page};
use super::kind_name;
use crate::{
    Shared,
    context_items::{Access, ContextItems},
    settings,
    views::{Figure, Panel},
};
use anyhow::{Context, Result, ensure};
use intake::{Intake, Profile};
use kernel::api::StoreError;
use kernel::ledger::Loss;
use kernel::nouns::{BeliefState, Time};
use kernel::schema::Target;
use learn::{
    Learn,
    fidelity::{Fidelity, Verdict},
};
use memory::{BeliefOrigin, Memory};
use scoring::ledger::Ledger;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use store::rusqlite::params;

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
    let db = s.db();
    let id = &p.entity.id;
    let local = || -> Result<Access> {
        let url = format!(
            "http://127.0.0.1:{}/world/{}/{}",
            s.info().port,
            kind_name(p.entity.kind.as_str()),
            id
        );
        Ok(Access::LocalOnly(url.parse()?))
    };
    let Ok(settings) = settings::read(s.root()) else {
        return local();
    };
    let scopes = privacy::Book::stored(db)?;
    let mut sources = BTreeSet::new();
    Memory::open(db)?;
    let links = ingest::Identities::open(db)?;
    let ingest = ingest::Ingest::open(db)?;
    for member in std::iter::once(id.as_str()).chain(
        i.merged
            .iter()
            .filter(|(_, v)| v.as_str() == id.as_str())
            .map(|(k, _)| k.as_str()),
    ) {
        let profile = &i.profiles[member];
        sources.extend(profile.sources.iter().cloned());
        let from_memory:Vec<String>=db.read_sql(|c|c.prepare(
            "SELECT DISTINCT l.source FROM memory_people p JOIN memory_lines l ON p.episode=l.episode WHERE p.entity=?")?
            .query_map([member],|r|r.get(0))?.collect())?;
        sources.extend(from_memory);
        let records: BTreeSet<_> = links.records_of(&profile.entity.id)?.into_iter().collect();
        let handles: BTreeSet<_> = profile
            .entity
            .keys
            .values()
            .map(|v| privacy::handle(v))
            .collect();
        for e in i.records()? {
            if records.contains(&e.id)
                || privacy::author(&e)
                    .into_iter()
                    .chain(privacy::others(&e))
                    .any(|h| handles.contains(&h))
            {
                sources.extend(intake::sources(&e));
                sources.extend(ingest.seen_via(&e.id)?.into_iter().map(|line| line.source));
            }
        }
    }
    if sources.is_empty() {
        sources.insert("default".to_string());
    }
    for name in sources {
        let scope = scopes.iter().find(|sc| sc.source.as_str() == name);
        if scope.is_some_and(|sc| sc.marks.sensitive || !sc.enabled) {
            return local();
        }
        let fallback = if scope.is_some_and(|sc| sc.marks.work) {
            "work"
        } else {
            "default"
        };
        let endpoint = settings
            .endpoints
            .get(&name)
            .or_else(|| settings.endpoints.get(fallback));
        if endpoint.is_none_or(|v| v.trim().eq_ignore_ascii_case("local")) {
            return local();
        }
    }
    Ok(Access::Text)
}

pub(super) fn context(s: &Shared, i: &Intake, query: &str, items: ContextItems) -> Result<Value> {
    let p = resolve(i, query)?;
    let access = access(s, i, p)?;
    let text = items.context(s.db(), &p.entity.id, access, || {
        let records = i.records().map_err(|e| StoreError(e.to_string()))?;
        let ledger = Ledger::read(s.db(), s.now())?;
        let card = base(s, i, p, ContextItems::Absent, &records, &ledger)
            .map_err(|e| StoreError(e.to_string()))?;
        Ok(render(&card))
    })?;
    Ok(json!(text))
}

// Explicit allow-list of display fields. No ids, private interview notes,
// hidden history, raw source data or other view metadata are serialised.
fn render(v: &Value) -> String {
    let mut lines = vec![];
    let mut add = |v: &Value| {
        if let Some(text) = v.as_str() {
            lines.push(text.to_owned())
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
        for key in ["when", "then", "evidence", "lastSeen"] {
            add(&row[key]);
        }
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

pub(super) fn view(s: &Shared, i: &Intake, query: &str, items: ContextItems) -> Result<Value> {
    local(s, i, query, items, None)
}

/// One page of one type attached to the entity, read off the same local view.
pub(super) fn page(
    s: &Shared,
    i: &Intake,
    query: &str,
    items: ContextItems,
    page: Page,
) -> Result<Value> {
    let mut card = local(s, i, query, items, Some(page))?;
    Ok(card["overview"]["attached"][0].take())
}

fn local(
    s: &Shared,
    i: &Intake,
    query: &str,
    items: ContextItems,
    page: Option<Page>,
) -> Result<Value> {
    let p = resolve(i, query)?;
    let records = i.records()?;
    let ledger = Ledger::read(s.db(), s.now())?;
    let mut card = base(s, i, p, items, &records, &ledger)?;
    // Keep message excerpts local. The agent context path uses base() behind
    // its own access checks and does not include the local relationship view.
    let (mut overview, matched) =
        super::connections::overview(i, &records, Some(p.entity.id.as_str()));
    let world = i.world();
    let mut questions = vec![];
    if advisor::situations::present(s.db())? {
        let advisor = advisor::situations::Advisor::new(s.db(), &world, vec![])?;
        let situations = advisor.situations()?;
        let for_entity = || situations.iter().filter(|sit| sit.subject == p.entity.id);
        let mut open: Vec<_> = for_entity()
            .filter(|sit| {
                sit.state.pending()
                    && sit.state != advisor::situations::State::Dismissed
                    && sit.deadline >= s.now()
            })
            .collect();
        open.sort_by_key(|sit| sit.raised_at);
        questions.extend(open.iter().rev().map(|sit| json!({"id":sit.id,"text":sit.text,"at":sit.raised_at.to_string(),"simulated":sit.job.is_some()})));
        if let Some(newest) = questions.first() {
            overview["decision"] = newest.clone();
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
                .map(|c| c.about.as_str())
                .unwrap_or("Another choice");
            overview["recorded"] =
                json!({"id":past.id,"text":past.text,"at":taken.at.to_string(),"choice":choice});
        }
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
    if p.range.is_some() || !p.links.is_empty() {
        let history: Vec<(i64, String)> = s.db().read_sql(|c| {
            c.prepare("SELECT recorded_at,body FROM intake_versions WHERE object=? AND recorded_at<=? ORDER BY seq DESC LIMIT 51")?
            .query_map(store::rusqlite::params![format!("entity:{}",p.entity.id),s.now().0], |r| Ok((r.get(0)?,r.get(1)?)))?.collect()
        })?;
        if let Some(changes) = card["panels"]["changes"]["data"]["items"].as_array_mut() {
            for pair in history.windows(2) {
                if let (Ok(current), Ok(old)) = (
                    serde_json::from_str::<Profile>(&pair[0].1),
                    serde_json::from_str::<Profile>(&pair[1].1),
                ) && (old.range != current.range || old.links != current.links)
                    && let Some(detail) = crate::decision::attention::difference(&old, &current)
                {
                    let title = if old.range != current.range {
                        "Estimate revised"
                    } else {
                        "Connection revised"
                    };
                    changes.push(json!({"title":format!("{} · {title}",day(Time(pair[0].0))),"detail":[detail]}));
                }
            }
        }
    }
    if kind_name(p.entity.kind.as_str()) != "person"
        && let Some(note) =
            crate::decision::attention::list(s.db(), s.now(), Some(p.entity.id.as_str()), &[])?
                .first()
    {
        overview["update"] = json!(note);
    }
    let source = attached::Source {
        db: s.db(),
        world: &world,
        entity: &p.entity.id,
        card: &card,
        questions,
        ledger: &ledger,
    };
    overview["attached"] = json!(attached::groups(source, matched, page)?);
    card["overview"] = overview;
    Ok(card)
}

fn figure(label: impl Into<String>, value: impl Into<String>) -> Figure {
    Figure {
        label: label.into(),
        value: value.into(),
    }
}
fn day(t: Time) -> String {
    t.to_string()[..10].into()
}

/// What the card says of an entity no part of which is modelled.
pub(super) fn unmodelled() -> Value {
    json!({"part":"Behaviour","grounding":"assumed"})
}

fn base(
    s: &Shared,
    i: &Intake,
    p: &Profile,
    items: ContextItems,
    records: &[kernel::nouns::Event],
    ledger: &Ledger,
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
            json!({"title":format!("{} · Card v{}",day(c.recorded_at),c.version),"detail":detail}),
        );
    }
    for flag in memory.flags(id)? {
        changes.push(json!({"title":format!("{} · Rebuild flagged",day(flag.recorded_at)),"detail":flag.differences}));
    }
    for b in memory.beliefs(id, now)? {
        let belief = &b.belief;
        for (v, why) in memory
            .versions(&belief.id)?
            .iter()
            .zip(memory.changes(&belief.id)?)
            .rev()
        {
            changes.push(json!({"title":format!("{} · {} · {:.2}",day(v.recorded_at),b.claim.behaviour,v.confidence),"detail":[why]}));
        }
        if belief.state == BeliefState::Closed {
            continue;
        }
        let (state, tone) = if let Some(t) = b.expires {
            (format!("Candidate · expires {}", day(t)), "warn")
        } else if b.origin == BeliefOrigin::Stated {
            ("Stated · active".into(), "neutral")
        } else if belief.state == BeliefState::Candidate {
            ("Candidate".into(), "warn")
        } else {
            ("Active".into(), "good")
        };
        let citations: Vec<String> = db.read_sql(|c| {
            c.prepare(
                "SELECT DISTINCT l.source,l.at,l.text,x.against FROM memory_links x
             JOIN memory_lines l ON l.record=x.record AND l.episode=x.episode
             WHERE x.belief=? AND x.recorded_at<=? ORDER BY l.at DESC",
            )?
            .query_map(params![belief.id.as_str(), now.0], |r| {
                Ok(format!(
                    "{} · {} · {} · {}",
                    day(Time(r.get(1)?)),
                    r.get::<_, String>(0)?,
                    if r.get::<_, bool>(3)? {
                        "against"
                    } else {
                        "for"
                    },
                    r.get::<_, String>(2)?
                ))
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
        rows.push(json!({"id":belief.id,"when":b.claim.situation,"then":b.claim.behaviour,"confidence":belief.confidence,
            "state":{"text":state,"tone":tone},"evidence":evidence,"citations":citations,"lastSeen":day(b.last_seen.unwrap_or(belief.valid_from))}));
    }
    let goals:Vec<_>=memory.goals(id,now)?.into_iter().map(|g|json!({"title":g.goal,"quote":g.quote,"source":format!("{} · {}",day(g.said_at),g.record)})).collect();
    let mut figures = vec![];
    let mut modelled = vec![];
    if let Some(r) = &p.range {
        modelled.push(json!({"range":true,"part":format!("{} · {} to {}, best {} ({:.0}% stated confidence)",r.param,r.low,r.high,r.best,r.sure*100.),"grounding":"assumed"}));
    } else if let Some(prediction) = &p.prediction {
        modelled.push(json!({"part":prediction,"grounding":"assumed"}));
    }
    for (key, value) in &p.entity.stated {
        if key != "estimate" || p.range.is_none() {
            modelled.push(json!({"part":format!("{key} · {value}"),"grounding":"assumed"}));
        }
    }
    behaviours(s, i, p, &mut figures, &mut modelled)?;
    if modelled.is_empty() {
        modelled.push(unmodelled());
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
        if e.kind.as_str() == "message"
            && privacy::author(e).is_some_and(|h| {
                handles.contains(&h)
                    || h == id.as_str()
                    || p.entity.keys.values().any(|v| privacy::handle(v) == h)
            })
        {
            count += 1;
            words += e
                .fields
                .get("body_text")
                .and_then(kernel::nouns::Value::as_text)
                .map_or(0, |v| v.split_whitespace().count());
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
    track(s, p, ledger, &mut figures)?;
    between.extend(items.between(db, id)?);
    let (note, fidelity) = fidelity(s, p)?;
    let initials: String = p
        .name
        .split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .collect();
    let summary = if p.description.is_empty() {
        format!("Card v{version}")
    } else {
        format!("{} · Card v{version}", p.description.trim_end_matches('.'))
    };
    Ok(
        json!({"screen":"entity","name":p.name,"initials":initials,"kind":kind,"summary":summary,"settings":[],"modelled":modelled,"panels":{
            "beliefs":Panel::ready(json!({"note":format!("Card v{version} · confidence and evidence"),"rows":rows,"untested":{"count":untested_count,"text":"A choice you passed over cited these rows. Nothing has settled against them since."},"footnote":"Edits are kept as your statements. Deleting closes the row and preserves its history."})),
            "goals":Panel::ready(json!({"items":goals})),
            "changes":Panel::ready(json!({"items":changes})),
            "communicates":Panel::ready(json!({"figures":figures,"hours":hours})),
            "between":Panel::ready(json!({"figures":between})),
            "fidelity":Panel::ready(json!({"note":note,"figures":fidelity})),
        }}),
    )
}

fn track(s: &Shared, p: &Profile, ledger: &Ledger, figures: &mut Vec<Figure>) -> Result<()> {
    let tags: BTreeSet<String> = s.db().read_sql(|c| {
        c.prepare("SELECT forecast FROM intake_tags")?
            .query_map([], |r| r.get(0))?
            .collect()
    })?;
    let mut losses: BTreeMap<_, Vec<Loss>> = BTreeMap::new();
    let (mut total, mut scored, mut merged) = (0, 0, 0);
    for r in ledger.rows() {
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

fn behaviours(
    s: &Shared,
    i: &Intake,
    p: &Profile,
    figures: &mut Vec<Figure>,
    modelled: &mut Vec<Value>,
) -> Result<()> {
    let learn = Learn::open(s.db())?;
    let kind = &p.entity.kind;
    let entity = &p.entity.id;
    let targets: BTreeSet<_> = i
        .schema
        .behaviours
        .values()
        .filter(|b| b.kind == *kind)
        .map(|b| &b.governs)
        .collect();
    for target in targets {
        let Some(id) = learn.active(&i.schema, entity, kind, target, s.now())? else {
            continue;
        };
        let name = match target {
            Target::Event(e) => e.to_string(),
            Target::Variable(v) => v.clone(),
        };
        let b = &i.schema.behaviours[&id];
        modelled.push(json!({
            "part":name, "grounding":b.grounding,
            "method": {
                "id":id, "form":b.form, "about":b.about, "reads":b.reads, "on":b.on,
                "chance":b.params.get("chance").and_then(|v|v.as_number()),
                "unit":b.params.get("unit").and_then(|v|v.as_text()), "range":b.assumed
            }
        }));
        let beside = learn.beside(&i.schema, entity, kind, target, s.now())?;
        for q in i.schema.questions.values().filter(|q| q.about == *kind) {
            if let Some(fit) = learn.fit_in_force(&id, &q.question, entity, s.now())? {
                let mut text = format!("{:.3} fitted · {} observations", fit.rate, fit.n);
                if let Some(r) = &beside {
                    text.push_str(&format!(
                        " · {} stated until {}",
                        r.stated.best,
                        day(r.until)
                    ));
                }
                figures.push(figure(format!("{name} · {}", q.question), text));
            }
        }
    }
    Ok(())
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
    let mut figures = vec![
        figure("Test", verdict),
        figure("Replies", gate.status.replies.to_string()),
    ];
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
        figures.push(figure("Next eligible", day(next)));
    }
    Ok((gate.why(), figures))
}
