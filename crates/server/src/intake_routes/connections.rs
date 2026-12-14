//! Local, read-only projections. The simulator only consumes confirmed relations.
//! Recompute from visible versions so edits, merges and deletions take effect.
use super::kind_name;
use intake::Intake;
use kernel::nouns::{Event, Value as Field};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn text<'a>(e: &'a Event, field: &str) -> &'a str {
    e.fields
        .get(field)
        .and_then(Field::as_text)
        .unwrap_or_default()
}

pub(super) fn excerpt(raw: &str, n: usize) -> String {
    let mut chars = raw.trim().chars();
    let mut s: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s
}

#[derive(Default)]
struct Activity<'a> {
    sent: usize,
    received: usize,
    meetings: usize,
    turns: usize,
    shared: BTreeMap<String, usize>,
    sources: BTreeSet<String>,
    last: String,
    topics: BTreeMap<String, usize>,
    events: Vec<(&'a Event, Value)>,
}

// A proposed observation can be accepted without transcribing the messages.
// Require a direct reply in the same thread and source. No quoted text
// becomes a belief, and this duration never changes the reply model.
fn response(sent: &Event, reply: &Event) -> Option<Value> {
    let direct = |e: &Event| privacy::others(e).len() == 1;
    if sent.kind.as_str() != "message"
        || reply.kind.as_str() != "message"
        || !direct(sent)
        || !direct(reply)
        || sent.fields.get("is_from_self") != Some(&Field::Bool(true))
        || reply.fields.get("is_from_self") != Some(&Field::Bool(false))
        || privacy::author(sent)? != privacy::others(reply)[0]
        || privacy::author(reply)? != privacy::others(sent)[0]
        || text(sent, "thread_id").is_empty()
        || text(sent, "thread_id") != text(reply, "thread_id")
        || intake::sources(sent).is_disjoint(&intake::sources(reply))
    {
        return None;
    }
    let seconds = reply.at.0.checked_sub(sent.at.0)?;
    if seconds <= 0 {
        return None;
    }
    let delay = if seconds < 60 {
        "less than a minute".to_owned()
    } else {
        let (n, unit) = if seconds % 3600 == 0 {
            (seconds / 3600, "hour")
        } else {
            (seconds / 60, "minute")
        };
        format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
    };
    Some(
        json!({"when":format!("I sent a message on {}",&sent.at.to_string()[..10]),
        "then":format!("Replied {delay} later in the same thread")}),
    )
}

/// Only match a unique observed identifier. Never use display names to join people.
/// Also hands back the records the focused entity takes part in, newest first.
pub(super) fn overview<'a>(
    i: &Intake,
    records: &'a [Event],
    focus: Option<&str>,
) -> (Value, Vec<&'a Event>) {
    let mut owners = BTreeMap::new();
    for (id, p) in &i.profiles {
        if kind_name(p.entity.kind.as_str()) != "person" {
            continue;
        }
        let root = i.merged.get(id).unwrap_or(id).as_str();
        for (key, value) in &p.entity.keys {
            if !matches!(key.as_str(), "handle" | "email" | "sender_id") {
                continue;
            }
            let key = privacy::handle(value);
            if key.is_empty() {
                continue;
            }
            let slot = owners.entry(key).or_insert(Some(root));
            if *slot != Some(root) {
                *slot = None;
            }
        }
    }
    let lookup = |h: &str| owners.get(h).copied().flatten();
    let mut activity = BTreeMap::<&str, Activity>::new();
    let mut shared = BTreeMap::new();
    let mut named = vec![];
    for e in records {
        if e.deleted || e.erased {
            continue;
        }
        let meeting = e.kind.as_str() == "event";
        let sent = e.fields.get("is_from_self") == Some(&Field::Bool(true));
        let mut ids = BTreeSet::new();
        let speakers = intake::transcript::speakers(e)
            .into_iter()
            .filter_map(|speaker| Some((lookup(&speaker.key)?, speaker.turns)))
            .collect::<BTreeMap<_, _>>();
        if !speakers.is_empty() {
            ids.extend(speakers.keys().copied());
        } else if meeting {
            ids.extend(privacy::others(e).iter().filter_map(|h| lookup(h)));
            if !sent && let Some(owner) = privacy::author(e).and_then(|h| lookup(&h)) {
                ids.insert(owner);
            }
        } else if let Some(id) = intake::correspondent(e).and_then(|h| lookup(&h)) {
            ids.insert(id);
        }
        // Only explicit co-participation. Avoid creating a clique for large
        // calendar invites. The focused profile still reports all its links.
        let mut participants = ids.clone();
        if e.kind.as_str() == "message" {
            participants.extend(privacy::others(e).iter().filter_map(|h| lookup(h)));
        }
        if let Some(about) = focus {
            // A record of a pack's own type names its entities. An event the app wrote
            // does too, but it was seen at no source, so it is not a record.
            if participants.contains(about)
                || e.fields.contains_key("seen_via")
                    && e.entities.iter().any(|id| {
                        i.merged
                            .get(id.as_str())
                            .map_or(id.as_str(), String::as_str)
                            == about
                    })
            {
                named.push(e);
            }
            if participants.contains(about) {
                for other in participants.into_iter().filter(|id| *id != about) {
                    *shared.entry(other).or_insert(0usize) += 1;
                }
            }
        } else if participants.len() <= 12 {
            for (n, id) in participants.iter().enumerate() {
                for other in participants.iter().skip(n + 1) {
                    *activity
                        .entry(id)
                        .or_default()
                        .shared
                        .entry((*other).to_owned())
                        .or_default() += 1;
                }
            }
        }
        if ids.is_empty() {
            continue;
        }
        let day = e.at.to_string()[..10].to_owned();
        let sources = intake::sources(e);
        for id in ids {
            if focus.is_some_and(|f| f != id) {
                continue;
            }
            let a = activity.entry(id).or_default();
            let turns = speakers.get(id);
            if let Some(turns) = turns {
                a.turns += turns.len();
            } else if meeting {
                a.meetings += 1;
            } else if sent {
                a.sent += 1;
            } else {
                a.received += 1;
            }
            if day > a.last {
                a.last.clone_from(&day);
            }
            a.sources.extend(sources.iter().cloned());
            if focus.is_none() {
                continue;
            }
            let subject = text(
                e,
                if meeting || turns.is_some() {
                    "title"
                } else {
                    "subject"
                },
            )
            .trim();
            let title = excerpt(
                subject
                    .strip_prefix("Re: ")
                    .or_else(|| subject.strip_prefix("RE: "))
                    .unwrap_or(subject),
                100,
            );
            if !title.is_empty() && title != "pasted text" {
                *a.topics.entry(title.clone()).or_default() += 1;
            }
            let direction = if turns.is_some() {
                "Transcript"
            } else if meeting {
                "Meeting"
            } else if sent {
                "Sent"
            } else {
                "Received"
            };
            let lines = turns
                .map(Vec::as_slice)
                .unwrap_or(&[text(e, "body_text")])
                .iter()
                .rev()
                .take(4)
                .copied()
                .collect::<Vec<_>>();
            for line in lines {
                let pos = a.events.partition_point(|(prior, _)| prior.at >= e.at);
                if pos < 4 {
                    let item = json!({"at":e.at.to_string(),"source":sources.iter().next().cloned().unwrap_or_default(),
                        "direction":direction, "title":title,"body":excerpt(line,230)});
                    a.events.insert(pos, (e, item));
                    a.events.truncate(4);
                }
            }
        }
    }
    let summary = |id: &str, a: &Activity| json!({"id":id,"sent":a.sent,"received":a.received,"meetings":a.meetings,"turns":a.turns,"shared":a.shared,"sources":a.sources,"last":a.last});
    let Some(id) = focus else {
        return (
            Value::Array(activity.iter().map(|(id, a)| summary(id, a)).collect()),
            named,
        );
    };
    let a = activity.remove(id).unwrap_or_default();
    let mut result = summary(id, &a);
    let mut topics: Vec<_> = a.topics.into_iter().collect();
    topics.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    result["topics"] = json!(
        topics
            .into_iter()
            .take(4)
            .map(|(name, count)| json!({"name":name,"count":count}))
            .collect::<Vec<_>>()
    );
    if let [latest, previous, ..] = &a.events[..]
        && let Some(draft) = response(previous.0, latest.0)
    {
        result["observation"] = draft;
    }
    result["recent"] = Value::Array(a.events.into_iter().map(|(_, item)| item).collect());
    let mut links = vec![];
    let mut add = |other: &str, label: &str, incoming: bool, since: Option<kernel::nouns::Time>| {
        if let Some(p) = i.profiles.get(other) {
            links.push(json!({"id":other,"name":p.name,"kind":kind_name(p.entity.kind.as_str()),"label":label,"incoming":incoming,"observed":since.is_none(),"since":since.map(|t|t.to_string())}));
        }
    };
    for (other, count) in shared {
        add(
            other,
            &format!("{count} shared record{}", if count == 1 { "" } else { "s" }),
            false,
            None,
        );
    }
    let world = i.world();
    for r in &world.relations {
        let incoming = r.to.as_str() == id;
        if incoming || r.from.as_str() == id {
            let other = if incoming { &r.from } else { &r.to };
            add(
                other.as_str(),
                &world.schema.relation_types[&r.kind].about,
                incoming,
                Some(r.since),
            );
        }
    }
    result["links"] = json!(links);
    named.sort_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
    (result, named)
}
