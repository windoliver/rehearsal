use super::guidance::{catalog, fits, title};
use super::*;
use axum::extract::Request;
use intake::methods::{
    Catalog, ClaimTie, Compiled, LIMIT, Library, Source, Stance, State as Standing, stance,
    too_large,
};
use serde::Deserialize;
use std::collections::BTreeSet;

/// The largest body a guide comes in. The page and the terminal send it as JSON, which
/// escapes its quotes and line ends.
const BODY: usize = 2 * LIMIT;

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

/// The topics two points can disagree on, for the review.
fn topics() -> Value {
    json!(
        stance::TOPICS
            .iter()
            .map(|t| json!({"id": t.id, "about": t.about,
                "ways": t.ways.iter().map(|w| json!({"id": w.id, "about": w.about})).collect::<Vec<_>>()}))
            .collect::<Vec<_>>()
    )
}

pub(super) async fn list(State(s): State<Shared>) -> Response {
    read(s, |s| {
        let cat = claim_catalog(s)?;
        let shelf = Library::new(s.db(), s.now()).with_catalog(&cat).shelf()?;
        let rows = shelf.statements;
        let used = guides::used(s, &rows)?;
        let statements = rows
            .iter()
            .filter(|r| r.state != Standing::Rejected)
            .map(|r| {
                json!({"id":r.id,"name":r.name,"chapter":r.chapter,"section":r.section,"text":r.text,"kind":r.kind,
                "label":r.source_label(),"passage":r.passage,"state":r.state,"title":title(r),
                "tie":r.tie,"target":guides::target(r),"legacy":r.legacy_claim(),
                "stance":r.stance,"sources":r.sources,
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
        Ok(json!({"statements":statements,"guides":guides::guides(&rows, &used),"left":shelf.left,"added":shelf.added,"topics":topics(),"lessons":lessons,"kinds":cat.kinds,"people":cat.people,"templates":{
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

/// `POST /methods`: a guide as saved, up to [`LIMIT`]. A larger one is refused with the
/// reason and the limit.
pub(super) async fn draft<D: crate::remember::Door>(
    State(s): State<Shared>,
    request: Request,
) -> Response {
    let Ok(body) = axum::body::to_bytes(request.into_body(), BODY).await else {
        let why = json!({"error": too_large()});
        return (StatusCode::PAYLOAD_TOO_LARGE, Json(why)).into_response();
    };
    read(s, move |s| {
        let Draft { source, points } = serde_json::from_slice(&body)?;
        drop(body);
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
        Ok(drafted(s, &rows))
    })
    .await
}

/// The point to review first, after some were drafted.
fn drafted(s: &Shared, rows: &[intake::methods::Statement]) -> Value {
    let mut reply = updated(s);
    let first = rows.iter().find(|r| r.state == Standing::Draft);
    reply["first"] = json!(first.or(rows.first()).map(|r| &r.id));
    reply
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct More {
    name: String,
}

/// `POST /methods/more`: the points of a guide that the caps left out.
pub(super) async fn more(State(s): State<Shared>, Json(b): Json<More>) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let had: BTreeSet<String> = Library::new(s.db(), s.now())
            .statements()?
            .into_iter()
            .map(|r| r.id)
            .collect();
        let mut rows = Library::new(s.db(), s.now()).draft_more(&b.name)?;
        rows.retain(|r| !had.contains(&r.id));
        Ok(drafted(s, &rows))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Remove {
    name: String,
}

/// `POST /methods/remove`: a guide you no longer want, with all its points.
pub(super) async fn remove(State(s): State<Shared>, Json(b): Json<Remove>) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        Library::new(s.db(), s.now()).remove(&b.name)?;
        Ok(updated(s))
    })
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AcceptAll {
    /// The points you were shown.
    ids: Vec<String>,
    #[serde(default)]
    tie: Option<ClaimTie>,
}

/// `POST /methods/accept`: the points of a chapter together. All of them apply where the
/// tie says. With none they are kept as notes.
pub(super) async fn accept(State(s): State<Shared>, Json(b): Json<AcceptAll>) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let rows =
            Library::new(s.db(), s.now()).accept_all(&b.ids, &claim_catalog(s)?, b.tie.as_ref())?;
        let mut reply = updated(s);
        reply["accepted"] = json!(rows.len());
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
    /// What it speaks for or against. An explicit null says nothing. Left out, it stays as
    /// the drafter recorded it.
    #[serde(default, deserialize_with = "given")]
    stance: Option<Option<Stance>>,
}

/// A field that is there, whatever it holds.
fn given<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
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
            let changes = intake::methods::Review {
                kind: b.kind,
                text: b.text.as_deref(),
                tie: b.tie,
                stance: b.stance,
            };
            lib.accept_as(&id, &claim_catalog(s)?, b.target.as_deref(), changes)?;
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
        let rows = lib.statements()?.into_iter().filter(|r| b.methods.contains(&r.id) && fits(r, &w, &sit, choice)).collect::<Vec<_>>();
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
