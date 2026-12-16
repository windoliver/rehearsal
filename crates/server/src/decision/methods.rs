use super::*;
use intake::methods::{Catalog, ClaimTie, Compiled, Library, Source, State as Standing, Statement};
use serde::Deserialize;
use std::collections::BTreeSet;

fn catalog(s: &Shared) -> Result<Catalog> {
    Catalog::installed(s.db(), wire::packs(s.root()).map_err(anyhow::Error::msg)?)
}

fn claim_catalog(s: &Shared) -> Result<Catalog> {
    let mut cat = catalog(s)?;
    let w = world(s)?;
    let names = reviewed_names(s.db())?;
    for (id, entity) in &w.entities {
        if is_person(&w, id) && cat.kinds.contains(entity.kind.as_str()) {
            let name = names.get(id.as_str()).or_else(|| entity.keys.get("name"));
            cat.people
                .insert(id.clone(), name.cloned().unwrap_or_else(|| id.to_string()));
        }
    }
    Ok(cat)
}

fn title(row: &Statement) -> String {
    match &row.compiled {
        Some(Compiled::Claim(_)) if row.state == Standing::Note => {
            "Assumed belief · Methods only".into()
        }
        Some(Compiled::Claim(_)) => "Assumed belief".into(),
        Some(Compiled::Move(c)) if c.opens.is_empty() => {
            format!("Choice · {} · Not forecast", c.choice)
        }
        Some(Compiled::Move(c)) => format!("Choice · {}", c.choice),
        Some(Compiled::Cue(c)) => format!("Trigger · {}", c.trigger),
        Some(Compiled::Measure(q)) => format!("Question · {}", q.question),
        None if row.state == Standing::Note => "Note only".into(),
        _ => "Draft".into(),
    }
}

pub(super) async fn list(State(s): State<Shared>) -> Response {
    read(s, |s| {
        let cat = claim_catalog(s)?;
        let rows = Library::new(s.db(), s.now())
            .with_catalog(&cat)
            .statements()?;
        let used = guides::used(s, &rows)?;
        let statements = rows
            .iter()
            .filter(|r| r.state != Standing::Rejected)
            .map(|r| {
                json!({"id":r.id,"name":r.name,"chapter":r.chapter,"section":r.section,"text":r.text,"kind":r.kind,
                "label":r.source_label(),"passage":r.passage,"state":r.state,"title":title(r),
                "tie":r.tie,"target":guides::target(r),"legacy":r.legacy_claim(),
                "helped":r.helped,"harmed":r.harmed,"decisions":used.get(&r.id).map_or(&[][..], Vec::as_slice)})
            })
            .collect::<Vec<_>>();
        let lessons = learn::Learn::open(s.db())?
            .lessons()?
            .into_iter()
            .map(|l| {
                json!({
                    "text":l.text,"origin":l.origin.name(),"helped":l.helped,"harmed":l.harmed,"retired":l.retired,
                    "too_few":(l.scored as usize) < scoring::ledger::JUDGED_USES
                })
            })
            .collect::<Vec<_>>();
        Ok(json!({"statements":statements,"guides":guides::guides(&rows, &used),"lessons":lessons,"kinds":cat.kinds,"people":cat.people,"templates":{
            "move":cat.moves.keys().collect::<Vec<_>>(),"cue":cat.cues.keys().collect::<Vec<_>>(),
            "measure":cat.measures.keys().collect::<Vec<_>>()}}))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PackDraft {
    ids: Vec<String>,
    kind: String,
}

pub(super) async fn pack(State(s): State<Shared>, Json(b): Json<PackDraft>) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let folder = Library::new(s.db(), s.now())
            .with_catalog(&catalog(s)?)
            .draft_pack(&b.ids, &b.kind)?;
        Ok(json!({"folder":folder, "data":s.root()}))
    })
    .await
}

fn updated(s: &Shared) -> Value {
    s.events().publish("intake", json!({"methods":true}));
    json!({"ok":true})
}
#[derive(Deserialize)]
pub(super) struct Draft {
    #[serde(flatten)]
    source: Source,
    points: Option<Vec<intake::methods::Point>>,
}

pub(super) async fn draft<D: crate::remember::Door>(
    State(s): State<Shared>,
    Json(Draft { source, points }): Json<Draft>,
) -> Response {
    read(s, move |s| {
        ensure!(
            points.is_none() || source.origin == intake::methods::Origin::Given,
            "Points require a given document"
        );
        let source =
            if source.origin != intake::methods::Origin::Given && source.text.trim().is_empty() {
                let gateway = D::gateway(s.db()).map_err(anyhow::Error::msg)?.context(
                    "No model is connected. Supply guidance to review or add the original text.",
                )?;
                source.recall(&gateway)?
            } else {
                source
            };
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let rows = Library::new(s.db(), s.now()).draft_points(source, points)?;
        let mut reply = updated(s);
        reply["first"] = json!(
            rows.iter()
                .find(|r| r.state == Standing::Draft)
                .unwrap_or(&rows[0])
                .id
        );
        Ok(reply)
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct Review {
    accept: bool,
    target: Option<String>,
    kind: Option<intake::methods::Kind>,
    text: Option<String>,
    tie: Option<ClaimTie>,
}
pub(super) async fn review(
    State(s): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<Review>,
) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let lib = Library::new(s.db(), s.now());
        if b.accept {
            lib.accept_review(
                &id,
                &claim_catalog(s)?,
                b.target.as_deref(),
                b.kind,
                b.text.as_deref(),
                b.tie,
            )?;
        } else {
            lib.reject(&id)?;
        }
        Ok(updated(s))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChangeTie {
    // Require an explicit null to remove a tie.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    tie: Option<ClaimTie>,
}

pub(super) async fn tie(
    State(s): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<ChangeTie>,
) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        Library::new(s.db(), s.now()).set_tie(&id, &claim_catalog(s)?, b.tie)?;
        Ok(updated(s))
    })
    .await
}

fn matches(
    row: &Statement,
    w: &World,
    sit: &situations::Situation,
    c: &situations::Drafted,
) -> bool {
    let subject = c.subject(&sit.subject);
    row.state == Standing::InUse
        && match &row.compiled {
            Some(Compiled::Claim(_)) => match &row.tie {
                Some(ClaimTie::Kind(id)) => w.entities.get(subject).is_some_and(|e| e.kind == *id),
                Some(ClaimTie::Trigger(id)) => sit.trigger == *id,
                Some(ClaimTie::Person(id)) => subject == id && is_person(w, id),
                Some(ClaimTie::Question(id)) => c.opens.iter().any(|q| q.template == *id),
                None => row.legacy_claim(),
            },
            Some(Compiled::Move(m)) => c.choice == m.choice,
            Some(Compiled::Cue(t)) => t.trigger == sit.trigger,
            Some(Compiled::Measure(q)) => c.forecast().any(|id| *id == q.question),
            None => false,
        }
}
pub(super) fn applicable(s: &Shared, w: &World, sit: &situations::Situation) -> Result<Vec<Value>> {
    let mut rows = Library::new(s.db(), s.now())
        .with_catalog(&catalog(s)?)
        .statements()?;
    // Stable ties keep library order. Each choice gets the same relative ranking.
    rows.sort_by_key(|r| r.harmed as i64 - r.helped as i64);
    Ok(rows
        .iter()
        .filter_map(|r| {
            let choices = sit
                .choices
                .iter()
                .filter(|c| matches(r, w, sit, c))
                .map(|c| &c.choice)
                .collect::<Vec<_>>();
            (!choices.is_empty()).then(|| json!({
                "id":r.id,"name":r.name,"text":r.text,"legacy":r.legacy_claim(),
                "title":match &r.compiled {
                    Some(Compiled::Move(c)) if c.opens.is_empty() => "Choice · Not forecast".to_owned(),
                    Some(Compiled::Move(_)) => "Choice".to_owned(),
                    Some(Compiled::Cue(_)) => "Trigger".to_owned(),
                    Some(Compiled::Measure(_)) => "Question".to_owned(),
                    _ => title(r),
                },
                "choices":choices
            }))
        })
        .collect())
}

#[derive(Deserialize)]
pub(super) struct Take {
    choice: String,
    methods: BTreeSet<String>,
    /// The optional stop line (#255), as the situations route reads it.
    #[serde(default)]
    stop: Option<crate::situations::StopBody>,
}
/// Only count guidance the user actually applied, and only against the chosen
/// forecasts. Neither a measure nor a claim tied to a question can earn
/// credit from a different question.
pub(super) async fn take(
    State(s): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<Take>,
) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let w = world(s)?;
        let a = advisor(s, &w)?;
        let sit = a.situation(&id)?;
        let choice = sit.choices.iter().find(|c| c.choice.as_str() == b.choice).context("Unknown choice")?;
        let now = s.now();
        let cat = catalog(s)?;
        let lib = Library::new(s.db(), now).with_catalog(&cat);
        let rows = lib.statements()?.into_iter().filter(|r| b.methods.contains(&r.id) && matches(r, &w, &sit, choice)).collect::<Vec<_>>();
        ensure!(rows.len() == b.methods.len(), "This guidance no longer applies");
        let stop = b.stop.as_ref().map(|s| s.read(now)).transpose()?;
        let taken = a.take_with(&id, &b.choice, stop.as_ref(), now)?;
        if !rows.is_empty() {
            lib.took(rows.iter().map(|r| r.id.clone()).collect(), &id)?;
        }
        let ledger = Ledger::read(s.db(), now)?;
        for f in ledger.forecasts().iter().filter(|f| taken.committed.contains(&f.id)) {
            for r in &rows {
                if matches!(&r.compiled,Some(Compiled::Measure(q)) if q.question!=f.question.template)
                    || matches!(&r.tie, Some(ClaimTie::Question(id)) if *id != f.question.template) {
                    continue;
                }
                lib.used(&r.id, &f.id)?;
            }
        }
        Ok(updated(s))
    })
    .await
}
