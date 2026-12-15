//! Package 5.2 · the money view on Compare (issue 30). One route:
//!
//! - `GET /view/compare/{situation}/money`: for a situation about an account, each drafted
//!   choice played forward from the account's latest balance, a month at a time, for
//!   twelve months: the median and the middle 80% of the paths at each month, and the
//!   share of paths that go under the floor you stated. `{"decision": "outcomes"}` for
//!   a situation about anything else, which Compare draws as before, and for one that
//!   does not exist: Compare's own read says so, once.
//!
//! Every choice starts its months the same way: the money pack's month start, put on the
//! clock a second from now unless the choice already puts it there, so "do nothing" plays
//! the months as they run. Every choice plays the same seed; two choices that put as many
//! events on the clock draw alike, so they differ only by what they change. Every amount
//! is a decimal string: balances add exactly, to the
//! cent, and the quantiles are the kernel's exact ones, as a number question's forecast
//! has them. Nothing here is stored and nothing is committed.

use std::collections::BTreeMap;

use advisor::situations::{self, Advisor, Error};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use kernel::api::{Cut, LogId, Row, Store};
use kernel::decimal::Decimal;
use kernel::engine::{self, Frame};
use kernel::ledger::SetupKey;
use kernel::nouns::{
    Change, Choice, EntityId, Event, EventType, Inject, QuestionTemplateId, Span, Time, Value,
};
use serde_json::{Value as Json_, json};
use store::Db;

use crate::{Route, RouteModule, Shared, wire};

const ACCOUNT: &str = "money/account";
/// The month start, and a balance when it carries an amount.
const BALANCE: &str = "money/balance";
const BELOW_FLOOR: &str = "money/below_floor";
const NET_FLOW: &str = "money/net_flow-v1";
const BALANCE_ON: &str = "money/balance_on-v1";
/// A twelfth of a 365-day year, the pack's month.
const MONTH: i64 = 365 * 86_400 / 12;
/// How far the view looks, in months.
pub const MONTHS: usize = 12;
/// Paths per choice.
pub const PATHS: u64 = 500;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "money",
        routes: vec![Route::get("/view/compare/{id}/money", view)],
    }
}

async fn view(State(shared): State<Shared>, Path(id): Path<String>) -> Response {
    let read = tokio::task::spawn_blocking(move || money_view(shared.db(), &id, shared.now()));
    let mut response = match read.await {
        Ok(Ok(body)) => Json(body).into_response(),
        Ok(Err((status, why))) => (status, Json(json!({ "error": why }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    };
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

type Refusal = (StatusCode, String);

fn internal(e: impl ToString) -> Refusal {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

/// What `GET /view/compare/{id}/money` answers. Under Compare's path, so the page's
/// list of served views names no screen that is not one.
pub fn money_view(db: &Db, id: &str, now: Time) -> Result<Json_, Refusal> {
    let outcomes = || Ok(json!({ "decision": "outcomes" }));
    if !situations::present(db).map_err(internal)? {
        return outcomes();
    }
    let world = wire::world(db).map_err(internal)?;
    let advisor = Advisor::new(db, &world, Vec::new()).map_err(internal)?;
    let situation = match advisor.situation(id) {
        Ok(s) => s,
        Err(Error::NotFound(_)) => return outcomes(),
        Err(e) => return Err(internal(e)),
    };
    let subject = &situation.subject;
    let is_account = world
        .entities
        .get(subject)
        .is_some_and(|e| e.kind.as_str() == ACCOUNT);
    if !is_account {
        return outcomes();
    }

    let observed: Vec<Event> = db
        .read(LogId::Observed, &Cut { recorded_at: now })
        .map_err(internal)?
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Event(e) => Some(e),
            _ => None,
        })
        .collect();
    let history = engine::history(&observed, now, now);
    let account = engine::view_of(&world, subject, now, &history, &[]).map_err(internal)?;
    let text = |name: &str| {
        account
            .attributes
            .get(name)
            .and_then(|a| a.value.as_ref())
            .and_then(Value::as_text)
            .map(str::to_owned)
    };
    let currency = text("currency");
    let Some(balance) = text("balance").and_then(|b| b.parse::<Decimal>().ok()) else {
        return Ok(json!({
            "decision": "paths", "title": situation.text, "months": MONTHS, "paths": PATHS,
            "choices": [], "why": "no balance is imported for this account yet",
        }));
    };
    let floor = text("floor").and_then(|f| f.parse::<Decimal>().ok());
    let latest = history
        .iter()
        .filter(|e| {
            e.kind.as_str() == BALANCE
                && e.entities.contains(subject)
                && e.fields.contains_key("amount")
        })
        .max_by_key(|e| e.at);
    let balance_at = latest.map(|e| e.at);
    // An unrelated stale calendar or a newer transaction cannot tell us
    // whether this particular balance source is current.
    let stale = crate::views::sources::stale(db, now).map_err(internal)?;
    let balance_stale = latest.is_some_and(|event| {
        let lines = event
            .fields
            .get("seen_via")
            .and_then(Value::as_text)
            .and_then(|s| serde_json::from_str::<Vec<ingest::Line>>(s).ok())
            .unwrap_or_default();
        if lines.is_empty() {
            now.since(event.at) > crate::views::sources::STALE_AFTER
        } else {
            lines.iter().all(|line| stale.contains(&line.source))
        }
    });

    let frame = Frame {
        as_of: now,
        recorded_at: now,
        horizon: now.plus(Span(MONTHS as i64 * MONTH + 86_400)),
        seed: seed_of(id),
        setup: SetupKey {
            template: QuestionTemplateId::new(BALANCE_ON),
            observer: None,
            behaviours: Vec::new(),
            model: None,
            prompts: None,
        },
    };
    let forms = forms::all();
    let project = |choice: &Choice| {
        engine::run_set(&world, &forms, &history, &frame, choice, PATHS, threads())
            .map(|runs| {
                runs.iter()
                    .map(|r| path_of(&r.events, subject, &balance))
                    .collect::<Vec<_>>()
            })
            .map_err(internal)
    };

    // An unanswered question has no financial effect. Use one neutral set
    // of paths for both labels. Its two clock events also keep the first
    // monthly draw paired with the cut-back choice. Nothing is committed.
    let reacts = world
        .schema
        .behaviours
        .values()
        .any(|b| b.on.iter().any(|e| e.as_str() == "money/question"));
    let neutral = situation
        .choices
        .iter()
        .find(|c| !reacts && c.choice.as_str() == "money/ask_first")
        .and_then(|c| world.schema.choices.get(&c.choice))
        .filter(|c| informational_question(&c.change))
        .map(|c| {
            project(&Choice {
                template: c.choice.clone(),
                subject: subject.clone(),
                change: c.change.clone(),
            })
        })
        .transpose()?;
    let mut choices = Vec::new();
    for drafted in &situation.choices {
        let Some(template) = world.schema.choices.get(&drafted.choice) else {
            continue;
        };
        let question_only = neutral.is_some() && drafted.choice.as_str() == "money/ask_first";
        let own;
        let paths = match &neutral {
            Some(paths) if question_only || template.change == Change::Nothing => paths,
            _ => {
                own = project(&Choice {
                    template: drafted.choice.clone(),
                    subject: subject.clone(),
                    change: started(&template.change),
                })?;
                &own
            }
        };
        let mut low = Vec::new();
        let mut median = Vec::new();
        let mut high = Vec::new();
        for month in 0..=MONTHS {
            let points = Decimal::quantiles(paths.iter().map(|p| &p.balances[month]).collect())
                .ok_or_else(|| internal("no paths played"))?;
            let [p10, _, p50, _, p90] = points;
            low.push(p10.to_string());
            median.push(p50.to_string());
            high.push(p90.to_string());
        }
        let under = paths.iter().filter(|p| p.under_floor).count();
        choices.push(json!({
            "choice": drafted.choice, "about": drafted.about, "role": drafted.role, "question_only":question_only,
            "low": low, "median": median, "high": high,
            "under_floor": under as f64 / paths.len() as f64,
        }));
    }

    let flow = world
        .schema
        .behaviours
        .iter()
        .find(|(b, _)| b.as_str() == NET_FLOW)
        .map(|(_, b)| {
            let knot = |k: &str| b.params.get(k).and_then(Value::as_text).map(str::to_owned);
            json!({ "low": knot("q0"), "median": knot("q50"), "high": knot("q100"),
                    "grounding": b.grounding })
        });
    let cut = situation
        .choices
        .iter()
        .filter_map(|d| world.schema.choices.get(&d.choice))
        .find_map(|c| match &c.change {
            Change::Inject(events) => events
                .iter()
                .find(|i| i.event.as_str() == "money/cut")
                .and_then(|i| i.fields.get("amount"))
                .and_then(Value::as_text)
                .map(str::to_owned),
            _ => None,
        });
    Ok(json!({
        "decision": "paths",
        "title": situation.text,
        "subject": subject,
        "unit": currency,
        "months": MONTHS,
        "paths": PATHS,
        "as_of": now,
        "balance": {
            "amount": balance.to_string(),
            "at": balance_at.map(|t| t.to_string()[..10].to_owned()),
            "stale": balance_stale,
        },
        "floor": floor.map(|f| f.to_string()),
        "flow": flow,
        "cut": cut,
        "choices": choices,
    }))
}

/// One path: the balance at the start of each month, from now, and whether it went under
/// the floor within the months shown.
struct Path_ {
    balances: Vec<Decimal>,
    under_floor: bool,
}

fn path_of(events: &[Event], account: &EntityId, now: &Decimal) -> Path_ {
    let mine = |e: &&Event| e.entities.contains(account);
    let mut balances = vec![now.clone()];
    balances.extend(
        events
            .iter()
            .filter(mine)
            .filter(|e| e.kind.as_str() == BALANCE)
            .filter_map(|e| e.fields.get("amount")?.as_text()?.parse::<Decimal>().ok())
            .take(MONTHS),
    );
    // A run cut short holds its last balance.
    while balances.len() <= MONTHS {
        balances.push(balances.last().unwrap().clone());
    }
    let last_month = events
        .iter()
        .filter(mine)
        .filter(|e| e.kind.as_str() == BALANCE && e.fields.contains_key("amount"))
        .nth(MONTHS - 1)
        .map(|e| e.at);
    let under_floor = events
        .iter()
        .filter(mine)
        .any(|e| e.kind.as_str() == BELOW_FLOOR && last_month.is_none_or(|end| e.at <= end));
    Path_ {
        balances,
        under_floor,
    }
}

// Do not collapse a pack's modified choice or a modeled answer into waiting.
fn informational_question(change: &Change) -> bool {
    let Change::Inject(events) = change else {
        return false;
    };
    let [question, balance] = events.as_slice() else {
        return false;
    };
    question.event.as_str() == "money/question"
        && question.after == Span(0)
        && question.fields.is_empty()
        && balance.event.as_str() == BALANCE
        && balance.after == Span(1)
        && balance.fields.is_empty()
}

/// The choice's change, with the month start put on the clock a second from now unless
/// it is there already.
fn started(change: &Change) -> Change {
    let start = Inject {
        event: EventType::new(BALANCE),
        after: Span(1),
        fields: BTreeMap::new(),
    };
    match change {
        Change::Nothing => Change::Inject(vec![start]),
        Change::Inject(events) if events.iter().any(|i| i.event.as_str() == BALANCE) => {
            change.clone()
        }
        Change::Inject(events) => Change::Inject(events.iter().cloned().chain([start]).collect()),
        Change::Set(_) => change.clone(),
    }
}

/// A seed of the situation's id, so a view reads the same each time.
fn seed_of(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(4))
}
