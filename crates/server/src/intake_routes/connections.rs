//! Local, read-only projections. The simulator only consumes confirmed relations.
//! Recompute from visible versions so edits, merges and deletions take effect.
use super::kind_name;
use intake::Intake;
use kernel::nouns::{Event, Value as Field};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

fn text<'a>(e: &'a Event, field: &str) -> &'a str {
    e.fields
        .get(field)
        .and_then(Field::as_text)
        .unwrap_or_default()
}

fn excerpt(raw: &str, n: usize) -> String {
    let mut chars = raw.trim().chars();
    let mut s: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s
}

/// One stored record of the focused entity, or one line of a transcript.
#[derive(Clone)]
pub(super) struct Seen<'a> {
    event: &'a Event,
    direction: String,
    title: String,
    line: &'a str,
}

impl<'a> Seen<'a> {
    /// `turns` are the entity's lines in a transcript. `direct` is false for a message
    /// the entity was only copied in on.
    fn of(e: &'a Event, turns: Option<&[&'a str]>, direct: bool) -> Self {
        let kind = e.kind.as_str();
        let meeting = kind == "event";
        let direction = if turns.is_some() {
            "Transcript".into()
        } else if meeting {
            "Meeting".into()
        } else if kind != "message" {
            crate::views::format::capital(kind_name(kind))
        } else if !direct {
            "Group message".into()
        } else if e.fields.get("is_from_self") == Some(&Field::Bool(true)) {
            "Sent".into()
        } else {
            "Received".into()
        };
        let field = if meeting || turns.is_some() {
            "title"
        } else {
            "subject"
        };
        let subject = text(e, field).trim();
        let title = subject
            .strip_prefix("Re: ")
            .or_else(|| subject.strip_prefix("RE: "))
            .unwrap_or(subject);
        Self {
            event: e,
            direction,
            title: excerpt(title, 100),
            line: match turns {
                Some(turns) => turns.last().copied().unwrap_or_default(),
                None => text(e, "body_text"),
            },
        }
    }

    pub(super) fn show(&self) -> Value {
        json!({"at":self.event.at.to_string(),"source":intake::sources(self.event).into_iter().next().unwrap_or_default(),
            "direction":self.direction,"title":self.title,"body":excerpt(self.line,230)})
    }
}

/// What the focused entity matched, whole and in order, before the card cuts its lists.
#[derive(Default)]
pub(super) struct Matched<'a> {
    /// Newest first, one for each stored record.
    pub(super) records: Vec<Seen<'a>>,
    /// Most records first.
    pub(super) topics: Vec<Value>,
    /// Stated links by strength, then the observed ones by shared records.
    pub(super) links: Vec<Value>,
}

/// A stated link keeps its strength as the last word of its relation type.
fn strength(about: &str) -> usize {
    match about.rsplit(' ').next() {
        Some("strong") => 3,
        Some("medium") => 2,
        _ => 1,
    }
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
pub(super) fn overview<'a>(
    i: &Intake,
    records: &'a [Event],
    focus: Option<&str>,
) -> (Value, Matched<'a>) {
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
    let mut matched = Matched::default();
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
            // A record can also name the entity itself, as a mapped table row does.
            // Events the app wrote name people too, and have no source line.
            let named = e.fields.contains_key("seen_via")
                && e.entities
                    .iter()
                    .map(|id| id.as_str())
                    .any(|id| i.merged.get(id).map_or(id, String::as_str) == about);
            if named || participants.contains(about) {
                let turns = speakers.get(about).map(Vec::as_slice);
                matched
                    .records
                    .push(Seen::of(e, turns, ids.contains(about)));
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
            let seen = Seen::of(e, turns.map(Vec::as_slice), true);
            if !seen.title.is_empty() && seen.title != "pasted text" {
                *a.topics.entry(seen.title.clone()).or_default() += 1;
            }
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
                    let item = Seen {
                        line,
                        ..seen.clone()
                    };
                    a.events.insert(pos, (e, item.show()));
                    a.events.truncate(4);
                }
            }
        }
    }
    let summary = |id: &str, a: &Activity| json!({"id":id,"sent":a.sent,"received":a.received,"meetings":a.meetings,"turns":a.turns,"shared":a.shared,"sources":a.sources,"last":a.last});
    let Some(id) = focus else {
        let all = activity.iter().map(|(id, a)| summary(id, a)).collect();
        return (Value::Array(all), matched);
    };
    matched.records.sort_by_key(|r| Reverse(r.event.at));
    let a = activity.remove(id).unwrap_or_default();
    let mut result = summary(id, &a);
    let mut topics: Vec<_> = a.topics.into_iter().collect();
    topics.sort_by_key(|(_, n)| Reverse(*n));
    matched.topics = topics
        .into_iter()
        .map(|(name, count)| json!({"name":name,"count":count}))
        .collect();
    result["topics"] = json!(matched.topics.iter().take(4).collect::<Vec<_>>());
    if let [latest, previous, ..] = &a.events[..]
        && let Some(draft) = response(previous.0, latest.0)
    {
        result["observation"] = draft;
    }
    result["recent"] = Value::Array(a.events.into_iter().map(|(_, item)| item).collect());
    let mut links = vec![];
    let mut add = |other: &str,
                   label: &str,
                   incoming: bool,
                   since: Option<kernel::nouns::Time>,
                   rank: (usize, usize)| {
        if let Some(p) = i.profiles.get(other) {
            links.push((rank, json!({"id":other,"name":p.name,"kind":kind_name(p.entity.kind.as_str()),"label":label,"incoming":incoming,"observed":since.is_none(),"since":since.map(|t|t.to_string())})));
        }
    };
    for (other, count) in shared {
        add(
            other,
            &format!("{count} shared record{}", if count == 1 { "" } else { "s" }),
            false,
            None,
            (0, count),
        );
    }
    let world = i.world();
    for r in &world.relations {
        let incoming = r.to.as_str() == id;
        if incoming || r.from.as_str() == id {
            let other = if incoming { &r.from } else { &r.to };
            let about = &world.schema.relation_types[&r.kind].about;
            let rank = (strength(about), 0);
            add(other.as_str(), about, incoming, Some(r.since), rank);
        }
    }
    result["links"] = links.iter().map(|(_, link)| link.clone()).collect();
    links.sort_by_key(|(rank, _)| Reverse(*rank));
    matched.links = links.into_iter().map(|(_, link)| link).collect();
    (result, matched)
}
