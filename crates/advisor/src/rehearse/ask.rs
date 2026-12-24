//! "Ask about" (Build 8; design §09 mock-up "Rehearse", §15 "What a pass unlocks": "“Ask
//! about” can cite past evidence in the app's voice"): a question about the person,
//! answered from their card and its evidence, with the rows it used.
//!
//! The card is the one a persona would be grounded on, from memory's persona builder
//! (package 3.3): active rows only, nothing dated at or after the question and nothing
//! recorded after it. The rows whose situation or behaviour shares a word with the
//! question are used, each with the records behind it, and so are the person's own
//! messages that bear on it and that no used row already cites. A question that asks only
//! when they last wrote or replied is answered with the date of their newest message.
//!
//! No model is asked, and the gate does not change the answer: it gives counts and dates
//! of what happened, the same in practice and with a pass, so it cannot imply a reaction
//! the gate withholds. A row's confidence is not shown, since it reads as a prediction.
//! Nothing is written.

use std::collections::{BTreeMap, BTreeSet};

use kernel::nouns::{EntityId, EventId, Time};
use memory::persona::Situation;
use memory::{BeliefOrigin, Memory, after_when};
use serde::{Deserialize, Serialize};
use store::Db;

use super::{Error, MAX_DRAFT, Result};

/// The card's budget for one question, in tokens.
const BUDGET: usize = 4_000;

/// Where a row of the card came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Drawn from records, which it cites.
    Records,
    /// You stated it.
    Stated,
}

/// A record the answer cites: when it happened, and its source, author and words when
/// they are stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub record: String,
    pub at: Time,
    pub source: Option<String>,
    pub from: Option<String>,
    pub text: Option<String>,
}

/// A row of the card the answer used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Used {
    pub belief: String,
    pub situation: String,
    pub behaviour: String,
    pub origin: Origin,
    /// Records for it, and against it.
    pub count: u32,
    pub against: u32,
    pub first: Time,
    pub last: Time,
    /// The row in the app's words.
    pub line: String,
    /// The records behind it, oldest first.
    pub records: Vec<Said>,
}

/// The answer to a question about a person.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub person: EntityId,
    pub question: String,
    pub as_of: Time,
    /// The answer in the app's own voice.
    pub answer: String,
    pub rows: Vec<Used>,
    /// The person's own messages that bear on the question, oldest first.
    pub words: Vec<Said>,
    /// When the question asks when they last wrote: the time of the newest message, which
    /// `words` holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Time>,
    /// When nothing answers the question: what the card has rows about.
    pub covers: Vec<String>,
    /// What the answer was read from.
    pub basis: String,
}

/// Words that say nothing about what is asked.
const PLAIN: &[&str] = &[
    "about", "after", "again", "also", "and", "any", "are", "been", "before", "but", "can",
    "could", "did", "does", "doing", "for", "from", "get", "gets", "had", "has", "have", "her",
    "hers", "him", "his", "how", "into", "its", "more", "most", "much", "not", "now", "off",
    "once", "our", "out", "over", "she", "should", "some", "take", "takes", "than", "that", "the",
    "their", "them", "then", "there", "these", "they", "this", "those", "too", "usually", "very",
    "was", "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will", "with",
    "would", "you", "your",
];

/// How a question asks for the latest of something, and for a message.
const LATEST: &[&str] = &["last", "latest", "newest", "recent", "recently"];
const WROTE: &[&str] = &[
    "answer",
    "answered",
    "contact",
    "email",
    "emailed",
    "hear",
    "heard",
    "mail",
    "message",
    "messaged",
    "reply",
    "replied",
    "respond",
    "responded",
    "send",
    "sent",
    "text",
    "texted",
    "time",
    "word",
    "write",
    "written",
    "wrote",
];

/// "When did Maya last reply?": it asks when, for the latest message, and names nothing
/// else. "When did Maya last reply about the invoice?" is about the invoice.
fn asks_when_last(question: &str, asked: &[String]) -> bool {
    let when = question
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.eq_ignore_ascii_case("when"));
    let any = |of: &[&str]| asked.iter().any(|w| of.contains(&w.as_str()));
    when && any(LATEST)
        && any(WROTE)
        && asked
            .iter()
            .all(|w| LATEST.contains(&w.as_str()) || WROTE.contains(&w.as_str()))
}

/// The words of a text that can tie it to a question: three letters or more, not plain,
/// and not the person's name.
fn content(text: &str, person: &EntityId) -> Vec<String> {
    let name = person.as_str().rsplit('/').next().unwrap_or("");
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !PLAIN.contains(&w.as_str()) && w != name)
        .collect()
}

/// Two words are one when they match, or one of four letters or more begins the other:
/// "date" and "dates", "slip" and "slipped".
fn alike(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short == long || (short.chars().count() >= 4 && long.starts_with(short))
}

fn bears(asked: &[String], text: &str, person: &EntityId) -> bool {
    content(text, person)
        .iter()
        .any(|w| asked.iter().any(|a| alike(a, w)))
}

/// Whether a text bears on a question about a person, by the rule the rows of the card are
/// chosen with.
pub fn bears_on(question: &str, text: &str, person: &EntityId) -> bool {
    bears(&content(question, person), text, person)
}

/// A day as the card shows it: `1 Oct 2026`.
fn day(t: Time) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let s = t.to_string();
    let month: usize = s[5..7].parse().unwrap_or(1);
    let d: u32 = s[8..10].parse().unwrap_or(1);
    format!("{d} {} {}", MONTHS[month.clamp(1, 12) - 1], &s[0..4])
}

fn many(n: usize, one: &str, more: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {more}")
    }
}

fn from_memory(e: memory::MemoryError) -> Error {
    match e {
        memory::MemoryError::Invalid(why) => Error::Invalid(why),
        memory::MemoryError::Refused(why) => Error::Refused(why),
        other => Error::Store(format!("memory: {other}")),
    }
}

/// Answer a question about `person`, called `name` on their card, from that card as of
/// `now`.
pub(super) fn ask(
    db: &Db,
    person: &EntityId,
    name: &str,
    question: &str,
    now: Time,
) -> Result<Asked> {
    let question = question.trim();
    if question.is_empty() {
        return Err(Error::Invalid(format!("ask a question about {name}")));
    }
    if question.len() > MAX_DRAFT {
        return Err(Error::Invalid(format!(
            "a question is at most {MAX_DRAFT} bytes"
        )));
    }
    let memory = Memory::open(db).map_err(from_memory)?;
    let card = memory
        .persona(&Situation {
            person: person.clone(),
            text: question.to_owned(),
            frame: now,
            budget: BUDGET,
            trust: BTreeMap::new(),
        })
        .map_err(from_memory)?;
    // Neither name of the person says what is asked about them.
    let named = content(name, person);
    let mut asked = content(question, person);
    asked.retain(|w| !named.contains(w));
    let newest = memory.last_written(person, now).map_err(from_memory)?;
    let as_said = |l: &memory::Line| Said {
        record: l.record.as_str().to_owned(),
        at: l.at,
        source: Some(l.source.as_str().to_owned()),
        from: Some(l.from.clone()),
        text: Some(l.text.clone()),
    };
    let basis = format!(
        "{name}'s card as of {}: its active rows and the records behind them, read from your \
         data folder. No model was asked.",
        day(now)
    );
    if let Some(l) = newest.as_ref().filter(|_| asks_when_last(question, &asked)) {
        return Ok(Asked {
            person: person.clone(),
            question: question.to_owned(),
            as_of: now,
            answer: format!("{name} last wrote on {}.", day(l.at)),
            rows: Vec::new(),
            words: vec![as_said(l)],
            last: Some(l.at),
            covers: Vec::new(),
            basis,
        });
    }

    // A record's words are read only if they were stored by now.
    let stored: BTreeMap<&EventId, Time> = card
        .drawn_from
        .iter()
        .map(|e| (&e.record, e.recorded_at))
        .collect();
    let said = |record: &EventId, at: Time| -> Result<Said> {
        let line = if stored.get(record).is_some_and(|r| *r <= now) {
            memory.record_text(record).map_err(from_memory)?
        } else {
            None
        };
        Ok(Said {
            record: record.as_str().to_owned(),
            at,
            source: line.as_ref().map(|l| l.source.as_str().to_owned()),
            from: line.as_ref().map(|l| l.from.clone()),
            text: line.map(|l| l.text),
        })
    };

    let mut rows = Vec::new();
    let mut cited: BTreeSet<EventId> = BTreeSet::new();
    for r in card
        .rows
        .iter()
        .filter(|r| bears(&asked, &r.situation, person) || bears(&asked, &r.behaviour, person))
    {
        let mut records = r.records.clone();
        records.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
        records.dedup_by(|a, b| a.0 == b.0);
        let origin = match r.origin {
            BeliefOrigin::Stated => Origin::Stated,
            BeliefOrigin::Inferred => Origin::Records,
        };
        // A stated row counts your word as one; here only records are counted.
        let count = match origin {
            Origin::Stated => r.count.saturating_sub(1),
            Origin::Records => r.count,
        };
        let counted = format!(
            "{} for, {} against, from {} to {}.",
            many(count as usize, "record", "records"),
            r.against,
            day(r.first),
            day(r.last)
        );
        let when = after_when(&r.situation);
        let line = match origin {
            Origin::Records => {
                format!("When {when}: {}. {counted}", r.behaviour)
            }
            Origin::Stated if count == 0 && r.against == 0 => format!(
                "You stated, on {}: when {when}, {}.",
                day(r.first),
                r.behaviour
            ),
            Origin::Stated => format!("You stated: when {when}, {}. {counted}", r.behaviour),
        };
        cited.extend(records.iter().map(|(id, _)| id.clone()));
        rows.push(Used {
            belief: r.belief.as_str().to_owned(),
            situation: r.situation.clone(),
            behaviour: r.behaviour.clone(),
            origin,
            count,
            against: r.against,
            first: r.first,
            last: r.last,
            line,
            records: records
                .iter()
                .map(|(id, at)| said(id, *at))
                .collect::<Result<_>>()?,
        });
    }
    let words: Vec<Said> = card
        .words
        .iter()
        .filter(|l| !cited.contains(&l.record) && bears(&asked, &l.text, person))
        .map(as_said)
        .collect();

    let mut covers: Vec<String> = Vec::new();
    let answer = if rows.is_empty() && words.is_empty() {
        covers = card
            .rows
            .iter()
            .map(|r| r.situation.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // Up to two questions that it does answer.
        let last = newest.map(|_| format!("When did {name} last write?"));
        let rows = covers
            .iter()
            .filter(|s| bears(&content(s, person), s, person))
            .map(|s| format!("What about when {}?", after_when(s).trim_end_matches('.')));
        let can: Vec<String> = last
            .into_iter()
            .chain(rows)
            .take(2)
            .map(|q| format!("“{q}”"))
            .collect();
        let none = if covers.is_empty() {
            ": the card has no rows yet"
        } else {
            ""
        };
        let mut answer = format!("Nothing on {name}'s card answers that{none}.");
        if !can.is_empty() {
            answer.push_str(&format!(" You can ask {}", can.join(" or ")));
        }
        answer
    } else {
        let mut found = Vec::new();
        if !rows.is_empty() {
            found.push(many(rows.len(), "row of the card", "rows of the card"));
        }
        if !words.is_empty() {
            found.push(many(
                words.len(),
                &format!("message {name} wrote"),
                &format!("messages {name} wrote"),
            ));
        }
        let verb = if rows.len() + words.len() == 1 {
            "bears"
        } else {
            "bear"
        };
        format!(
            "From your records about {name}, as of {}: {} {verb} on that. Counts and dates \
             are of what happened, as recorded.",
            day(now),
            found.join(" and ")
        )
    };
    Ok(Asked {
        person: person.clone(),
        question: question.to_owned(),
        as_of: now,
        answer,
        rows,
        words,
        last: None,
        covers,
        basis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_ties_to_a_text_by_its_own_words_not_plain_ones_or_the_name() {
        let ann = EntityId::new("ann");
        let asked = content("How does Ann take it when a date slips?", &ann);
        assert_eq!(asked, ["date", "slips"]);
        assert!(bears(&asked, "a date slips", &ann));
        assert!(bears(&asked, "Send me the range of dates", &ann));
        assert!(bears(
            &content("Has she slipped before?", &ann),
            "a slip",
            &ann
        ));
        assert!(!bears(
            &asked,
            "Ann takes it when the review is moved",
            &ann
        ));
        assert!(!bears(&content("Ann?", &ann), "Ann wrote this", &ann));
    }

    #[test]
    fn a_question_about_the_latest_message_names_nothing_else() {
        let maya = EntityId::new("maya");
        let last = |q: &str| asks_when_last(q, &content(q, &maya));
        for q in [
            "When did Maya last reply?",
            "When did she last write to me?",
            "When was Maya's latest message?",
            "When did I last hear from her?",
            "When was the last time Maya wrote?",
        ] {
            assert!(last(q), "{q}");
        }
        for q in [
            "When did Maya last reply about the invoice?",
            "What did Maya last write?",
            "When does Maya reply?",
            "When did the draft last change?",
        ] {
            assert!(!last(q), "{q}");
        }
    }
}
