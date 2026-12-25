//! Your options and your question, from the words of a decision you describe (issue
//! #266). "Should I ask him for it today or wait?" names two options. Each is matched to
//! the pack choice that does what it says, and keeps your words as its label; one that
//! matches none, or the same choice as an earlier one, is not played, and a sentence says
//! why. What you wrote you want to predict is matched to the question a rule can settle,
//! or the nearest one is named.
//!
//! Rules only: no model reads your words, and nothing in them is followed as an
//! instruction.

use std::collections::BTreeMap;

use kernel::engine::World;
use kernel::nouns::{Change, ChoiceTemplateId, EntityId, QuestionTemplateId};
use kernel::questions::AnswerShape;
use kernel::schema::ChoiceTemplate;
use serde::{Deserialize, Serialize};

use super::choices::{Drafted, asks_first};

/// An option your words name that is not among the choices, and why, in one sentence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unplayed {
    /// Your words for it.
    pub said: String,
    pub why: String,
    /// The choice it was played as, when another option of yours is the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<ChoiceTemplateId>,
}

/// What you wrote you want to predict, and the question that answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Predict {
    /// Your words.
    pub text: String,
    /// The question a rule settles that asks the same: the choices are ranked on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<QuestionTemplateId>,
    /// When no rule can answer it: the nearest question one can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest: Option<QuestionTemplateId>,
    /// When no rule can answer it: that, and the nearest question, in one sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The options read from your words: which choice each was matched to, and those that
/// could not be played.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// The choices your options were matched to, in your order, with your label for each.
    pub matched: Vec<(ChoiceTemplateId, String)>,
    pub unplayed: Vec<Unplayed>,
}

impl Options {
    /// The choices to draft: yours first, in your order, then the two the design always
    /// lists ("do nothing" and "ask for information first") when yours are not them. With
    /// none of yours matched, the pack's own list.
    pub fn ids(&self, world: &World, pack: &[ChoiceTemplateId]) -> Vec<ChoiceTemplateId> {
        if self.matched.is_empty() {
            return pack.to_vec();
        }
        let templates = templates(world, pack);
        let mut ids: Vec<ChoiceTemplateId> = self.matched.iter().map(|(c, _)| c.clone()).collect();
        for always in [nothing(&templates), ask(&templates)].into_iter().flatten() {
            if !ids.contains(&always.choice) {
                ids.push(always.choice.clone());
            }
        }
        ids
    }

    /// Your label for a choice, when one of your options was matched to it.
    pub fn said(&self) -> BTreeMap<ChoiceTemplateId, String> {
        self.matched.iter().cloned().collect()
    }
}

/// Words that start an option that waits.
const WAIT: &[&str] = &[
    "wait", "hold", "leave", "skip", "pause", "nothing", "not", "don't", "dont", "never",
];
/// Words that start an option that writes to them.
const WRITE: &[&str] = &[
    "ask", "send", "remind", "chase", "nudge", "ping", "email", "e-mail", "mail", "message",
    "text", "call", "phone", "write", "tell", "follow", "request", "push", "reply", "answer",
    "propose", "contact", "reach", "invite", "raise", "escalate",
];
/// Words that start an option that finds something out first.
const FIND_OUT: &[&str] = &["ask", "check", "consult", "find", "sound"];
/// With one of `FIND_OUT`, words that say it asks for a view or a fact.
const ABOUT: &[&str] = &[
    "what", "whether", "if", "how", "why", "which", "when", "about", "first", "think",
    "thinks", "opinion", "view", "views", "thoughts", "out", "with",
];
/// Verbs that undo each other: an option led by one is never a choice led by the other.
const OPPOSITES: &[(&[&str], &[&str])] = &[
    (
        &["cut", "drop", "reduce", "trim", "shrink", "remove", "lower"],
        &["keep", "hold", "retain", "maintain", "add", "raise", "increase"],
    ),
    (&["stop", "cancel", "end", "abandon"], &["start", "begin", "continue"]),
];
/// Words that stand for the person or the thing, left out of a label.
const STANDS_FOR: &[&str] = &["him", "them", "it"];
/// Words that tie a left-out word to the option: "for it", "to him".
const TIES: &[&str] = &["for", "about", "on", "to", "with", "of", "from"];
/// After "her", words that show it stands for her and owns nothing: "ask her today".
const AFTER_HER: &[&str] = &[
    "for", "about", "to", "on", "with", "if", "whether", "again", "today", "tomorrow", "now",
    "later", "first", "next", "this", "back", "soon",
];
/// What opens a decision between options, before the first.
const LEADS: &[&[&str]] = &[
    &["should", "i"],
    &["should", "we"],
    &["shall", "i"],
    &["shall", "we"],
    &["do", "i"],
    &["do", "we"],
    &["whether", "to"],
    &["whether", "i", "should"],
    &["whether", "we", "should"],
];
/// Words before an option that join it to the others, not what it does.
const JOINS: &[&str] = &[
    "or", "and", "just", "simply", "rather", "instead", "maybe", "perhaps", "i", "we", "should",
    "shall", "could", "can", "might", "would", "will",
];
/// Words a question and a template share without saying what is asked.
const FILLER: &[&str] = &[
    "will", "would", "do", "does", "did", "is", "are", "was", "were", "be", "been", "has",
    "have", "had", "can", "could", "should", "the", "a", "an", "by", "to", "of", "in", "on",
    "at", "for", "with", "from", "within", "what", "how", "when", "until", "take", "takes",
    "their", "they", "them", "he", "she", "him", "her", "his", "it", "its", "i", "me", "my",
    "we", "our", "us", "you", "your", "any", "this", "that", "there", "and", "or", "if",
    "whether", "than", "get", "gets", "long",
];

/// The options a decision names, in your words: "ask him for it today" and "wait".
/// Two to four, or none.
pub fn options(words: &str) -> Vec<String> {
    for sentence in words.split(['.', '!', '?', ';', '\n']) {
        let tokens: Vec<&str> = sentence.split_whitespace().collect();
        let lower: Vec<String> = tokens.iter().map(|t| bare(t)).collect();
        let Some(start) = (0..lower.len()).find_map(|i| {
            LEADS
                .iter()
                .find(|lead| lower[i..].starts_with_words(lead))
                .map(|lead| i + lead.len())
        }) else {
            continue;
        };
        let rest = tokens[start..].join(" ");
        let found: Vec<String> = rest
            .split(',')
            .flat_map(|part| part.split(" or "))
            .map(option)
            .filter(|o| !o.is_empty())
            .collect();
        // "ask Maya or Dan" names people, not what to do.
        let named = found.iter().skip(1).any(|o| o.starts_with(char::is_uppercase));
        if (2..=4).contains(&found.len()) && !named && rest.contains(" or ") {
            return found;
        }
    }
    Vec::new()
}

/// One option, without the words that join it to the others.
fn option(part: &str) -> String {
    let mut words: Vec<&str> = part.split_whitespace().collect();
    // "or should I just wait", "or I could wait": "wait".
    while words.first().is_some_and(|w| JOINS.contains(&bare(w).as_str())) {
        words.remove(0);
    }
    words
        .join(" ")
        .trim_end_matches(|c: char| !c.is_alphanumeric())
        .to_owned()
}

/// Your option as a label: its words without those that stand for the person or the
/// thing, which the decision already names. "ask him for it today" is "Ask today". A
/// label of one word keeps them: "remind him" stays "Remind him".
pub fn label(option: &str) -> String {
    let words: Vec<&str> = option.split_whitespace().collect();
    let lower: Vec<String> = words.iter().map(|w| bare(w)).collect();
    let stands_for = |i: usize| {
        let w = lower[i].as_str();
        STANDS_FOR.contains(&w)
            || (w == "her" && lower.get(i + 1).is_none_or(|n| AFTER_HER.contains(&n.as_str())))
    };
    let mut kept = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if TIES.contains(&lower[i].as_str()) && i + 1 < words.len() && stands_for(i + 1) {
            i += 2;
        } else if stands_for(i) {
            i += 1;
        } else {
            kept.push(words[i]);
            i += 1;
        }
    }
    let short = if kept.len() >= 2 { kept } else { words };
    capital(&short.join(" "))
}

/// Match each option to one of `pack`, the choices for `subject`'s kind.
pub fn read(world: &World, subject: &EntityId, pack: &[ChoiceTemplateId], words: &str) -> Options {
    let mut out = Options::default();
    let templates = templates(world, pack);
    let kind = world
        .entities
        .get(subject)
        .map(|e| e.kind.as_str().rsplit('/').next().unwrap_or_default().replace('_', " "))
        .unwrap_or_default();
    for said in options(words) {
        let label = label(&said);
        match matched(&templates, &said) {
            None => out.unplayed.push(Unplayed {
                why: format!(
                    "“{label}” could not be played: no choice for {} {kind} does that.",
                    article(&kind)
                ),
                said: label,
                same_as: None,
            }),
            Some(c) => match out.matched.iter().find(|(id, _)| *id == c.choice) {
                Some((_, first)) => out.unplayed.push(Unplayed {
                    why: format!(
                        "“{label}” could not be played: it is the same choice as “{first}”, {}.",
                        c.about.trim()
                    ),
                    said: label,
                    same_as: Some(c.choice.clone()),
                }),
                None => out.matched.push((c.choice.clone(), label)),
            },
        }
    }
    out
}

/// The choice an option does: wait, find out first, write to them, or the one whose own
/// words it shares most. None when nothing fits, or two fit as well.
fn matched<'t>(templates: &[&'t ChoiceTemplate], said: &str) -> Option<&'t ChoiceTemplate> {
    let lower: Vec<String> = said.split_whitespace().map(bare).collect();
    let first = lower.first()?.as_str();
    let starts = |phrase: &[&str]| lower.starts_with_words(phrase);
    let waits = WAIT.contains(&first)
        || [
            &["do", "nothing"][..],
            &["do", "not"],
            &["sit", "tight"],
            &["say", "nothing"],
            &["keep", "quiet"],
            &["stay", "quiet"],
        ]
        .iter()
        .any(|p| starts(p))
        || (first == "give" && lower.iter().any(|w| w == "time"));
    if waits {
        return nothing(templates);
    }
    if let Some(named) = named(templates, &lower) {
        return Some(named);
    }
    if FIND_OUT.contains(&first) && lower[1..].iter().any(|w| ABOUT.contains(&w.as_str())) {
        return ask(templates);
    }
    if WRITE.contains(&first) {
        let writes: Vec<&'t ChoiceTemplate> = templates
            .iter()
            .copied()
            .filter(|c| matches!(c.change, Change::Inject(_)) && !asks_first(c))
            .collect();
        if let [one] = writes.as_slice() {
            return Some(one);
        }
        return best(writes, &lower);
    }
    let led = |c: &&ChoiceTemplate| c.about.split_whitespace().next().unwrap_or_default().to_owned();
    best(templates.iter().copied().filter(|c| !opposite(first, &led(c))).collect(), &lower)
}

/// The choice whose own words name the option: its verb and at least one more word, as
/// "ask its owner" names "ask its owner where it stands" (issue 275). None when no choice
/// does, or two do as well.
fn named<'t>(templates: &[&'t ChoiceTemplate], said: &[String]) -> Option<&'t ChoiceTemplate> {
    let first = said.first()?;
    if FILLER.contains(&first.as_str()) {
        return None;
    }
    let verb = stem(first);
    let theirs = |c: &ChoiceTemplate| content(c.about.split_whitespace());
    let words = content(said.iter().map(String::as_str));
    let with_verb = templates.iter().copied().filter(|c| theirs(c).contains(&verb)).collect();
    best(with_verb, said).filter(|c| words.iter().filter(|w| theirs(c).contains(w)).count() >= 2)
}

/// Whether two verbs undo each other: cutting scope is never keeping it (issue 275).
fn opposite(a: &str, b: &str) -> bool {
    let (a, b) = (bare(a), bare(b));
    OPPOSITES.iter().any(|(one, other)| {
        (one.contains(&a.as_str()) && other.contains(&b.as_str()))
            || (other.contains(&a.as_str()) && one.contains(&b.as_str()))
    })
}

/// The one choice whose own words share most with `said`, when one shares any.
fn best<'t>(among: Vec<&'t ChoiceTemplate>, said: &[String]) -> Option<&'t ChoiceTemplate> {
    let said = content(said.iter().map(String::as_str));
    let mut scored: Vec<(usize, &'t ChoiceTemplate)> = among
        .into_iter()
        .map(|c| {
            let theirs = content(c.about.split_whitespace());
            (said.iter().filter(|w| theirs.contains(w)).count(), c)
        })
        .filter(|(n, _)| *n > 0)
        .collect();
    scored.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    match scored.as_slice() {
        [(n, c), rest @ ..] if rest.first().is_none_or(|(m, _)| m < n) => Some(c),
        _ => None,
    }
}

/// What you want to predict, matched to the questions the drafted choices forecast. A
/// rule answers it when a question every played choice forecasts, settled by a rule,
/// asks the same in other words. Then the choices are ranked on that question's "yes",
/// or its first outcome, and the weights to rank on are returned.
pub fn predict(
    world: &World,
    subject: &EntityId,
    drafted: &[Drafted],
    text: &str,
) -> (Predict, Option<BTreeMap<String, f64>>) {
    let text = text.trim().to_owned();
    let names: Vec<String> = world
        .entities
        .get(subject)
        .into_iter()
        .flat_map(|e| std::iter::once(e.id.as_str()).chain(e.keys.values().map(String::as_str)))
        .flat_map(|k| k.split(|c: char| !c.is_alphanumeric()))
        .map(str::to_lowercase)
        .collect();
    // Their name says who, not what is asked.
    let yours = content(text.split_whitespace().filter(|w| !names.contains(&bare(w))));
    let played: Vec<&Drafted> = drafted.iter().filter(|c| c.forecast().next().is_some()).collect();
    let settled = |q: &QuestionTemplateId| {
        world
            .schema
            .questions
            .get(q)
            .filter(|t| t.settle.is_some() && !t.text.trim().is_empty())
    };
    // Those every played choice forecasts first: one of them can be the lead.
    let mut order: Vec<&QuestionTemplateId> = Vec::new();
    for c in &played {
        for q in c.forecast() {
            if !order.contains(&q) && settled(q).is_some() {
                order.push(q);
            }
        }
    }
    let shared = |q: &QuestionTemplateId| played.iter().all(|c| c.forecast().any(|f| f == q));
    order.sort_by_key(|q| !shared(q));
    let words = |q: &QuestionTemplateId| content(settled(q).map_or("", |t| t.text.as_str()).split_whitespace());

    // "Will they reply?" ranks on "yes".
    let answers = order.iter().find_map(|q| {
        let Some(AnswerShape::Outcomes(outcomes)) = settled(q).map(|t| &t.answer) else {
            return None;
        };
        let outcome = outcomes.iter().find(|n| *n == "yes").or(outcomes.first())?;
        (shared(q) && !yours.is_empty() && same(&words(q), &yours)).then_some((*q, outcome))
    });
    if let Some((q, outcome)) = answers {
        let weights = BTreeMap::from([(format!("{q}/{outcome}"), 1.0)]);
        return (
            Predict {
                text,
                answered_by: Some(q.clone()),
                nearest: None,
                why: None,
            },
            Some(weights),
        );
    }
    let nearest = order
        .iter()
        .enumerate()
        .max_by_key(|(i, q)| {
            let theirs = words(q);
            (yours.iter().filter(|w| theirs.contains(w)).count(), std::cmp::Reverse(*i))
        })
        .map(|(_, q)| (*q).clone());
    let quoted = format!(
        "“{text}”{}",
        if text.ends_with(['?', '.', '!']) { "" } else { "." }
    );
    let why = match nearest.as_ref().and_then(|q| settled(q)) {
        Some(t) => format!(
            "No rule can answer {quoted} The nearest question it can answer is “{}”",
            capital(t.text.trim())
        ),
        None => format!("No rule can answer {quoted} No choice here opens a question a rule can answer."),
    };
    (
        Predict {
            text,
            answered_by: None,
            nearest,
            why: Some(why),
        },
        None,
    )
}

/// Whether two sets of words are the same.
fn same(a: &[String], b: &[String]) -> bool {
    a.iter().all(|w| b.contains(w)) && b.iter().all(|w| a.contains(w))
}

/// The words that say what is meant, each in one form: "replies" and "answered" are
/// "reply", "days" is "day".
fn content<'w>(words: impl Iterator<Item = &'w str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words.map(bare).filter(|w| !w.is_empty() && !FILLER.contains(&w.as_str())) {
        let w = stem(&w);
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

fn stem(w: &str) -> String {
    let w = match w {
        "answer" | "answers" | "answered" | "answering" | "respond" | "responds"
        | "responded" | "response" => "reply",
        _ => w,
    };
    let n = w.chars().count();
    if n > 4 && (w.ends_with("ies") || w.ends_with("ied")) {
        return format!("{}y", &w[..w.len() - 3]);
    }
    for end in ["ing", "ed", "s"] {
        if n > end.len() + 2 && w.ends_with(end) && !w.ends_with("ss") {
            return w[..w.len() - end.len()].to_owned();
        }
    }
    w.to_owned()
}

/// A word in lower case, without the marks around it.
fn bare(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
        .replace('’', "'")
        .to_lowercase()
}

fn capital(words: &str) -> String {
    let mut chars = words.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }
}

fn templates<'w>(world: &'w World, ids: &[ChoiceTemplateId]) -> Vec<&'w ChoiceTemplate> {
    ids.iter().filter_map(|id| world.schema.choices.get(id)).collect()
}

/// The "do nothing" choice, as drafting picks it: one with no change that opens a
/// question, or else any with no change.
fn nothing<'t>(templates: &[&'t ChoiceTemplate]) -> Option<&'t ChoiceTemplate> {
    templates
        .iter()
        .find(|c| c.change == Change::Nothing && !c.opens.is_empty())
        .or_else(|| templates.iter().find(|c| c.change == Change::Nothing))
        .copied()
}

/// The "ask for information first" choice.
fn ask<'t>(templates: &[&'t ChoiceTemplate]) -> Option<&'t ChoiceTemplate> {
    templates.iter().find(|c| asks_first(c)).copied()
}

trait Words {
    fn starts_with_words(&self, phrase: &[&str]) -> bool;
}

impl Words for [String] {
    fn starts_with_words(&self, phrase: &[&str]) -> bool {
        self.len() >= phrase.len() && self.iter().zip(phrase).all(|(a, b)| a == b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_options_in_your_words_and_their_labels() {
        let found = options("Should I ask him for it today or wait?");
        assert_eq!(found, ["ask him for it today", "wait"]);
        let labels: Vec<String> = found.iter().map(|o| label(o)).collect();
        assert_eq!(labels, ["Ask today", "Wait"]);
    }

    #[test]
    fn options_are_read_after_the_words_that_open_a_decision() {
        assert_eq!(
            options("I met Dan. I'm not sure whether to call him tomorrow, email him tonight or just wait."),
            ["call him tomorrow", "email him tonight", "wait"]
        );
        assert_eq!(options("Should I ask him today, or should I wait until Friday?"), ["ask him today", "wait until Friday"]);
        assert_eq!(options("Should I chase Dan now or I could just wait?"), ["chase Dan now", "wait"]);
        // No "or": one thing to decide, not options.
        assert!(options("Should I ask Maya to look at section two today?").is_empty());
        // People to ask are not options of what to do.
        assert!(options("Should I ask Maya or Dan?").is_empty());
        assert!(options("Is the report late or early?").is_empty());
    }

    #[test]
    fn a_label_keeps_a_word_that_owns_something_and_a_lone_verb_its_object() {
        assert_eq!(label("remind him"), "Remind him");
        assert_eq!(label("ask her manager today"), "Ask her manager today");
        assert_eq!(label("ask her today"), "Ask today");
        assert_eq!(label("wait for it"), "Wait for it");
    }

    #[test]
    fn a_question_is_compared_by_what_it_asks() {
        let w = |s: &str| content(s.split_whitespace());
        let template = w("do they reply within two days?");
        assert!(same(&template, &w("Will he reply within two days?")));
        assert!(same(&template, &w("Will they answer within two days?")));
        assert!(!same(&template, &w("Will he reply?")));
        assert!(!same(&template, &w("Will the test report arrive by Friday?")));
    }
}
