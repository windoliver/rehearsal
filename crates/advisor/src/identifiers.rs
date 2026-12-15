//! Field-specific identifiers shared by World and the status note (#183).
//! These are record keys, never additional handles for an author or recipient.
use kernel::engine::World;
use kernel::nouns::{Event, Value};
use kernel::schema::records::{DOCUMENT, EVENT, MESSAGE};
use std::collections::{BTreeMap, BTreeSet};

pub const KEYS: &[(&str, &str)] = &[
    ("channel_id", "Chat channel"),
    ("series", "Meeting series"),
    ("thread_id", "Thread"),
    ("tracker_id", "Tracker ID"),
    ("file_address", "File address"),
    ("link_address", "Link address"),
];

pub fn label(key: &str) -> Option<&'static str> {
    KEYS.iter()
        .find_map(|&(k, label)| (k == key).then_some(label))
}

fn text<'a>(e: &'a Event, field: &str) -> Option<&'a str> {
    e.fields
        .get(field)
        .and_then(Value::as_text)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// The calendar envelope has a title and a recurrence *rule*. A rule like
/// FREQ=WEEKLY cannot identify a series. Prefer an explicit series if present.
/// File and link addresses are the same places the details panel shows, before
/// shortening them for display. Never follow one. Count it once per record.
pub fn values(e: &Event, key: &str) -> BTreeSet<String> {
    if message_key(key) && e.kind.as_str() != MESSAGE {
        return BTreeSet::new();
    }
    let mut out = BTreeSet::new();
    let field = text(e, key);
    out.extend(field.map(str::to_owned));
    match key {
        "series" if field.is_none() && e.kind.as_str() == EVENT => {
            out.extend(text(e, "title").map(str::to_owned));
        }
        "file_address" => {
            if e.kind.as_str() == DOCUMENT {
                out.extend(text(e, "title").map(str::to_owned));
                out.extend(text(e, "sha256").map(str::to_owned));
                out.extend(text(e, "raw_ref").map(str::to_owned));
            }
            if let Some(raw) = text(e, "attachments")
                && let Ok(files) = serde_json::from_str::<Vec<serde_json::Value>>(raw)
            {
                for file in files {
                    for k in ["name", "sha256", "raw_ref"] {
                        out.extend(file[k].as_str().map(str::to_owned));
                    }
                }
            }
        }
        "link_address" => {
            for key in [
                "url",
                "link",
                "body_text",
                "subject",
                "title",
                "location",
                "memo",
            ] {
                if let Some(s) = text(e, key) {
                    out.extend(addresses(s).into_iter().map(str::to_owned));
                }
            }
        }
        _ => {}
    }
    out
}

pub fn message_key(key: &str) -> bool {
    matches!(key, "thread_id" | "channel_id")
}

pub type Scope = (String, String);

/// The same record can arrive via several accounts. Count each account once.
pub fn scopes(e: &Event) -> BTreeSet<Scope> {
    text(e, "seen_via")
        .and_then(|s| serde_json::from_str::<Vec<ingest::Line>>(s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|line| (line.source, line.account_id))
        .collect()
}

type Claims<'a> = BTreeMap<Option<Scope>, Option<&'a str>>;

/// Match one exact field, value and account at a time. Competing claims
/// invalidate only that identifier, never a different account or field.
#[derive(Default)]
pub struct Index<'a>(BTreeMap<String, BTreeMap<String, Claims<'a>>>);

impl<'a> Index<'a> {
    pub fn native(world: &'a World) -> Self {
        let mut index = Self::default();
        for (id, e) in &world.entities {
            for (key, value) in &e.keys {
                let key = key.rsplit(':').next().unwrap();
                if label(key).is_some() {
                    index.claim(key, value, None, id.as_str());
                }
            }
        }
        index
    }

    pub fn claim(&mut self, key: &str, value: &str, scope: Option<Scope>, owner: &'a str) {
        let slot = self
            .0
            .entry(key.into())
            .or_default()
            .entry(value.into())
            .or_default()
            .entry(scope)
            .or_insert(Some(owner));
        if *slot != Some(owner) {
            *slot = None;
        }
    }

    pub fn claimed(&self, key: &str, value: &str, scope: &Option<Scope>) -> bool {
        self.0
            .get(key)
            .and_then(|v| v.get(value))
            .is_some_and(|claims| {
                claims.contains_key(scope) || (!message_key(key) && claims.contains_key(&None))
            })
    }

    pub fn owners(&self, e: &Event) -> BTreeSet<&'a str> {
        let mut owners = BTreeSet::new();
        let via = std::cell::LazyCell::new(|| scopes(e));
        for (key, index) in &self.0 {
            for value in values(e, key) {
                let Some(claims) = index.get(&value) else {
                    continue;
                };
                // Never expand an opaque message ID to another source account.
                let mut matched = claims
                    .iter()
                    .filter(|(scope, _)| match scope {
                        Some(scope) => via.contains(scope),
                        None => !message_key(key) || via.is_empty(),
                    })
                    .map(|(_, owner)| *owner);
                if let Some(Some(id)) = matched.next()
                    && matched.all(|other| other == Some(id))
                {
                    owners.insert(id);
                }
            }
        }
        owners
    }
}

/// The web addresses a text states, as it has them. An address is ASCII, so it ends at
/// the first character that is not, or that no address holds. A full stop or bracket
/// that closes the sentence around it is not part of it.
pub fn addresses(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| !c.is_ascii_graphic() || "<>\"`{}|\\^[]".contains(c))
            .unwrap_or(tail.len());
        let mut url = &tail[..end];
        loop {
            let bare = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
            let bare = match bare.strip_suffix(')') {
                Some(open) if bare.matches('(').count() < bare.matches(')').count() => open,
                _ => bare,
            };
            if bare == url {
                break;
            }
            url = bare;
        }
        if ["http://", "https://"].iter().any(|scheme| {
            url.strip_prefix(scheme)
                .is_some_and(|host| !host.is_empty())
        }) {
            out.push(url);
        }
        rest = &tail[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_ends_where_the_sentence_around_it_goes_on() {
        for (text, expected) in [
            ("See https://a.test/x.", vec!["https://a.test/x"]),
            ("(https://a.test/x)", vec!["https://a.test/x"]),
            (
                "https://a.test/w_(b) and http://b.test?",
                vec!["https://a.test/w_(b)", "http://b.test"],
            ),
            (
                "[https://a.test](https://a.test/y)",
                vec!["https://a.test", "https://a.test/y"],
            ),
            ("<https://a.test/x|the map>", vec!["https://a.test/x"]),
            ("请看https://a.test/x。谢谢", vec!["https://a.test/x"]),
            ("https:// and http are not addresses", vec![]),
        ] {
            assert_eq!(addresses(text), expected, "{text}");
        }
    }
}
