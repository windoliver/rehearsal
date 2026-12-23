//! A saved rehearsal uses #26's activation-bound cache. A simulation uses
//! #24's immutable events and the citations of each cached voice response.
//! A fork keeps only a pointer to the selected prefix, never a copy of speech.
use super::*;
use advisor::{
    rehearse::{Rehearse, Start},
    runs::Plan,
};
use axum::http::Uri;
use forms::voice::{Reply, Said};
use serde::Deserialize;
use std::collections::BTreeSet;
use store::rusqlite::{OptionalExtension, params};

pub(crate) fn speakers(s: &Shared, job: &str) -> Result<BTreeSet<EntityId>> {
    let names: Vec<String> = s.db().read_sql(|c| {
        let mut q = c.prepare("SELECT DISTINCT json_extract(j.value,'$.entity') FROM advisor_runs r, json_each(r.said) j WHERE r.job=?")?;
        q.query_map([job], |r| r.get(0))?.collect()
    })?;
    Ok(names.into_iter().map(EntityId::new).collect())
}

/// A voice run is safe only if every speaker passed before the frame was
/// frozen under the still-current activation. A later pass cannot unlock it.
/// Rule-only runs (e.g. reply timing) have no personal speech to release.
/// Gives the person whose replies hold it back, and why.
pub(crate) fn closed<V: Wire>(
    s: &Shared,
    plan: &Plan,
    job: &str,
) -> Result<Option<(EntityId, String)>> {
    let mut people = speakers(s, job)?;
    if people.is_empty()
        && !plan
            .behaviours()
            .any(|b| b.form == forms::voice::VOICE.form)
    {
        return Ok(None);
    }
    people.insert(plan.ask.subject.clone());
    let fidelity = Fidelity::open(s.db())?;
    let voice = V::voice(s.db());
    let setup = voice.as_ref().and_then(|v| v.setup());
    for p in people {
        let gate = fidelity.decide(&p, setup.as_ref(), s.now())?;
        if !gate.open {
            return Ok(Some((p, gate.why())));
        }
        if setup.is_none()
            || gate
                .status
                .result
                .is_none_or(|r| r.at >= plan.frame.recorded_at)
        {
            return Ok(Some((
                p,
                "this run predates a verified current pass".into(),
            )));
        }
    }
    Ok(None)
}

/// Why a run may not be shown, if so, with the name on the person's card (issue 329).
pub(crate) fn withheld<V: Wire>(
    s: &Shared,
    w: &World,
    plan: &Plan,
    job: &str,
) -> Result<Option<String>> {
    closed::<V>(s, plan, job)?
        .map(|found| by_name(s, w, found))
        .transpose()
}

/// Who holds a run back and why, with the identifier: for the terminal and the agent, where
/// nothing checked that the person is not kept on this machine.
pub(super) fn by_identifier((person, why): (EntityId, String)) -> String {
    format!("{person} · {why}")
}

/// Who holds a run back and why, with the name on their card.
pub(crate) fn by_name(s: &Shared, w: &World, (person, why): (EntityId, String)) -> Result<String> {
    let name = situations::display_name(s.db(), w, &person)?;
    Ok(format!("{name} · {why}"))
}

pub(super) fn weakest<V: Wire>(s: &Shared, plan: &Plan, job: &str, world: &World) -> Result<Value> {
    let mut people = speakers(s, job)?;
    people.insert(plan.ask.subject.clone());
    let f = Fidelity::open(s.db())?;
    let v = V::voice(s.db());
    let setup = v.as_ref().and_then(|v| v.setup());
    let mut ranked = vec![];
    for p in people {
        let g = f.decide(&p, setup.as_ref(), s.now())?;
        let gain = g
            .status
            .result
            .as_ref()
            .and_then(|r| r.numbers.as_ref())
            .map(|n| n.gain.low);
        ranked.push((
            g.open,
            gain.unwrap_or(f64::NEG_INFINITY),
            g.status.replies,
            json!({
                "name":situations::display_name(s.db(),world,&p)?,"why":g.why(),"replies":g.status.replies
            }),
        ));
    }
    ranked.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    Ok(ranked.remove(0).3)
}

/// With `?ask=<item>`, the ask you owe the person that a new rehearsal answers (#270). With
/// `&situation=` and `&choice=`, the decision it practises. It carries what your guides and
/// your records have for it before a word is written.
pub(super) async fn begin<V: Wire>(
    State(s): State<Shared>,
    Path(person): Path<String>,
    uri: Uri,
) -> Response {
    let given = |name: &str| crate::screens::params(&uri, name).into_iter().next();
    let (ask, situation, choice) = (given("ask"), given("situation"), given("choice"));
    super::read(s, move |s| {
        let w = world(s)?;
        let person = EntityId::new(person);
        ensure!(is_person(&w, &person), "Choose a person in World to rehearse with.");
        let v = V::voice(s.db());
        let r = Rehearse::open(s.db(), &w, v.as_deref())?;
        let gate = r.gate(&person, s.now())?;
        let why = if gate.open && v.is_none() { "No model is connected for personal replies".into() } else { gate.why() };
        let name = situations::display_name(s.db(), &w, &person)?;
        let mut data = json!({"settings":settings(s),"person":person,"name":name,"why":why,"turns":[],"variations":[],"mode":if gate.open&&v.is_some(){"simulated"}else{"practice"}});
        if let Some(item) = &ask {
            data["ask"] = json!(r.answering(item, &person)?);
        }
        let of = json!({"person":person,"ask":data["ask"],"situation":situation,"choice":choice});
        help(s, &w, &of, &mut data)?;
        Ok(data)
    })
    .await
}

/// What a rehearsal is about, and what your guides and your records have for it, brought up
/// without being asked.
fn help(s: &Shared, w: &World, of: &Value, data: &mut Value) -> Result<()> {
    let of = guidance::Practised::read(s, w, of)?;
    if let Some(text) = of.decision() {
        data["decision"] = json!(text);
    }
    if let Some(found) = of.guidance(s, w)? {
        data["guidance"] = found;
    }
    data["facts"] = json!(facts::worth_knowing(s, w, &of)?);
    Ok(())
}

fn rehearsal<V: Wire>(
    s: &Shared,
    id: &str,
    person: Option<&str>,
    through: Option<u32>,
) -> Result<Value> {
    let w = world(s)?;
    let v = V::voice(s.db());
    let r = Rehearse::open(s.db(), &w, v.as_deref())?;
    let parent = r.rehearsal(id)?;
    ensure!(
        person.is_none_or(|p| p == parent.person.as_str()),
        "This rehearsal belongs to a different person"
    );
    let prefix: Option<(String, String, u32, u32)> = s.db().read_sql(|c| {
        if !c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='decision_prefix')", [], |r| r.get::<_, bool>(0))? {
            return Ok(None);
        }
        c.query_row(
            "WITH RECURSIVE ancestors(id) AS (SELECT ? UNION SELECT r.forked_from FROM rehearse_rehearsals r JOIN ancestors a ON r.id=a.id)
          SELECT situation,job,seed,step FROM decision_prefix WHERE rehearsal IN ancestors",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
    })?;
    let history = match prefix {
        Some((sit, job, seed, n)) if n > 0 => {
            Some((simulation::<V>(s, &sit, seed, Some(&job))?, n))
        }
        _ => None,
    };
    let mut data = json!(r.show(id, s.now())?);
    if let Some(n) = through {
        let turns = data["turns"].as_array_mut().unwrap();
        ensure!(turns.iter().any(|t| t["n"] == n), "No such turn");
        turns.retain(|t| t["n"].as_u64().unwrap() <= u64::from(n));
        data.as_object_mut().unwrap().retain(|k, _| {
            matches!(
                k.as_str(),
                "mode" | "why" | "rehearsal" | "turns" | "person"
            )
        });
    }
    if data["mode"] == "practice" {
        data.as_object_mut().unwrap().remove("resample");
    }
    data["settings"] = json!(settings(s));
    data["name"] = json!(situations::display_name(s.db(), &w, &parent.person)?);
    // The rehearsal itself carries what helps with it. A replay of its turns does not.
    if through.is_none() {
        let of = data.clone();
        help(s, &w, &of, &mut data)?;
    }
    if let Some(ref sit) = parent.situation {
        let a = advisor(s, &w)?;
        // A stop line kept with the choice (#255) is not this rehearsal's if-then.
        data["planned"] = json!(
            a.plans()?
                .iter()
                .any(|p| &p.situation == sit && !p.is_stop())
        );
    }
    if let Some((run, n)) = history {
        data["prefix"] = json!(
            run["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .take(n as usize)
                .collect::<Vec<_>>()
        );
        data["prefixWhy"] = run["withheld"].clone();
    }
    Ok(data)
}

pub(super) async fn saved<V: Wire>(
    State(s): State<Shared>,
    Path((person, id)): Path<(String, String)>,
) -> Response {
    super::read(s, move |s| rehearsal::<V>(s, &id, Some(&person), None)).await
}

// Preserve the machine-facing participant keys for replay. Resolve labels only
// after the same evidence checks as the events and never expose unrelated cards.
pub(super) fn participants(
    s: &Shared,
    w: &World,
    plan: &Plan,
) -> Result<std::collections::BTreeMap<String, String>> {
    let mut names = std::collections::BTreeMap::new();
    for c in &plan.choices {
        if !names.contains_key(c.subject.as_str()) {
            names.insert(
                c.subject.to_string(),
                situations::display_name(s.db(), w, &c.subject)?,
            );
        }
    }
    Ok(names)
}

pub(crate) fn simulation<V: Wire>(
    s: &Shared,
    id: &str,
    seed: u32,
    requested: Option<&str>,
) -> Result<Value> {
    let w = world(s)?;
    let a = advisor(s, &w)?;
    let sit = a.situation(id)?;
    let job = requested
        .or(sit.job.as_deref())
        .context("No simulation for this situation")?;
    ensure!(
        sit.job.as_deref() == Some(job) || sit.jobs_before.iter().any(|j| j == job),
        "No such run for this situation"
    );
    let runner = Runner::new(s.db(), &w)?;
    let plan = runner.plan(job)?;
    let shown = runner.shown(job, s.now())?;
    let choice = shown
        .choices
        .iter()
        .find(|c| c.seeds_done.contains(&seed))
        .with_context(|| match shown.partial {
            true => "This run has not completed".to_owned(),
            false => format!("Run {seed} was not played in this comparison"),
        })?;
    let drafted = sit.choices.iter().find(|c| c.choice == choice.choice);
    // Whom this choice asks: the choices of one ask can be for different people and teams.
    let who = drafted.map_or(&sit.subject, |c| c.subject(&sit.subject));
    let mut data = json!({"settings":settings(s),"id":id,"seed":seed,"job":job,"person":who,"choice":choice.choice,
        "canRehearse":is_person(&w,who),
        "about":drafted.map(|c| c.words()),
        "text":sit.text,"partial":shown.partial,"failed":choice.failed,"asked":choice.asked});
    if let Some(why) = withheld::<V>(s, &w, &plan, job)? {
        data["withheld"] = json!(why);
        return Ok(data);
    }
    let (events, said): (String, String) = s.db().read_sql(|c| {
        c.query_row(
            "SELECT events,said FROM advisor_runs WHERE job=? AND seed=?",
            params![job, seed],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    })?;
    let mut steps = vec![];
    let mut participants = participants(s, &w, &plan)?;
    for e in serde_json::from_str::<Vec<kernel::nouns::Event>>(&events)? {
        let mut names = Vec::new();
        for id in &e.entities {
            if !participants.contains_key(id.as_str()) {
                participants.insert(id.to_string(), situations::display_name(s.db(), &w, id)?);
            }
            names.push(participants[id.as_str()].clone());
        }
        steps.push((
            e.at,
            json!({"engine":e.kind,"who":e.entities,"names":names,"at":e.at,"fields":e.fields}),
        ));
    }
    let voice = V::voice(s.db());
    for line in serde_json::from_str::<Vec<Said>>(&said)? {
        let v = voice
            .as_ref()
            .context("No voice is connected for this run")?;
        let Some(text) = v.gateway().cached(&line.key)? else {
            data["withheld"] = json!("The cached speech for this run is no longer available.");
            return Ok(data);
        };
        let reply: Reply = serde_json::from_str(&text)?;
        if !reply.says.is_empty() {
            let cites = citation::messages(s.db(), &line.cites, s.now(), false)?;
            steps.push((
                line.at,
                json!({"speaker":line.entity,"name":situations::display_name(s.db(), &w, &line.entity)?,"speech":reply.says,"at":line.at,
                "trigger":line.trigger,"cites":cites}),
            ));
        }
    }
    steps.sort_by_key(|(at, _)| *at);
    if let Some(why) = withheld::<V>(s, &w, &plan, job)? {
        data["withheld"] = json!(why);
        return Ok(data);
    }
    data["steps"] = json!(steps.into_iter().map(|(_, line)| line).collect::<Vec<_>>());
    data["participants"] = json!(participants);
    data["paths"] = json!(choice.paths);
    data["seeds"] = json!(choice.seeds_done);
    Ok(data)
}

pub(super) async fn read<V: Wire>(
    State(s): State<Shared>,
    Path((id, seed)): Path<(String, u32)>,
    uri: axum::http::Uri,
) -> Response {
    let job = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .find_map(|v| v.strip_prefix("job="))
        .map(str::to_owned);
    super::read(s, move |s| {
        if id.starts_with("reh-") {
            rehearsal::<V>(s, &id, None, Some(seed))
        } else {
            simulation::<V>(s, &id, seed, job.as_deref())
        }
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Fork {
    step: u32,
    job: Option<String>,
}
pub(super) async fn fork<V: Wire>(
    State(s): State<Shared>,
    Path((id, seed)): Path<(String, u32)>,
    Json(b): Json<Fork>,
) -> Response {
    super::read(s, move |s| {
        let w = world(s)?;
        let v = V::voice(s.db());
        let r = Rehearse::open(s.db(), &w, v.as_deref())?;
        if id.starts_with("reh-") {
            ensure!(b.step <= seed, "Step is after the saved turn");
            let fork = r.fork(&id, b.step, None, s.now())?;
            return Ok(json!({"rehearsal":fork.rehearsal,"person":fork.person}));
        }
        let run = simulation::<V>(s, &id, seed, b.job.as_deref())?;
        ensure!(
            b.step as usize <= run["steps"].as_array().map_or(0, Vec::len),
            "No such step"
        );
        let start = Start {
            person: serde_json::from_value(run["person"].clone())?,
            choice: Some(serde_json::from_value(run["choice"].clone())?),
            situation: Some(id.clone()),
            channel: Default::default(),
            draft: None,
            ask: None,
        };
        let fork = r.start(&start, s.now())?;
        s.db().write_sql(|tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS decision_prefix (
                rehearsal TEXT PRIMARY KEY,
                situation TEXT NOT NULL,
                job TEXT NOT NULL,
                seed INTEGER NOT NULL,
                step INTEGER NOT NULL
            ) STRICT;",
            )?;
            tx.execute(
                "INSERT INTO decision_prefix VALUES(?,?,?,?,?)",
                params![fork.rehearsal, id, run["job"].as_str(), seed, b.step],
            )
        })?;
        Ok(json!({"rehearsal":fork.rehearsal,"person":fork.person}))
    })
    .await
}
