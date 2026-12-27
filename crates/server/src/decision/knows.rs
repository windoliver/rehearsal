//! What the records add up to about somebody or something, as an agent concluded it (see
//! [`intake::insights`]). Each comes with the words and the records it rests on, so you can
//! judge it, and you can take it back.
//!
//! It is for your own screen, as the facts beside it are: no agent and no terminal reads it.
use super::citation;
use super::*;
use intake::Intake;
use intake::insights::{Insight, Topic};
use kernel::nouns::{Event, Span};
use serde::Serialize;
use std::collections::BTreeMap;

/// After this, what changes with the work may be out of date.
const FRESH: Span = Span(14 * 86_400);

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Behind {
    pub words: String,
    pub source: Value,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct End {
    pub id: String,
    pub name: String,
}

/// One insight as a screen shows it.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Knows {
    /// Takes it back.
    pub id: String,
    pub about: String,
    pub name: String,
    pub topic: Topic,
    /// The heading on the card it is shown on.
    pub label: String,
    pub says: String,
    pub short: String,
    /// The other entity. A `between` without one is about you.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<End>,
    pub at: Time,
    /// It may be out of date.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub old: bool,
    pub behind: Vec<Behind>,
}

/// The same for a page that has not read the records.
pub(crate) fn read(i: &Intake, now: Time) -> Result<Vec<Knows>> {
    if !i.has_insights()? {
        return Ok(Vec::new());
    }
    all(i, &i.records()?, now)
}

/// Every insight that stands now, the newest first.
pub(crate) fn all(i: &Intake, records: &[Event], now: Time) -> Result<Vec<Knows>> {
    let found = i.insights(records)?;
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let by_id: BTreeMap<&str, &Event> = records.iter().map(|e| (e.id.as_str(), e)).collect();
    let shown = |(id, insight): (String, Insight)| {
        let about = &i.profiles[&insight.about];
        let person = about.entity.kind.as_str().ends_with("/person");
        let with = insight.with.map(|id| End {
            name: i.profiles[&id].name.clone(),
            id,
        });
        let behind = insight.records.into_iter().filter_map(|c| {
            let mut source = citation::observed(by_id.get(c.record.as_str())?);
            // Every kind of record opens, not a message alone.
            source["record"] = json!(c.record);
            Some(Behind {
                words: c.excerpt,
                source,
            })
        });
        Knows {
            id,
            label: label(insight.topic, person, with.as_ref().map(|w| &*w.name)),
            topic: insight.topic,
            says: insight.says,
            short: insight.short,
            old: insight.topic.moves() && now.0 - insight.at.0 > FRESH.0,
            at: insight.at,
            behind: behind.collect(),
            name: about.name.clone(),
            about: insight.about,
            with,
        }
    };
    Ok(found.into_iter().map(shown).collect())
}

fn label(topic: Topic, person: bool, with: Option<&str>) -> String {
    match (topic, with) {
        (Topic::Role, _) => "Role".into(),
        (Topic::Focus, _) => "Focus now".into(),
        (Topic::Style, _) => "How they work".into(),
        (Topic::Cares, _) => "What they care about".into(),
        (Topic::Purpose, _) => "What it is for".into(),
        (Topic::State, _) => "Where it stands".into(),
        (Topic::Risk, _) => "What could stop it".into(),
        (Topic::Between, Some(with)) => format!("With {with}"),
        (Topic::Between, None) if person => "With you".into(),
        (Topic::Between, None) => "What it means for you".into(),
    }
}

/// Those for the card of `id`, in the order it reads: who or what it is, how it is with you,
/// then with others. One that starts from the other end is headed by that end.
pub(crate) fn card(all: &[Knows], id: &str) -> Vec<Knows> {
    let mut on: Vec<Knows> = all.iter().filter(|k| k.about == id).cloned().collect();
    on.extend(all.iter().filter_map(|k| {
        k.with.as_ref().filter(|w| w.id == id)?;
        Some(Knows {
            label: label(k.topic, true, Some(&k.name)),
            ..k.clone()
        })
    }));
    on.sort_by(|a, b| {
        let place = |k: &Knows| (k.topic, k.with.is_some());
        place(a).cmp(&place(b)).then(b.at.cmp(&a.at))
    });
    on
}

/// What `who` is after, beside what else is said of them, where an agent has read it.
pub(crate) fn with_focus(mut of: Value, all: &[Knows], who: &str) -> Value {
    if let Some(focus) = all
        .iter()
        .find(|k| k.about == who && k.topic == Topic::Focus)
    {
        of["focus"] = json!(focus);
    }
    of
}

/// What helps you answer somebody: first how they are with you, then what they are after and
/// how they work. What they do with others is on their card.
pub(crate) fn to_answer(all: &[Knows], id: &str) -> Vec<Knows> {
    let mut found = card(all, id);
    found.retain(|k| {
        matches!(k.topic, Topic::Focus | Topic::Style | Topic::Cares)
            || k.topic == Topic::Between && k.with.is_none()
    });
    found.sort_by_key(|k| k.topic != Topic::Between);
    found
}
