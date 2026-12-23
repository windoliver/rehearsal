//! An agent's tool gives each time by this machine's clock, and a route gives it in UTC.
//! This makes the two answers alike.

use serde_json::{Value, json};

/// The same answer with each time in UTC.
pub fn in_utc(v: &Value) -> Value {
    match v {
        Value::String(s) if s.len() == "2026-12-04T19:10:00-08:00".len() => {
            let at = s.parse::<jiff::Timestamp>();
            at.map_or_else(|_| v.clone(), |t| json!(t.to_string()))
        }
        Value::Array(all) => all.iter().map(in_utc).collect(),
        Value::Object(all) => {
            let all = all.iter().map(|(k, v)| (k.clone(), in_utc(v)));
            Value::Object(all.collect())
        }
        _ => v.clone(),
    }
}
