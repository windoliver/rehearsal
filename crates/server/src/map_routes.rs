//! Questions of the map over HTTP (issue 173). The first two read [`crate::map::ask`], so
//! the answers are one. `POST /map/{question}` is for the CLI and the agent tools, and
//! leaves out what is kept on this machine. `GET /view/map` is for the screen, which is on
//! this machine, and an answer's address opens it. So is
//! `GET /view/world/lead/{lead}/records`, the records behind a row of the Discover list
//! (issue 170), a page at a time, and `GET /view/world/topics`, the topics a search of the
//! map finds (issue 164). Both are under World's path, so the page's list of served views
//! names no screen that is not one.
use crate::intake_routes::{Routes, card};
use crate::map::ask::{self, Ask, Door, Question, SHAPES};
use crate::map::filter;
use crate::{Route, RouteModule, Shared};
use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::{Path, RawQuery, State},
    http::Uri,
};
use serde_json::{Value, json};

pub fn routes() -> RouteModule {
    let agent = Routes::default();
    let screen = agent.clone();
    let behind = agent.clone();
    let topics = agent.clone();
    RouteModule {
        name: "map",
        routes: vec![
            Route::post(
                "/map/{question}",
                move |State(s): State<Shared>,
                      Path(question): Path<String>,
                      Json(fields): Json<Value>| {
                    agent.run(s, move |s, i| {
                        let ask: Ask = serde_json::from_value(fields)?;
                        ask::answer(s, i, named(&question)?, &ask, Door::Agent)
                    })
                },
            ),
            Route::get("/view/map", move |State(s): State<Shared>, uri: Uri| {
                screen.run(s, move |s, i| {
                    let mut fields = filter::fields(uri.query())?;
                    let question = take(&mut fields, "ask").context("Say which question")?;
                    let ask = Ask::of(fields)?;
                    let answer = ask::answer(s, i, named(&question)?, &ask, Door::Screen)?;
                    Ok(json!({"status":"ready","data":answer}))
                })
            }),
            Route::get(
                "/view/world/lead/{lead}/records",
                move |State(s): State<Shared>,
                      Path(lead): Path<String>,
                      RawQuery(query): RawQuery| {
                    behind.run(s, move |s, i| {
                        let page = card::page(query.as_deref())?;
                        let records = i.records()?;
                        let model = crate::map::read(s, i, &records)?;
                        Ok(json!(model.behind(s, i, &lead, page)?))
                    })
                },
            ),
            Route::get(
                "/view/world/topics",
                move |State(s): State<Shared>, uri: Uri| {
                    topics.run(s, move |s, i| {
                        let words =
                            take(&mut filter::fields(uri.query())?, "words").unwrap_or_default();
                        ensure!(!words.trim().is_empty(), "Say what to look for");
                        let records = i.records()?;
                        let model = crate::map::read(s, i, &records)?;
                        Ok(json!({"status":"ready","data":model.topics(&words)}))
                    })
                },
            ),
        ],
    }
}

fn named(question: &str) -> Result<Question> {
    Question::named(question).with_context(|| {
        let names: Vec<&str> = SHAPES.iter().map(|s| s.name).collect();
        format!("Ask one of {}", names.join(", "))
    })
}

/// One field of an address, taken out of the rest.
fn take(fields: &mut Vec<(String, String)>, name: &str) -> Option<String> {
    let at = fields.iter().position(|(field, _)| field == name)?;
    Some(fields.remove(at).1)
}
