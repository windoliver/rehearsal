//! Extractive fallback. Within a section, prefer numbered exercises, then marked
//! statements, actions and measures. Keep the supporting words separate.
use super::Kind;
use super::guide::{Role, Section};
use serde::Deserialize;

pub const PER_SECTION: usize = 7;
pub const PER_GUIDE: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub chapter: Option<String>,
    pub section: Option<String>,
    pub passage: String,
    pub kind: Kind,
    pub text: String,
}

fn resolution(text: &str) -> bool {
    ["yes if ", "resolve yes if ", "resolution: ", "resolved by "]
        .iter()
        .any(|prefix| {
            text.get(..prefix.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        })
}

fn passages(text: &str) -> impl Iterator<Item = &str> {
    let mut start = 0;
    text.char_indices().filter_map(move |(i, c)| {
        let end = i + c.len_utf8();
        // Keep a question with its explicit settlement rule.
        if c == '?' && resolution(text[end..].trim_start_matches(' ')) {
            return None;
        }
        if end == text.len()
            || c == '\n'
            || (matches!(c, '.' | '!' | '?') && text[end..].starts_with(char::is_whitespace))
        {
            let line = text[start..end].trim();
            start = end;
            return (!line.is_empty()).then_some(line);
        }
        None
    })
}

/// Look for an observable quantity or a way to settle the question. A
/// "Measure" label alone is insufficient, including on agent interpretations.
pub(super) fn measurable(text: &str) -> bool {
    let lower = text.trim().to_lowercase();
    let mut words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty());
    let first = words.clone().next().unwrap_or("");
    let contains = |phrases: &[&str]| phrases.iter().any(|p| lower.contains(p));
    if lower.contains('?') {
        if contains(&[
            "how do you",
            "how would",
            "what would",
            "which answer",
            "quiz:",
            "self-check:",
        ]) {
            return false;
        }
        if lower
            .split_once('?')
            .is_some_and(|(_, rule)| resolution(rule.trim_start()))
        {
            return true;
        }
    }
    let quantity = (matches!(first, "count" | "conte") && words.clone().nth(1).is_some())
        || words.clone().any(|w| {
            matches!(
                w,
                "duration"
                    | "delay"
                    | "latency"
                    | "rate"
                    | "total"
                    | "percentage"
                    | "frequency"
                    | "fraction"
                    | "atraso"
            )
        })
        || contains(&[
            "how many ",
            "how long ",
            "number of ",
            "what share ",
            "%",
            "quanto tempo ",
            "quantos ",
            "quantas ",
        ]);
    if quantity {
        return true;
    }
    if matches!(first, "why" | "which" | "what") {
        return false;
    }
    let deadline = contains(&[
        " within ",
        " before ",
        " by ",
        " no later than ",
        " yes if ",
        " at least ",
        " at most ",
        " fewer than ",
        " até ",
    ]);
    // A bare unit in a question such as "Do you remember the first day?"
    // is different from a quantity such as "Days to reply?".
    let unit = |w: &str| {
        matches!(
            w,
            "second"
                | "seconds"
                | "minute"
                | "minutes"
                | "hour"
                | "hours"
                | "day"
                | "days"
                | "weeks"
                | "time"
                | "tempo"
                | "prazo"
                | "hora"
                | "horas"
                | "dias"
        )
    };
    deadline || unit(first) || (!lower.contains('?') && words.any(unit))
}

fn point(passage: &str, body: &str) -> Option<Point> {
    let (mut kind, text) = classify(body);
    if text.is_empty() {
        return None;
    }
    if kind == Kind::Measure && !measurable(text) {
        if text.contains('?') {
            return None;
        }
        kind = Kind::Claim;
    }
    Some(Point {
        chapter: None,
        section: None,
        passage: passage.into(),
        kind,
        text: text.into(),
    })
}

// Explicit headings take precedence over sentence cues. Unmarked prose is
// a draft claim, never an instruction to execute.
fn classify(line: &str) -> (Kind, &str) {
    if let Some((label, body)) = line.split_once(':') {
        let kind = match label.trim().to_ascii_lowercase().as_str() {
            "claim" => Some(Kind::Claim),
            "move" => Some(Kind::Move),
            "measure" => Some(Kind::Measure),
            "cue" => Some(Kind::Cue),
            _ => None,
        };
        if let Some(k) = kind {
            return (k, body.trim());
        }
    }
    let word = line
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let kind = match word.as_str() {
        "when" | "if" | "whenever" | "quando" | "se" => Kind::Cue,
        "track" | "count" | "measure" | "observe" | "record" | "anote" | "registre" | "meça"
        | "conte" => Kind::Measure,
        "ask" | "offer" | "give" | "try" | "start" | "avoid" | "tell" | "send" | "share"
        | "peça" | "escolha" | "faça" | "preencha" | "passe" | "fique" | "pergunte" => Kind::Move,
        _ if line.contains('?') => Kind::Measure,
        _ => Kind::Claim,
    };
    (kind, line)
}

fn exercise(line: &str) -> Option<Point> {
    let (word, rest) = line.split_once(char::is_whitespace)?;
    if !matches!(
        word.to_ascii_lowercase().as_str(),
        "day" | "dia" | "step" | "passo"
    ) {
        return None;
    }
    let rest = rest.trim_start();
    let tail = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if tail.len() == rest.len() || tail.is_empty() {
        return None;
    }
    // "Day 1, the audit. Track ..." or "Step 2: Ask ...".
    let body = if tail.starts_with(',') {
        tail.split_once('.')?.1.trim()
    } else {
        tail.trim_start_matches(['.', ':', '-', '–', '—', ')', ' '])
    };
    if line.chars().count() > 700 {
        return None;
    }
    point(line, body)
}

/// The points of one section, best first. A quiz, front matter and labels give none. In
/// a section on how to do something, each list item is one step.
pub fn extract(section: &Section) -> Vec<Point> {
    if section.quiz() || section.front {
        return Vec::new();
    }
    let lines: Vec<(Role, &str)> = section
        .lines()
        .filter(|(role, _)| *role != Role::Label)
        .collect();
    let exercises: Vec<_> = lines
        .iter()
        .map(|(_, line)| line.trim())
        .filter_map(exercise)
        .take(PER_SECTION)
        .collect();
    if exercises.len() >= 2 {
        return exercises;
    }
    let procedure = section.procedure();
    let candidates = lines.into_iter().flat_map(|(role, line)| {
        let step = procedure && role == Role::Item && line.chars().count() <= 700;
        let passages: Box<dyn Iterator<Item = &str>> = if step {
            Box::new(std::iter::once(line))
        } else {
            Box::new(passages(line))
        };
        passages.map(move |s| (step, s))
    });
    let mut best: Vec<(u8, usize, Point)> = Vec::new();
    for (index, (step, s)) in candidates.enumerate() {
        if s.chars().take(701).count() > 700 || best.iter().any(|(_, _, prev)| prev.passage == s) {
            continue;
        }
        let Some(mut p) = point(s, s) else { continue };
        if step && p.kind == Kind::Claim && p.text == s {
            p.kind = Kind::Move;
        }
        let priority = if p.text != s {
            0
        } else if p.kind != Kind::Claim {
            1
        } else {
            2
        };
        best.push((priority, index, p));
        best.sort_by_key(|(rank, i, _)| (*rank, *i));
        best.truncate(PER_SECTION);
        if best.len() == PER_SECTION && best.last().unwrap().0 == 0 {
            break;
        }
    }
    // Drafting takes them in this order; the review shows them in the document's order.
    best.into_iter().map(|(_, _, p)| p).collect()
}
