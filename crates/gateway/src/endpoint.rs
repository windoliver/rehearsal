//! The model port for a local endpoint and a hosted endpoint, over plain HTTP (Build 1),
//! and batch calls where the endpoint offers them (Build 11).
//!
//! [`HttpEndpoint`] implements the kernel's [`ModelPort`]. The gateway reaches it through
//! [`Endpoint`], which is the same call plus what the kernel's port has no room for: the
//! most output tokens a reply may use, the tokens a reply used, whether a failed call
//! may still have been charged, and batches. Any other kernel model port can stand
//! behind the gateway through [`Port`].
//!
//! The local dialect speaks chat completions, as model servers on your machine do. The
//! hosted dialect speaks Anthropic's Messages API with API version `2026-10-21`, which
//! refuses sampling parameters, so variety comes from the seed and never from
//! temperature (design §05). Neither sends tools.

use std::collections::BTreeMap;
use std::thread;
use std::time::{Duration, Instant};

use kernel::api::{Call, ModelError, ModelPort, Reply};
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};

use crate::prompts::split;
use crate::settings::{Dialect, EndpointSettings};

/// Tokens a reply used, as the endpoint reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// A reply, and what it used when the endpoint says.
#[derive(Clone, Debug, PartialEq)]
pub struct Answered {
    pub reply: Reply,
    pub usage: Option<Usage>,
}

/// A call that got no reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoReply {
    pub error: String,
    /// The call may have been charged: it timed out, or the reply could not be read. An
    /// endpoint that answered with an error, or was never reached, charged nothing.
    pub charged: bool,
}

/// What the gateway calls.
pub trait Endpoint: Send + Sync {
    /// One call, with at most `max_tokens` output tokens.
    fn send(&self, call: &Call, max_tokens: u32) -> Result<Answered, NoReply>;

    /// Whether [`send_batch`](Endpoint::send_batch) is a real batch.
    fn offers_batch(&self) -> bool {
        false
    }

    /// Several calls at once, answered in their order. Without a batch API, one by one.
    fn send_batch(&self, calls: &[(Call, u32)]) -> Result<Vec<Result<Answered, NoReply>>, NoReply> {
        Ok(calls.iter().map(|(c, m)| self.send(c, *m)).collect())
    }
}

/// Any kernel model port as an endpoint. It reports no usage, so a call through it settles
/// at what was reserved for it.
pub struct Port<P>(pub P);

impl<P: ModelPort + Send + Sync> Endpoint for Port<P> {
    fn send(&self, call: &Call, _: u32) -> Result<Answered, NoReply> {
        self.0
            .call(call)
            .map(|reply| Answered { reply, usage: None })
            .map_err(|e| NoReply {
                error: e.0,
                charged: true,
            })
    }
}

/// The API version the hosted dialect speaks.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";

/// What a kernel call through [`ModelPort`] may use, since the kernel's call names no
/// limit. The gateway always names one.
const DEFAULT_MAX_TOKENS: u32 = 16_000;

/// The longest a batch may run: the API ends every batch within a day.
const LONGEST_BATCH: Duration = Duration::from_secs(25 * 3600);

/// A local or hosted endpoint over HTTP.
pub struct HttpEndpoint {
    dialect: Dialect,
    base: String,
    key: Option<String>,
    batch: bool,
    poll: Duration,
    client: Client,
}

impl HttpEndpoint {
    /// Build the endpoint from its settings. Its key is read from the named environment
    /// variable now.
    pub fn new(settings: &EndpointSettings) -> Result<HttpEndpoint, String> {
        let key = match &settings.key_env {
            None => None,
            Some(var) => Some(
                std::env::var(var)
                    .map_err(|_| format!("the environment variable {var} holds no key"))?,
            ),
        };
        let builder = Client::builder();
        // Local model calls stay on the configured server. In particular,
        // proxies and redirects must not relay record text elsewhere.
        let builder = if settings.dialect == Dialect::Local {
            builder
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
        } else {
            builder
        };
        let client = builder
            .timeout(Duration::from_secs(settings.timeout_secs))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(HttpEndpoint {
            dialect: settings.dialect,
            base: settings.url.trim_end_matches('/').to_owned(),
            key,
            batch: settings.dialect == Dialect::Hosted && settings.batch_percent.is_some(),
            poll: Duration::from_millis(settings.batch_poll_ms),
            client,
        })
    }

    fn post(&self, path: &str, body: &impl Serialize) -> RequestBuilder {
        self.headers(self.client.post(format!("{}{path}", self.base)))
            .header("content-type", "application/json")
            .body(serde_json::to_string(body).expect("a body serializes"))
    }

    fn get(&self, path: &str) -> RequestBuilder {
        self.headers(self.client.get(format!("{}{path}", self.base)))
    }

    fn headers(&self, request: RequestBuilder) -> RequestBuilder {
        match self.dialect {
            Dialect::Hosted => {
                let request = request.header("anthropic-version", ANTHROPIC_VERSION);
                match &self.key {
                    Some(key) => request.header("x-api-key", key),
                    None => request,
                }
            }
            Dialect::Local => match &self.key {
                Some(key) => request.bearer_auth(key),
                None => request,
            },
        }
    }

    fn hosted_body(call: &Call, max_tokens: u32) -> Value {
        let (system, user) = split(&call.prompt);
        let mut body = json!({
            "model": call.model,
            "max_tokens": max_tokens,
            "messages": [{"role": "user", "content": user}],
        });
        if let Some(system) = system {
            body["system"] = system.into();
        }
        body
    }

    fn local_body(call: &Call, max_tokens: u32) -> Value {
        let (system, user) = split(&call.prompt);
        let mut messages = Vec::new();
        if let Some(system) = system {
            messages.push(json!({"role": "system", "content": system}));
        }
        messages.push(json!({"role": "user", "content": user}));
        let mut body = json!({
            "model": call.model,
            "max_tokens": max_tokens,
            "seed": call.seed,
            "messages": messages,
        });
        // The server can hold the model to the schema while it writes. The gateway still
        // checks the reply, as a server may ignore this.
        let schema = call.schema.as_deref().map(serde_json::from_str::<Value>);
        if let Some(Ok(schema)) = schema {
            body["response_format"] = json!({
                "type": "json_schema",
                "json_schema": {"name": "reply", "schema": schema},
            });
        }
        body
    }

    fn batch(&self, calls: &[(Call, u32)]) -> Result<Vec<Result<Answered, NoReply>>, NoReply> {
        let requests: Vec<Value> = calls
            .iter()
            .enumerate()
            .map(|(i, (call, max))| json!({"custom_id": custom_id(i), "params": Self::hosted_body(call, *max)}))
            .collect();
        let created = json_of(
            self.post("/v1/messages/batches", &json!({"requests": requests}))
                .send(),
        )?;
        let id = created["id"].as_str().unwrap_or_default().to_owned();
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(unread("the batch was given no usable id"));
        }
        let started = Instant::now();
        loop {
            let batch = json_of(self.get(&format!("/v1/messages/batches/{id}")).send())?;
            if batch["processing_status"] == "ended" {
                break;
            }
            if started.elapsed() > LONGEST_BATCH {
                return Err(unread("the batch did not end within a day"));
            }
            thread::sleep(self.poll);
        }
        let response = self
            .get(&format!("/v1/messages/batches/{id}/results"))
            .send()
            .map_err(no_reply)?;
        let text = text_of(response)?;
        let mut results: BTreeMap<String, Value> = BTreeMap::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line).map_err(|e| unread(&e.to_string()))?;
            if let Some(id) = v["custom_id"].as_str() {
                results.insert(id.to_owned(), v["result"].clone());
            }
        }
        Ok((0..calls.len())
            .map(|i| match results.get(&custom_id(i)) {
                Some(r) if r["type"] == "succeeded" => hosted_reply(&r["message"]),
                Some(r) => Err(NoReply {
                    error: format!(
                        "the batch request {}",
                        r["type"].as_str().unwrap_or("failed")
                    ),
                    charged: false,
                }),
                None => Err(NoReply {
                    error: "the batch returned no result for this request".into(),
                    charged: false,
                }),
            })
            .collect())
    }
}

/// JSON whose schemas list their fields as declared. A server makes the model write the
/// fields in the order of `properties`, which [`Value`] sorts by name: a group before the
/// name it is for, a confidence before the sentence it is about. `required` keeps the
/// declared order, so its fields go first, as listed, and the optional ones follow.
/// Holds the JSON and, when that is a schema's `properties`, the `required` beside it.
struct Declared<'a>(&'a Value, &'a [Value]);

impl Serialize for Declared<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let Declared(value, first) = *self;
        match value {
            Value::Array(items) => to.collect_seq(items.iter().map(|v| Declared(v, &[]))),
            Value::Object(fields) => {
                let required = fields.get("required").and_then(Value::as_array);
                let listed = first
                    .iter()
                    .filter_map(|f| fields.get_key_value(f.as_str()?));
                let rest = fields
                    .iter()
                    .filter(|(k, _)| !first.iter().any(|f| f == *k));
                to.collect_map(listed.chain(rest).map(|(k, v)| match required {
                    Some(required) if k == "properties" => (k, Declared(v, required)),
                    _ => (k, Declared(v, &[])),
                }))
            }
            plain => plain.serialize(to),
        }
    }
}

impl Endpoint for HttpEndpoint {
    fn send(&self, call: &Call, max_tokens: u32) -> Result<Answered, NoReply> {
        match self.dialect {
            Dialect::Hosted => {
                let body = Self::hosted_body(call, max_tokens);
                hosted_reply(&json_of(self.post("/v1/messages", &body).send())?)
            }
            Dialect::Local => {
                let body = Self::local_body(call, max_tokens);
                let body = Declared(&body, &[]);
                local_reply(&json_of(self.post("/v1/chat/completions", &body).send())?)
            }
        }
    }

    fn offers_batch(&self) -> bool {
        self.batch
    }

    fn send_batch(&self, calls: &[(Call, u32)]) -> Result<Vec<Result<Answered, NoReply>>, NoReply> {
        if self.batch {
            self.batch(calls)
        } else {
            Ok(calls.iter().map(|(c, m)| self.send(c, *m)).collect())
        }
    }
}

impl ModelPort for HttpEndpoint {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.send(call, DEFAULT_MAX_TOKENS)
            .map(|a| a.reply)
            .map_err(|e| ModelError(e.error))
    }
}

fn custom_id(i: usize) -> String {
    format!("c{i}")
}

fn unread(why: &str) -> NoReply {
    NoReply {
        error: format!("the reply could not be read: {why}"),
        charged: true,
    }
}

fn no_reply(e: reqwest::Error) -> NoReply {
    NoReply {
        // Never reached, or sent and not answered in time.
        charged: !e.is_connect(),
        error: e.to_string(),
    }
}

fn text_of(response: Response) -> Result<String, NoReply> {
    let status = response.status();
    let text = response.text().map_err(no_reply)?;
    if status.is_success() {
        return Ok(text);
    }
    // An API error names its type and says why; neither holds the prompt.
    let why = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| {
            let e = &v["error"];
            Some(format!(
                "{}: {}",
                e["type"].as_str()?,
                e["message"].as_str().unwrap_or_default()
            ))
        })
        .unwrap_or_default();
    Err(NoReply {
        error: format!("HTTP {status} {why}").trim_end().to_owned(),
        charged: false,
    })
}

fn json_of(sent: reqwest::Result<Response>) -> Result<Value, NoReply> {
    let text = text_of(sent.map_err(no_reply)?)?;
    serde_json::from_str(&text).map_err(|e| unread(&e.to_string()))
}

/// A Messages API reply: its text blocks, in order, and its stop reason. Thinking blocks
/// are left out.
fn hosted_reply(message: &Value) -> Result<Answered, NoReply> {
    let blocks = message["content"]
        .as_array()
        .ok_or_else(|| unread("no content"))?;
    let text: String = blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    let usage = &message["usage"];
    let tokens = |field: &str| usage[field].as_u64().unwrap_or(0);
    Ok(Answered {
        reply: Reply {
            text,
            finish_reason: message["stop_reason"].as_str().unwrap_or("none").to_owned(),
        },
        usage: usage.is_object().then(|| Usage {
            input_tokens: tokens("input_tokens")
                + tokens("cache_creation_input_tokens")
                + tokens("cache_read_input_tokens"),
            output_tokens: tokens("output_tokens"),
        }),
    })
}

/// A chat-completions reply: the first choice's text and finish reason.
fn local_reply(body: &Value) -> Result<Answered, NoReply> {
    let choice = &body["choices"][0];
    if !choice.is_object() {
        return Err(unread("no choice"));
    }
    let usage = &body["usage"];
    Ok(Answered {
        reply: Reply {
            text: choice["message"]["content"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            finish_reason: choice["finish_reason"]
                .as_str()
                .unwrap_or("none")
                .to_owned(),
        },
        usage: usage.is_object().then(|| Usage {
            input_tokens: usage["prompt_tokens"].as_u64().unwrap_or(0),
            output_tokens: usage["completion_tokens"].as_u64().unwrap_or(0),
        }),
    })
}
