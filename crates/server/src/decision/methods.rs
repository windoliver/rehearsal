use super::*;
use intake::methods::{Catalog, Compiled, Library, Source, State as Standing, Statement};
use serde::Deserialize;
use std::collections::BTreeSet;

fn catalog(s: &Shared) -> Result<Catalog> {
    Catalog::installed(s.db(), wire::packs(s.root()).map_err(anyhow::Error::msg)?)
}

fn title(row: &Statement) -> String {
    match &row.compiled {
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
        let cat = catalog(s)?;
        let statements = Library::new(s.db(), s.now())
            .with_catalog(&cat)
            .statements()?
            .into_iter()
            .filter(|r| r.state != Standing::Rejected)
            .map(|r| {
                json!({"id":r.id,"name":r.name,"chapter":r.chapter,"section":r.section,"text":r.text,"kind":r.kind,
                "label":r.source_label(),"passage":r.passage,"state":r.state,"title":title(&r),
                "helped":r.helped,"harmed":r.harmed})
            })
            .collect::<Vec<_>>();
        let lessons = learn::Learn::open(s.db())?
            .lessons()?
            .into_iter()
            .map(|l| {
                json!({
                    "text":l.text,"origin":l.origin.name(),"helped":l.helped,"harmed":l.harmed,"retired":l.retired
                })
            })
            .collect::<Vec<_>>();
        Ok(json!({"statements":statements,"lessons":lessons,"kinds":cat.kinds,"templates":{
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
                &catalog(s)?,
                b.target.as_deref(),
                b.kind,
                b.text.as_deref(),
            )?;
        } else {
            lib.reject(&id)?;
        }
        Ok(updated(s))
    })
    .await
}

fn matches(row: &Statement, sit: &situations::Situation, c: &situations::Drafted) -> bool {
    row.state == Standing::InUse
        && match &row.compiled {
            Some(Compiled::Claim(_)) => true,
            Some(Compiled::Move(m)) => c.choice == m.choice,
            Some(Compiled::Cue(t)) => t.trigger == sit.trigger,
            Some(Compiled::Measure(q)) => c.forecast().any(|id| *id == q.question),
            None => false,
        }
}
pub(super) fn applicable(s: &Shared, sit: &situations::Situation) -> Result<Vec<Value>> {
    let rows = Library::new(s.db(), s.now())
        .with_catalog(&catalog(s)?)
        .statements()?;
    Ok(rows
        .iter()
        .filter(|r| r.state == Standing::InUse)
        .map(|r| {
            json!({
                "id":r.id,"name":r.name,"text":r.text,"title":match &r.compiled {
                    Some(Compiled::Move(c)) if c.opens.is_empty() => "Choice · Not forecast".to_owned(),
                    Some(Compiled::Move(_)) => "Choice".to_owned(),
                    Some(Compiled::Cue(_)) => "Trigger".to_owned(),
                    Some(Compiled::Measure(_)) => "Question".to_owned(),
                    _ => title(r),
                },
                "choices":sit.choices.iter().filter(|c|matches(r,sit,c)).map(|c|&c.choice).collect::<Vec<_>>()
            })
        })
        .collect())
}

#[derive(Deserialize)]
pub(super) struct Take {
    choice: String,
    methods: BTreeSet<String>,
}
/// Only count guidance the user actually applied, and only against the chosen
/// forecasts. A measure cannot earn credit from a different question.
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
        let rows = lib.statements()?.into_iter().filter(|r| b.methods.contains(&r.id) && matches(r, &sit, choice)).collect::<Vec<_>>();
        ensure!(rows.len() == b.methods.len(), "This guidance no longer applies");
        let taken = a.take(&id, &b.choice, now)?;
        let ledger = Ledger::read(s.db(), now)?;
        for f in ledger.forecasts().iter().filter(|f| taken.committed.contains(&f.id)) {
            for r in &rows {
                if matches!(&r.compiled,Some(Compiled::Measure(q)) if q.question!=f.question.template) {
                    continue;
                }
                lib.used(&r.id, &f.id)?;
            }
        }
        Ok(updated(s))
    })
    .await
}
