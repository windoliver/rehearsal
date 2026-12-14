//! Questions of the map over HTTP (issue 173). Both routes read [`crate::map::ask`], so
//! the answers are one. `POST /map/{question}` is for the CLI and the agent tools, and
//! leaves out what is kept on this machine. `GET /view/map` is for the screen, which is on
//! this machine, and an answer's address opens it.
use crate::intake_routes::Routes;
use crate::map::ask::{self, Ask, Door, Question, SHAPES};
use crate::{Route, RouteModule, Shared};
use anyhow::{Context, Result};
use axum::{
    Json,
    extract::{Path, State},
    http::Uri,
};
use serde_json::{Value, json};

pub fn routes() -> RouteModule {
    let agent = Routes::default();
    let screen = agent.clone();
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
                    let page = reqwest::Url::parse("http://127.0.0.1")?.join(&uri.to_string())?;
                    let mut fields: Vec<(String, String)> =
                        page.query_pairs().into_owned().collect();
                    let at = fields.iter().position(|(name, _)| name == "ask");
                    let (_, question) = fields.remove(at.context("Say which question")?);
                    let ask = Ask::of(fields)?;
                    let answer = ask::answer(s, i, named(&question)?, &ask, Door::Screen)?;
                    Ok(json!({"status":"ready","data":answer}))
                })
            }),
        ],
    }
}

fn named(question: &str) -> Result<Question> {
    Question::named(question).with_context(|| {
        let names: Vec<&str> = SHAPES.iter().map(|s| s.name).collect();
        format!("Ask one of {}", names.join(", "))
    })
}
