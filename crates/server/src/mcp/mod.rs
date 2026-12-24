//! §11. MCP is an allow-list over authenticated server routes. Never accept
//! a caller-selected path, terminal/page flag, tool definition or cached payload.
mod tools;
use crate::{Route, RouteModule, Shared, folder};
use advisor::{rehearse::Wire, runs::Runner};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use reqwest::blocking::Client;
use serde_json::{Value, json};
use std::{cell::Cell, io, path::PathBuf, time::Duration};

pub fn routes<V: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "mcp",
        routes: vec![
            Route::get("/mcp/jobs/{job}", job::<V>),
            Route::get("/mcp/jobs/{job}/{situation}/{seed}", one::<V>),
            Route::post("/mcp/document", document),
        ],
    }
}
async fn job<V: Wire + 'static>(State(s): State<Shared>, Path(job): Path<String>) -> Response {
    gated::<V>(s, job, None).await
}
async fn one<V: Wire + 'static>(
    State(s): State<Shared>,
    Path((job, sit, seed)): Path<(String, String, u32)>,
) -> Response {
    gated::<V>(s, job, Some((sit, seed))).await
}
async fn gated<V: Wire + 'static>(s: Shared, job: String, run: Option<(String, u32)>) -> Response {
    // Never serialize Runner::shown directly. Completed jobs return an
    // immutable cache, while permission to read the result changes over time.
    let result = tokio::task::spawn_blocking(move || -> anyhow::Result<Value> {
        let world = crate::wire::world(s.db()).map_err(anyhow::Error::msg)?;
        let runner = Runner::new(s.db(), &world)?;
        let plan = runner.plan(&job)?;
        let shown = runner.shown(&job, s.now())?;
        let progress = json!({
            "job":job, "state":shown.state, "partial":shown.partial
        });
        let whole = run.is_none();
        let data = match run {
            Some((sit, seed)) => {
                crate::decision::runs::simulation::<V>(&s, &sit, seed, Some(&job))?
            }
            None => json!(shown),
        };
        if spoken_here(&s, &plan, &job)? {
            let link = format!(
                "http://127.0.0.1:{}/chat/{}",
                s.info().port,
                plan.ask.subject
            );
            return Ok(json!({"link":link}));
        }
        if let Some(why) = crate::decision::runs::withheld::<V>(&s, &world, &plan, &job)? {
            let mut withheld = progress;
            withheld["withheld"] = json!(why);
            return Ok(withheld);
        }
        // #257: the shares wait for your own guess, as on Compare.
        if whole && let Some(held) = crate::guesses::result(&s, &shown)? {
            return Ok(held);
        }
        Ok(data)
    })
    .await;
    match result {
        Ok(Ok(data)) => Json(data).into_response(),
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"No accessible run for this ID."})),
        )
            .into_response(),
    }
}

/// Whether this tool use only reads what Rehearsal keeps, by the name Claude Code calls the
/// tool: one of the session the page runs, or of the Rehearsal plugin. The page's session
/// uses it without asking you (issue 331).
pub(crate) fn only_reads(called: &str, input: &Value) -> bool {
    ["mcp__rehearsal__", "mcp__plugin_rehearsal_rehearsal__"]
        .iter()
        .find_map(|own| called.strip_prefix(own))
        .is_some_and(|name| tools::only_reads(name, input))
}

/// Whether a comparison's result reaches the terminal and the agent only as a page's
/// link: what is known about a person may only reach a local model, and a person in its
/// runs speaks, or may speak, through one. The rounds' door asks the same.
pub(crate) fn spoken_here(
    s: &Shared,
    plan: &advisor::runs::Plan,
    job: &str,
) -> anyhow::Result<bool> {
    let voice = plan
        .behaviours()
        .any(|b| b.form == forms::voice::VOICE.form);
    Ok(crate::rehearse::local_only(s).unwrap_or(true)
        && (voice || !crate::decision::runs::speakers(s, job)?.is_empty()))
}

async fn document(State(s): State<Shared>, Json(q): Json<Value>) -> Response {
    let result = tokio::task::spawn_blocking(move || -> anyhow::Result<Value> {
        use kernel::{api::Source, nouns::SourceId};
        use sources::live::{Config, Http, Kind, Reader};
        let now = s.now();
        let (id, reader): (_, Box<dyn Source>) = match (q["link"].as_str(), q["text"].as_str()) {
            (Some(link), None) => {
                sources::live::link::public_url(link).map_err(anyhow::Error::msg)?;
                let config = Config {
                    kind: Kind::Link,
                    address: link.into(),
                    ..Default::default()
                };
                (
                    SourceId::new("links"),
                    Box::new(Reader::new(config, &Http, now)),
                )
            }
            (None, Some(text)) if !text.is_empty() => (
                SourceId::new("notes"),
                Box::new(sources::live::Note::new(text, now)),
            ),
            _ => anyhow::bail!("Supply one public link or one note."),
        };
        let book = privacy::Book::open(s.db())?;
        book.add_export(&id, now)?;
        // Keep one-off documents from advancing a live connector's cursor
        // when the user has already named it "notes" or "links".
        anyhow::ensure!(!crate::live::configured(s.root(), &id)?, "Source in use");
        let scope = book.get(&id)?.unwrap();
        scope
            .may_read(privacy::Route::Handoff)
            .map_err(anyhow::Error::msg)?;
        let report = ingest::job::sync(
            s.db(),
            vec![(id, reader)],
            crate::wire::hooks::<crate::wire::Played>(s.db()).as_ref(),
            now,
        )?;
        anyhow::ensure!(
            report.failed.is_empty(),
            "Could not read this document. Supply a public link to UTF-8 text."
        );
        s.events().publish("ingest", json!({}));
        Ok(json!(report))
    })
    .await;
    match result {
        Ok(Ok(data)) => Json(data).into_response(),
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"Cannot read the document. Check its scope, format and address."})),
        )
            .into_response(),
    }
}

/// What Claude hears when nobody answered a permission card.
const NO_ANSWER: &str = "No answer on Rehearsal's page within ten minutes, so this did not run. The person can ask for it again there.";

pub struct Door {
    root: PathBuf,
    http: Client,
    only: Option<String>,
    /// Whether the client said it can ask the person a question (MCP elicitation).
    can_ask: Cell<bool>,
    asked: Cell<u64>,
    /// Whether this door answers Claude Code's permission prompts through the page: only
    /// for the session the page runs (`crate::agent`), which sets
    /// `REHEARSAL_AGENT_APPROVALS`.
    approvals: bool,
}

/// Sends one request to the client, here an `elicitation/create`, and returns the
/// client's response to it. The person answers in the client's own prompt, so the answer
/// never passes through the agent's tool arguments.
pub type Ask<'a> = dyn FnMut(&Value) -> Result<Value, String> + 'a;
/// The tools of an import. A cursor or a watermark goes back to the app as it came.
const IMPORTS: [&str; 4] = ["get_scope", "ingest_records", "ingest_file", "sync"];

/// Every time in an answer, by this machine's clock. An agent gives the day it reads, and in
/// UTC the evening here can be the next one.
fn by_local_clock(v: &mut Value, zone: &jiff::tz::TimeZone) {
    match v {
        Value::String(s) if s.ends_with('Z') => {
            if let Ok(t) = s.parse::<jiff::Timestamp>() {
                *s = t
                    .to_zoned(zone.clone())
                    .strftime("%Y-%m-%dT%H:%M:%S%:z")
                    .to_string();
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|v| by_local_clock(v, zone)),
        Value::Object(all) => all.values_mut().for_each(|v| by_local_clock(v, zone)),
        _ => {}
    }
}
fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
impl Door {
    pub fn new(root: &std::path::Path, only: Option<String>) -> io::Result<Self> {
        let http = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(io::Error::other)?;
        Ok(Self {
            root: root.into(),
            http,
            only,
            can_ask: Cell::new(false),
            asked: Cell::new(0),
            approvals: false,
        })
    }
    /// Offer `approve`, which asks the page for a permission (`crate::agent`).
    pub fn with_approvals(mut self, on: bool) -> Self {
        self.approvals = on;
        self
    }
    /// One message from the client. `ask` reaches the client while a tool runs.
    pub fn request(&self, line: &[u8], ask: &mut Ask) -> Option<Value> {
        let Ok(q) = serde_json::from_slice::<Value>(line) else {
            return Some(error(&Value::Null, -32700, "Parse error"));
        };
        let id = &q["id"];
        if q["jsonrpc"] != "2.0" || !q["method"].is_string() {
            return Some(error(id, -32600, "Invalid request"));
        }
        q.get("id")?;
        let params = &q["params"];
        let result = match q["method"].as_str()? {
            "initialize" => {
                self.can_ask
                    .set(params["capabilities"]["elicitation"].is_object());
                json!({"protocolVersion":match params["protocolVersion"].as_str(){Some("2025-11-25")=>"2025-11-25",Some("2025-03-26")=>"2025-03-26",_=>"2025-06-18"},
                "capabilities":{"tools":{}},"serverInfo":{"name":"rehearsal","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => {
                let mut list = tools::list(self.only.is_some());
                if self.approvals {
                    list.push(json!({"name":"approve",
                        "description":"Rehearsal's page asks the person whether a tool may be used. Claude Code calls this for a permission; do not call it yourself.",
                        "inputSchema":{"type":"object","properties":{"tool_name":{"type":"string"},
                            "input":{"type":"object"},"tool_use_id":{"type":"string"}},"required":["tool_name"]}}));
                }
                json!({"tools":list})
            }
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match self.call(name, args, ask) {
                    // Claude Code takes a permission reply only as one text block, and
                    // reads `structuredContent` first when there is one.
                    Ok(value) if name == "approve" && self.approvals => {
                        json!({"content":[{"type":"text","text":value.to_string()}],"isError":false})
                    }
                    Ok(mut value) => {
                        if !IMPORTS.contains(&name) {
                            by_local_clock(&mut value, &jiff::tz::TimeZone::system());
                        }
                        // Only one projection. The local-only case must not
                        // include even a mode, draft, sample count or reason.
                        let (text, data) = if value["local_only"] == true
                            || value["link"].is_string()
                                && value.as_object().is_some_and(|o| o.len() == 1)
                        {
                            let link = value["link"].as_str().unwrap_or_default();
                            (link.to_string(), json!({"link":link}))
                        } else {
                            let data = if value.is_object() {
                                value
                            } else {
                                json!({"result":value})
                            };
                            (data.to_string(), data)
                        };
                        json!({"content":[{"type":"text","text":text}],"structuredContent":data,"isError":false})
                    }
                    Err(why) => json!({"content":[{"type":"text","text":why}],"isError":true}),
                }
            }
            _ => return Some(error(id, -32601, "Method not found")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
    fn send(
        &self,
        path: &str,
        body: Option<&Value>,
        bytes: Option<Vec<u8>>,
    ) -> Result<Value, String> {
        let file = folder::read_server_file(&self.root).ok_or("Server unavailable.")?;
        let url = format!("http://127.0.0.1:{}{path}", file.port);
        let req = if let Some(data) = bytes {
            self.http.post(url).body(data)
        } else if let Some(body) = body {
            self.http.post(url).json(body)
        } else {
            self.http.get(url)
        };
        let reply = req
            .bearer_auth(file.token)
            .send()
            .map_err(|_| "Cannot reach Rehearsal.")?;
        let ok = reply.status().is_success();
        let data: Value = reply
            .json()
            .map_err(|_| "Invalid response from Rehearsal.")?;
        if !ok {
            return Err(data["error"]
                .as_str()
                .unwrap_or("Rehearsal refused this operation.")
                .into());
        }
        Ok(data)
    }
    /// Claude Code's permission prompt, asked on the page: waits for the person's answer,
    /// up to ten minutes, and gives it in the shape `--permission-prompt-tool` reads. The
    /// tool's input goes back unchanged.
    fn approve(&self, a: &Value) -> Result<Value, String> {
        let tool = a["tool_name"].as_str().ok_or("Invalid tool arguments.")?;
        let input = a.get("input").cloned().unwrap_or_else(|| json!({}));
        let made = self.send(
            "/agent/approvals",
            Some(&json!({"tool_name": tool, "input": input})),
            None,
        )?;
        let id = made["id"]
            .as_u64()
            .ok_or("Invalid response from Rehearsal.")?;
        let until = std::time::Instant::now() + Duration::from_secs(600);
        loop {
            let said = self.send(&format!("/agent/approvals/{id}"), None, None)?;
            if said["decided"] == true {
                // The answers to Claude's own questions go back in its input.
                let mut input = input;
                if let (Some(answers), Some(o)) = (said.get("answers"), input.as_object_mut()) {
                    o.insert("answers".into(), answers.clone());
                }
                return Ok(if said["allow"] == true {
                    json!({"behavior": "allow", "updatedInput": input})
                } else {
                    let why = match said["ran_out"] == true {
                        true => NO_ANSWER,
                        false => "The person declined this on Rehearsal's page.",
                    };
                    json!({"behavior": "deny", "message": why})
                });
            }
            if std::time::Instant::now() >= until {
                return Ok(json!({"behavior": "deny", "message": NO_ANSWER}));
            }
        }
    }
    /// Ask the person one yes-or-no question in the client's own prompt. Only an accepted
    /// form with the box ticked is a yes; a decline, a cancel or an unticked box is a no.
    /// `Err(typed)` when the client cannot ask: `typed` names what the person can type.
    fn person_says_yes(&self, ask: &mut Ask, message: &str, typed: &str) -> Result<bool, String> {
        if !self.can_ask.get() {
            return Err(format!(
                "This chat cannot ask you directly, so nothing was changed. To do it yourself, type:\n{typed}"
            ));
        }
        self.asked.set(self.asked.get() + 1);
        let question = json!({"jsonrpc":"2.0","id":format!("rehearsal-ask-{}", self.asked.get()),
            "method":"elicitation/create","params":{"mode":"form","message":message,
            "requestedSchema":{"type":"object","properties":{"yes":{"type":"boolean",
                "title":"Yes","description":"Tick to agree, then accept.","default":false}},
            "required":["yes"]}}});
        let answer = ask(&question)?;
        let result = &answer["result"];
        Ok(result["action"] == "accept" && result["content"]["yes"] == true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claude read "2026-12-05T03:10:00Z" and said that it was due on the 5th.
    #[test]
    fn an_answer_gives_each_time_by_the_local_clock() {
        let zone = jiff::tz::TimeZone::get("America/Los_Angeles").unwrap();
        let mut told = json!({"due":"2026-12-05T03:10:00Z","day":"2026-12-08",
            "all":[{"at":"2026-07-01T12:00:00Z"}],"text":"Due 2026-12-05T03:10:00Z","name":"Z"});
        by_local_clock(&mut told, &zone);
        let expected = json!({"due":"2026-12-04T19:10:00-08:00","day":"2026-12-08",
            "all":[{"at":"2026-07-01T05:00:00-07:00"}],"text":"Due 2026-12-05T03:10:00Z","name":"Z"});
        assert_eq!(told, expected);
    }
}
