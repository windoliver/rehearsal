//! Package 4.5. Page reads use the same advisor, delivery board and fidelity
//! decision as the commands. Only the fields used by these screens leave here.
pub(crate) mod attention;
pub(crate) mod citation;
mod coming;
pub(crate) mod doing;
pub(crate) mod facts;
pub(crate) mod feedback;
pub(crate) mod guidance;
mod guides;
mod handed;
pub(crate) mod knows;
mod listed;
mod methods;
mod missing;
mod personal;
pub(crate) mod runs;

use crate::{Route, RouteModule, Shared, views::format, wire};
use advisor::{
    delivery::Delivery,
    rehearse::{Wire, is_person},
    runs::Runner,
    situations::{self, Advisor},
    triggers,
};
use anyhow::{Context, Result, anyhow, ensure};
use axum::{
    Json,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use intake::insights::Topic;
use kernel::{
    engine::World,
    nouns::{Change, EntityId, Time},
};
use learn::fidelity::Fidelity;
use scoring::ledger::Ledger;
use serde_json::{Value, json};

pub fn routes<V: Wire + 'static>() -> RouteModule {
    routes_with::<V, crate::remember::NoModel>()
}

/// What a decision is missing, for the terminal and your agent, and what was handed in
/// for an entry of it (issue #300).
pub use handed::routes as missing_routes;

/// A connected model registers intake::methods::recall_prompt in its gateway.
pub fn routes_with<V: Wire + 'static, D: crate::remember::Door>() -> RouteModule {
    RouteModule {
        name: "decision",
        routes: vec![
            Route::get("/view/today", today::<V>),
            Route::get("/view/sources/record/{id}", citation::record),
            Route::get("/view/compare/{id}", compare::<V>),
            Route::get("/view/runs/{id}/{seed}", runs::read::<V>),
            Route::post("/runs/{id}/{seed}/fork", runs::fork::<V>),
            Route::get("/view/rehearse/{person}", runs::begin::<V>),
            Route::get("/view/rehearse/{person}/{id}", runs::saved::<V>),
            Route::get("/methods", methods::list),
            Route::post("/methods", methods::draft::<D>),
            Route::post("/methods/pack", methods::pack),
            Route::post("/methods/more", methods::more),
            Route::post("/methods/remove", methods::remove),
            Route::post("/methods/accept", methods::accept),
            Route::post("/methods/{id}", methods::review),
            Route::post("/methods/{id}/tie", methods::tie),
            Route::get("/guidance", guidance::door),
            Route::post("/guidance", guidance::ask),
            Route::post("/guidance/settle", guidance::settle),
            Route::post("/decision/review/{id}", review),
            Route::post("/decision/priority", personal::priority),
            Route::post("/decision/seen", attention::mark),
            Route::post("/decision/{id}/take", methods::take),
            Route::post("/decision/{id}/missing/{entry}", missing::mark),
        ],
    }
}

async fn read(
    shared: Shared,
    f: impl FnOnce(&Shared) -> Result<Value> + Send + 'static,
) -> Response {
    let result = tokio::task::spawn_blocking(move || f(&shared)).await;
    let mut response = match result {
        Ok(Ok(body)) => Json(body).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":e.to_string()})),
        )
            .into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

fn world(s: &Shared) -> Result<World> {
    wire::world(s.db()).map_err(|e| anyhow!(e))
}
fn advisor<'a>(s: &'a Shared, w: &'a World) -> Result<Advisor<'a>> {
    let packs = wire::packs(s.root()).map_err(|e| anyhow!(e))?;
    Ok(Advisor::new(s.db(), w, triggers::load(&packs).0)?)
}

fn settings(s: &Shared) -> Vec<crate::views::SettingLine> {
    std::fs::read_to_string(s.root().join(crate::folder::SETTINGS_FILE))
        .map(|text| {
            crate::views::setting_lines(&text, |k| {
                ["advisor.", "endpoints.", "budget.", "notifications."]
                    .iter()
                    .any(|prefix| k.starts_with(prefix))
            })
        })
        .unwrap_or_default()
}

fn reviewed_names(db: &store::Db) -> Result<std::collections::BTreeMap<String, String>> {
    // Transcript identities are deliberately opaque and local to a document.
    // Reuse the reviewed card name when available, including after a rename.
    Ok(db.read_sql(|c| {
        if !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='intake_versions')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(Default::default());
        }
        c.prepare(
            "SELECT e.id,json_extract(v.body,'$.name') FROM entities e JOIN intake_versions v
            ON v.seq=(SELECT max(seq) FROM intake_versions WHERE object='entity:'||e.id)
            WHERE e.erased=0 AND e.id IS NOT NULL AND json_extract(v.body,'$.name') IS NOT NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
    })?)
}

// Offer the pack's own moves as editable examples. Send the wording once
// per kind, even when many people or accounts share it. No simulation runs
// until the user submits the form.
fn starters(db: &store::Db, w: &World, a: &Advisor<'_>, now: Time) -> Result<Value> {
    let names = reviewed_names(db)?;
    let mut kinds = serde_json::Map::new();
    let mut questions = serde_json::Map::new();
    let mut subjects = serde_json::Map::new();
    for (id, entity) in &w.entities {
        let kind = &entity.kind;
        subjects.insert(
            id.as_str().into(),
            json!({"kind":kind, "name":names.get(id.as_str()).or_else(||entity.keys.get("name"))}),
        );
        kinds.entry(kind.as_str()).or_insert_with(|| {
            let listed: Vec<_> = a
                .templates()
                .iter()
                .filter(|t| t.about == *kind && t.raises == triggers::Raises::Situation)
                .flat_map(|t| &t.opens.choices)
                .collect();
            let choices: Vec<_> = w.schema.choices.values()
                .filter(|c| c.for_kind == *kind && (listed.is_empty() || listed.contains(&&c.choice)))
                .collect();
            // Show a prompt only if the pack can measure the same outcome
            // for all options. This reads template metadata once per kind.
            if choices.len() >= 2 && let Some(q) = choices[0].opens.iter()
                .filter(|qid| choices.iter().all(|c| c.opens.contains(qid)))
                .filter_map(|qid| w.schema.questions.get(qid))
                .find(|q| !q.text.trim().is_empty()
                    && matches!(&q.answer, kernel::questions::AnswerShape::Outcomes(names) if !names.is_empty())
                    && q.fill(id.clone(), now, vec![]).predicate_observer().is_some()) {
                questions.insert(kind.as_str().into(), json!(q.text));
            }
            let moves: Vec<_> = choices.iter()
                .filter(|c| c.change != Change::Nothing)
                .map(|c| c.about.trim())
                .filter(|text| !text.is_empty())
                .take(3)
                .collect();
            json!(moves)
        });
    }
    Ok(json!({"subjects":subjects, "examples":kinds, "questions":questions}))
}

async fn today<V: Wire>(State(s): State<Shared>, uri: axum::http::Uri) -> Response {
    let agent = crate::rehearse::door_of(&uri) == crate::rehearse::Door::Terminal;
    // The decision the agent has just put in words, which may go back to it.
    let described = uri.query().and_then(|q| {
        q.split('&').find_map(|kv| kv.strip_prefix("described=")).map(str::to_owned)
    });
    read(s, move |s| {
        let db = s.db();
        let now = s.now();
        let w = world(s)?;
        let a = advisor(s, &w)?;
        let mut board = Delivery::new(db, &w, crate::delivery::config(&s.settings()))?.board(now)?;
        let all = a.situations()?;
        let held = if agent { Some(listed::Held::read(s, &w)?) } else { None };
        let mut withheld = 0;
        let mut cards = vec![];
        let memory = memory::Memory::open(db)?;
        let mut health = vec![];
        let fidelity = Fidelity::open(db)?;
        let voice = V::voice(db);
        let setup = voice.as_ref().and_then(|v| v.setup());
        if let Some(setup) = setup {
            fidelity.observe(&setup, now)?;
        }
        for status in fidelity.people()? {
            if status.replies == 0 || !w.entities.contains_key(&status.person) {
                continue;
            }
            let gate = fidelity.decide(&status.person, None, now)?;
            health.push(json!({"name":status.person,"replies":gate.status.replies,"why":gate.why()}));
        }
        // The futures a trigger is an early sign of (issue 258), read once a card was
        // raised by a trigger: a decision you described is a sign of none.
        let mut futures = None;
        // The message a card or a check-in is about: its words, and where they came from.
        // A situation can surface before the memory job has stored its episode.
        // Use only visible observed text for that fallback, never a method document.
        let mut observed = None;
        let mut evidence = |id: &kernel::nouns::EventId| -> Result<(Option<String>, Option<Value>)> {
            if let Some(line) = memory.record_text(id)? {
                let source = citation::remembered(&line);
                return Ok((Some(citation::quoted(line.text)), Some(source)));
            }
            if observed.is_none() {
                observed = Some(triggers::observed(db, now)?.0);
            }
            let record = citation::raised_by(observed.as_deref().unwrap_or_default(), id);
            let quote = record.and_then(|e| {
                let other = || ["sentence", "title"].iter().find_map(|field| e.fields.get(*field)?.as_text());
                sources::files::words_of(e).or_else(|| other().map(str::to_owned))
            });
            Ok((quote.map(citation::quoted), record.map(citation::observed)))
        };
        for sit in all.iter().filter(|s| s.state.pending()) {
            if sit.deadline < now || sit.state == situations::State::Dismissed {
                continue;
            }
            let (quote, citation) = if sit.trigger == triggers::DESCRIBED {
                (Some(sit.text.clone()), None)
            } else if let Some(id) = &sit.raised_by {
                evidence(id)?
            } else {
                (None, None)
            };
            let mut verdict = sit.verdict.clone();
            let mut closed = None;
            if let Some(job) = &sit.job {
                let plan = Runner::new(db, &w)?.plan(job)?;
                let found = runs::closed::<V>(s, &plan, job)?;
                // The stored verdict has the identifier of a person who holds it back. The
                // agent's list of decisions keeps it.
                let why = if agent {
                    closed = found.as_ref().map(|(who, _)| who.clone());
                    found.map(runs::by_identifier)
                } else {
                    let found = match found {
                        None if matches!(verdict, Some(situations::Verdict::NoPick { .. })) => a.closed(&plan, now)?,
                        found => found,
                    };
                    found.map(|found| runs::by_name(s, &w, found)).transpose()?
                };
                if let Some(why) = why {
                    verdict = Some(situations::Verdict::NoPick { why });
                }
            }
            if held.as_ref().is_some_and(|h| h.situation(sit, closed.as_ref())) {
                if sit.trigger != triggers::DESCRIBED || described.as_ref() != Some(&sit.id) {
                    withheld += 1;
                    continue;
                }
                verdict = None;
            }
            let signs = if sit.trigger == triggers::DESCRIBED {
                Vec::new()
            } else {
                if futures.is_none() {
                    futures = Some(crate::futures::named(s)?.0);
                }
                crate::futures::signs(futures.as_deref().unwrap_or_default(), &w, sit)
            };
            cards.push(json!({"id":sit.id,"text":sit.text,"subject":sit.subject,
                "canRehearse":is_person(&w,&sit.subject),
                "deadline":sit.deadline,"trigger":sit.trigger,"quote":quote,"citation":citation,"record":sit.raised_by,
                "choices":sit.choices,"verdict":verdict,"note":sit.note,"asked":sit.asked,
                "signs":signs}));
        }
        // Who is away in the next days, and what else comes in them.
        let people: std::collections::BTreeSet<_> = w.entities.keys().filter(|id| is_person(&w, id)).collect();
        let mut away = facts::told(s, &w, &people)?.near();
        let mut coming = coming::list(s, &w, &away, board.review_at)?;
        if let Some(held) = held {
            let (fired, listed) = (board.check_ins.len(), coming.len());
            board.check_ins.retain(|c| !held.check_in(c, &all));
            coming.retain(|c| !held.coming(c));
            return Ok(json!({"cards":cards,"coming":coming,
                "withheld":{"situations":withheld,"check_ins":fired-board.check_ins.len(),"coming":listed-coming.len()},
                "address":format!("http://127.0.0.1:{}/today",s.info().port),"board":board}));
        }
        let read = intake::Intake::stored(db, w.schema.clone(), now)?;
        let mut doing: Vec<_> = doing::of(s, &w, &read, &people)?.into_iter().collect();
        doing.sort_by_key(|(_, items)| std::cmp::Reverse(items.iter().map(|i| i.at).max()));
        // What somebody is after says more than the points of their report.
        let known = knows::read(&read, now)?;
        let mut doing: Vec<_> = doing.iter()
            .map(|(who, items)| knows::with_focus(json!({"entity":who,"items":items}), &known, who.as_str())).collect();
        let listed: Vec<_> = doing.iter().filter_map(|d| d["entity"].as_str().map(str::to_owned)).collect();
        doing.extend(known.iter().filter(|k| k.topic == Topic::Focus && !listed.contains(&k.about))
            .map(|k| json!({"entity":k.about,"items":[],"focus":k})));
        // A card says it of the person it is about.
        let shown = |sit: &&situations::Situation| cards.iter().any(|c| c["id"] == sit.id.as_str());
        let subjects: std::collections::BTreeSet<_> = all.iter().filter(shown).map(|sit| &sit.subject).collect();
        away.retain(|id, _| subjects.contains(id));
        // The app's own sync brings in nothing new from a source that an agent reads for it.
        let handed = crate::views::sources::handed_in(db).map_err(|e| anyhow!(e))?;
        let handed: Vec<_> = handed
            .iter()
            .filter_map(|(id, last)| last.map(|t| json!({"name": id, "read": format::ago(t, now)})))
            .collect();
        let mut raised = std::collections::BTreeMap::new();
        for c in &board.check_ins {
            if let Some(id) = &c.raised_by {
                let (quote, citation) = evidence(id)?;
                raised.insert(c.id.as_str(), json!({"quote":quote,"citation":citation}));
            }
        }
        let titles = all.iter().map(|s| (s.id.as_str(), s.text.as_str())).collect::<std::collections::BTreeMap<_, _>>();
        let ledger = Ledger::read(db, now)?;
        let summary = ledger.summary(now, 30);
        let worded = |q: &kernel::questions::Question| {
            w.schema.questions.get(&q.template).map(|t| t.text.clone()).filter(|t| !t.is_empty())
                .unwrap_or_else(|| q.template.to_string())
        };
        let corrected = feedback::week(db, &ledger, now, &reviewed_names(db)?, &worded)?;
        let items = commitments::Commitments::open(db)?.lists(&wire::yours(&s.settings()), now)?;
        let has_records = w.entities.is_empty() && db.read_sql(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM observed o WHERE o.erased=0 AND o.deleted=0
                 AND o.recorded_at<=?1 AND o.type IN ('message','event','document')
                 AND NOT EXISTS(SELECT 1 FROM observed v WHERE v.supersedes=o.id AND v.recorded_at<=?1))",
                [now.0], |row| row.get::<_, bool>(0),
            )
        })?;
        Ok(json!({"settings":settings(s),"personal":personal::profile(db,now,&all)?,"updates":attention::list(db,now,None,&all)?,"hasRecords":has_records,"cards":cards,"away":away,"doing":doing,"coming":coming,"board":board,"raised":raised,"titles":titles,"starters":starters(db,&w,&a,now)?,
            "people":w.entities.keys().collect::<Vec<_>>(),"triggers":a.triggers(now)?,
            "items":items,"corrected":corrected,"scored":summary.scored,"score":summary.score,
            "baseline":summary.best_baseline,"calibration":summary.calibration_error,"health":health,
            "pendingRecords":s.handoffs().pending(),
            "unconfirmedPeople":crate::intake_routes::unconfirmed_people(s, Some(&w.schema))?,
            "handed":handed,
            "sync":crate::simulate::last_sync(db).map_err(|e|anyhow!(e))?.map(|t|format::ago(t,now))}))
    })
    .await
}

async fn compare<V: Wire>(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    read(s, move |s| {
        // A review you finished since may start the comparison again (#300).
        handed::moved_on(s);
        let w = world(s)?;
        let now = s.now();
        let a = advisor(s, &w)?;
        let card = a.card(&id, now)?;
        let sit = &card.situation;
        let checks_back = match sit.taken {
            Some(_) => checks_back(s.db(), &sit.committed)?,
            None => None,
        };
        // The stop line kept with the choice taken (#255).
        let stop = match sit.taken {
            Some(_) => a.decisions()?.into_iter().find(|d| d.situation == sit.id).and_then(|d| d.stop),
            None => None,
        };
        let mut data = json!({"id":id,"settings":settings(s),"text":sit.text,"subject":sit.subject,
            "canRehearse":is_person(&w,&sit.subject),
            // A person and a team can stand in one ask. Only a person can be rehearsed with.
            "rehearsable":sit.choices.iter().filter(|c| is_person(&w,c.subject(&sit.subject)))
                .map(|c| &c.choice).collect::<Vec<_>>(),
            // What the screen confirms after a choice is taken (#268): the forecasts
            // recorded, when the app checks back, until when Undo is offered, and the
            // stop line kept with it (#255).
            "taken":sit.taken.as_ref().map(|t| json!({"choice":t.choice,"by":t.by,
                "forecasts":sit.committed.len(),"checksBack":checks_back,
                "undoUntil":situations::undo_until(sit).filter(|until| now <= *until),
                "stop":stop})),
            "choices":sit.choices,"open":sit.state.pending() && now<=sit.deadline,
            // Your options that could not be played, and your question (issue #266).
            "unplayed":sit.unplayed,"predict":sit.predict,
            "record":card.record,"note":sit.note});
        // Why you see this: who raised it, when and in which words.
        let raised = citation::Asked::of(s.db(), sit, now)?;
        data["raised"] = json!({"by":if sit.trigger==triggers::DESCRIBED {"you"} else {"record"},
            "at":sit.raised_at,"quote":Some(raised.theirs).filter(|words| !words.is_empty())});
        // The days that those whom it asks, or whom it is about, are away.
        let asked: std::collections::BTreeSet<_> = sit.choices.iter()
            .map(|c| c.subject(&sit.subject)).filter(|id| is_person(&w, id)).collect();
        let about = is_person(&w, &sit.subject).then_some(&sit.subject);
        let told = facts::told(s, &w, &asked.iter().copied().chain(about).collect())?;
        // What you are answering, in their words, and when you meet.
        if is_person(&w, &sit.subject) {
            data["person"] = json!(situations::display_name(s.db(), &w, &sit.subject)?);
            data["answers"] = json!(facts::answers(s, &w, sit)?);
            if let Some(meets) = facts::meets(s, &w, &sit.subject, facts::AHEAD, &told)? {
                data["meets"] = json!(meets);
            }
        }
        // One ask put to several: who they are, and what each works on.
        let read = intake::Intake::stored(s.db(), w.schema.clone(), now)?;
        let known = knows::read(&read, now)?;
        // What to keep in mind of them while you answer.
        if about.is_some() {
            let mind = knows::to_answer(&known, sit.subject.as_str());
            if !mind.is_empty() {
                data["knows"] = json!(mind);
            }
        }
        let put_to: std::collections::BTreeSet<_> = sit.choices.iter()
            .filter_map(|c| c.candidate.as_ref()).map(|c| &c.subject).collect();
        if put_to.len() > 1 {
            let mut doing = doing::of(s, &w, &read, &put_to)?;
            let mut compared = vec![];
            for c in sit.choices.iter().filter_map(|c| c.candidate.as_ref()) {
                compared.push(knows::with_focus(json!({"entity":c.subject,
                    "name":situations::display_name(s.db(), &w, &c.subject)?,
                    "doing":doing.remove(&c.subject).unwrap_or_default()}), &known, c.subject.as_str()));
            }
            data["compared"] = json!(compared);
        }
        // The guidance you accepted that applies, and where it disagrees (issue 337).
        let words = citation::Asked::of(s.db(), sit, now)?;
        let guidance = guidance::look(s, &w, guidance::About::Decision(sit, None))?
            .for_each(sit, &words, guidance::MOST_TICKED);
        data["methods"] = json!(guidance.followed().collect::<Vec<_>>());
        if !guidance.conflicts.is_empty() {
            data["conflicts"] = json!(guidance.conflicts);
        }
        if guidance.more > 0 {
            data["moreMethods"] = json!(guidance.more);
        }
        // Whom a choice asks may be away, also on a day that your words name for it. No
        // estimate allows for that.
        let away = told.beside(&w, s, sit, &asked)?;
        if !away.is_empty() {
            data["away"] = json!(away);
        }
        if let Some(job) = &sit.job {
            let runner = Runner::new(s.db(), &w)?;
            let plan = runner.plan(job)?;
            let shown = runner.shown(job, now)?;
            data["job"] = json!(job);
            data["progress"] = json!({"state":shown.state,"partial":shown.partial,"runs":shown.runs,"budget":shown.needs_budget});
            if is_person(&w, &sit.subject) {
                data["weakest"] = runs::weakest::<V>(s, &plan, job, &w)?;
            } else {
                data["subjectName"] = json!(situations::display_name(s.db(), &w, &sit.subject)?);
            }
            // #257: with your own guesses on, a yes or no goal is asked about first, and
            // nothing that carries a share is sent until you answer or skip.
            let saved = situations::guess::of(s.db(), &id)?;
            let ask = if crate::guesses::waits(s, sit)? {
                crate::guesses::asked(&w, &shown)
            } else {
                None
            };
            if let Some(why) = sit.cannot_choose() {
                data["withheld"] = json!(why);
                data["cannotChoose"] = json!(true);
            } else if let Some(found) = runs::closed::<V>(s, &plan, job)?.or(card.closed) {
                data["withheld"] = json!(runs::by_name(s, &w, found)?);
            } else if let Some(ask) = ask {
                data["guess"] = ask;
            } else {
                data["verdict"] = json!(sit.verdict);
                data["gaps"] = json!(card.gaps);
                data["sensitivity"] = json!(card.sensitivity);
                // What the decision is missing (#299), once the run set is done.
                data["missing"] = json!(missing::shown(s, &w, sit, job, &plan, &shown)?);
                data["participants"] = json!(runs::participants(s, &w, &plan)?);
                let questions = shown.choices.iter().flat_map(|c| &c.questions)
                    .filter_map(|q| w.schema.questions.get(&q.template))
                    .filter(|q| !q.text.is_empty())
                    .map(|q| (q.question.as_str(), &q.text))
                    .collect::<std::collections::BTreeMap<_, _>>();
                // Offer only named, readable outcomes that every choice opens.
                // Keep multi-objective comparisons intact.
                if plan.weights().len() == 1 && sit.weights.len() <= 1 {
                    let mut goals = vec![];
                    for q in plan.questions.first().into_iter().flatten() {
                        let kernel::questions::AnswerShape::Outcomes(names) = &q.answer else { continue };
                        if sit.choices.iter().filter(|c| !c.opens.is_empty()).all(|c| c.forecast().any(|id| id == &q.template))
                            && plan.questions.iter().all(|qs| qs.iter().any(|other| other.template == q.template))
                        {
                            for name in names {
                                goals.push(json!({"question":q.template,"outcome":name}));
                            }
                        }
                    }
                    data["goals"] = json!(goals);
                }
                // Use the saved setup even if a card or pack has since changed.
                // Withheld runs must not reveal their inputs.
                data["basis"] = json!({
                    "classes": plan.behaviours().map(|b| &b.class).collect::<Vec<_>>(),
                    "measure": shown.sensitivity.weakest.as_ref().map(|w| w.name()),
                    "timing": plan.timing,
                    "sharedReply": plan.frame.setup.behaviours.iter()
                        .any(|b| b.behaviour.as_str() == "people/reply_assumed-v1"),
                });
                data["questionText"] = json!(questions);
                if let Some(g) = saved.filter(|g| g.answer.chance().is_some()) {
                    data["guessed"] = json!({"answer":g.answer,"words":g.answer.words(),
                        "chance":g.answer.chance(),"question":g.question,"outcome":g.outcome});
                }
                if shown.choices.iter().any(|c| c.done > 0) {
                    situations::guess::mark_shown(s.db(), &id, now)?;
                }
                data["shown"] = json!(shown);
            }
        }
        Ok(data)
    })
    .await
}

/// When the app checks back on a choice taken: the after-choice check-in comes once
/// every forecast it committed is due. None when it committed none.
fn checks_back(db: &store::Db, committed: &[kernel::nouns::ForecastId]) -> Result<Option<Time>> {
    if committed.is_empty() {
        return Ok(None);
    }
    let ids = serde_json::to_string(committed)?;
    let dues: Vec<String> = db
        .read_sql(|c| {
            c.prepare(
                "SELECT json_extract(question, '$.due') FROM forecasts
                 WHERE id IN (SELECT value FROM json_each(?1))",
            )?
            .query_map([ids], |r| r.get(0))?
            .collect()
        })
        .map_err(|e| anyhow!(e.0))?;
    let dues = dues.iter().map(|d| Time::parse(d).map_err(|e| anyhow!(e)));
    dues.collect::<Result<Vec<_>>>()
        .map(|d| d.into_iter().max())
}

#[derive(serde::Deserialize)]
struct ReviewAnswer {
    answer: String,
}

/// Delivery validates the question, due time, permitted answers and the
/// proposal gate. Approval also retires any pass on the old prompt set.
async fn review(
    State(s): State<Shared>,
    Path(id): Path<String>,
    Json(b): Json<ReviewAnswer>,
) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let w = world(s)?;
        let now = s.now();
        let mut prompts = forms::voice::prompts();
        prompts.push(advisor::rehearse::prompt());
        let base = learn::proposal::PromptSet {
            prompts: prompts
                .into_iter()
                .map(|p| (p.name, p.instructions))
                .collect(),
            fields: learn::proposal::CARD_FIELDS
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let delivery = Delivery::new(s.db(), &w, crate::delivery::config(&s.settings()))?
            .with_prompts(base.clone());
        ensure!(
            delivery.check_in(&id)?.review.is_some(),
            "This is not a weekly review"
        );
        delivery.answer(&id, &b.answer, now)?;
        if b.answer.trim() == "approve" {
            let f = Fidelity::open(s.db())?;
            if let Some(current) = f.current()? {
                let (_, set) = learn::Learn::open(s.db())?.prompt_set(&base, now)?;
                f.observe(
                    &learn::fidelity::Setup {
                        prompts: set.id(),
                        ..current.setup
                    },
                    now,
                )?;
            }
        }
        s.events().publish("settings", json!({"review":id}));
        Ok(json!({"ok":true}))
    })
    .await
}
