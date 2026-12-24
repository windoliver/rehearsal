//! Extractive fallback. Within a section, prefer numbered exercises, then whole methods,
//! marked statements, actions and measures. Keep the supporting words separate.
use super::Kind;
use super::guide::{Role, Section};
use super::stance::{self, Stance};
use serde::Deserialize;
use std::collections::HashSet;

pub const PER_SECTION: usize = 7;
pub const PER_GUIDE: usize = 200;
/// The most characters of one point, and of the passage it comes from.
const LONGEST: usize = 700;

/// How soon a point is drafted when a guide has more than one pass takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Worth {
    /// What to do: a method, a step, a reminder or a statement the guide marks.
    Do,
    /// What the guide says about it.
    Idea,
    /// Examples, evidence, practice and sources, and how to answer a foul move.
    Background,
}

/// What a short label says of the words after it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Says {
    /// The steps to take.
    Steps,
    /// The steps against a move somebody else makes.
    Answer,
    /// Words to use.
    Words,
    /// What not to do.
    Avoid,
    /// The one line to keep.
    Remember,
    /// Who and where, or a claim the guide is about to check.
    Scene,
    /// An example, up to the next item of a list.
    Example,
    /// One side of a comparison, often how not to do it, up to the next label.
    Compared,
}

const LABELS: &[(&str, Says)] = &[
    ("what to do", Says::Steps),
    ("what helps", Says::Steps),
    ("do this", Says::Steps),
    ("the steps", Says::Steps),
    ("steps", Says::Steps),
    ("the defence", Says::Answer),
    ("the defense", Says::Answer),
    ("words you can use", Says::Words),
    ("words to use", Says::Words),
    ("what to say", Says::Words),
    ("you can say", Says::Words),
    ("what to avoid", Says::Avoid),
    ("the trap", Says::Avoid),
    ("avoid", Says::Avoid),
    ("remember", Says::Remember),
    ("the situation", Says::Scene),
    ("what is going on", Says::Scene),
    ("what it looks like", Says::Scene),
    ("the claim", Says::Scene),
    ("worked example", Says::Example),
    ("fictional example", Says::Example),
    ("example", Says::Example),
    ("the weak version", Says::Compared),
    ("the strong version", Says::Compared),
    ("the naive version", Says::Compared),
    ("the skilled version", Says::Compared),
    ("before", Says::Compared),
    ("after", Says::Compared),
];

/// The label a line starts with, and what the line says after it. "The trap. Waiting for
/// them." has one, and "Remember to call." has none.
fn labelled(line: &str) -> Option<(Says, &str)> {
    LABELS.iter().find_map(|(label, says)| {
        let start = line.get(..label.len())?;
        let rest = &line[label.len()..];
        let after = rest.strip_prefix([':', '.']).unwrap_or(rest);
        let ends = rest.is_empty()
            || (after.len() < rest.len()
                && (after.is_empty() || after.starts_with(char::is_whitespace)));
        (ends && start.eq_ignore_ascii_case(label)).then(|| (*says, after.trim_start()))
    })
}

/// Whether a text is a label and nothing else, as "What to do." is.
pub(super) fn is_label(text: &str) -> bool {
    labelled(text.trim()).is_some_and(|(_, after)| after.is_empty())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub chapter: Option<String>,
    pub section: Option<String>,
    pub passage: String,
    pub kind: Kind,
    pub text: String,
    /// What it speaks for or against. Without it, the plain words of an instruction say.
    #[serde(default)]
    pub stance: Option<Stance>,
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
        stance: None,
        text: text.into(),
    })
}

/// A sentence that only sets up an example: "Suppose two lamps go out."
fn supposes(line: &str) -> bool {
    line.get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("suppose "))
}

/// A sentence about the guide itself, such as "Use Next to read in order." or "Each source
/// was read for this chapter." It is for the reader of the guide, so it is not guidance.
fn direction(line: &str) -> bool {
    let words: Vec<&str> = line
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let at = |n: usize| lower.get(n).map_or("", String::as_str);
    let whole = |w: &str| matches!(w, "guide" | "page" | "chapter" | "book" | "handbook");
    let piece = |w: &str| matches!(w, "chapter" | "section" | "part" | "page");
    let shows = |w: &str| {
        matches!(
            w,
            "answers"
                | "carries"
                | "contains"
                | "covers"
                | "ends"
                | "opens"
                | "says"
                | "starts"
                | "explains"
                | "shows"
                | "lists"
                | "gives"
                | "describes"
                | "collects"
                | "tells"
                | "has"
                | "is"
                | "helps"
        )
    };
    // Anywhere in the sentence: "this chapter", a chapter by its title, or what a chapter
    // of the guide does.
    let itself = lower.windows(2).any(|w| {
        (w[0] == "this" && matches!(&*w[1], "chapter" | "guide" | "section" | "handbook"))
            || (w[0] == "chapter" && shows(&w[1]))
    });
    if itself || line.contains("chapter “") || line.contains("chapter \"") {
        return true;
    }
    match at(0) {
        "this" | "each" | "every" => {
            (at(0) == "this" && whole(at(1))) || (piece(at(1)) && shows(at(2)))
        }
        "in" | "after" | "before" => at(1) == "this" && (whole(at(2)) || piece(at(2))),
        // A control named on the page: "Use Next", "Click Contents".
        "use" | "click" | "tap" | "press" | "select" | "choose" | "open"
            if words.get(1).is_some_and(|w| {
                matches!(
                    *w,
                    "Next" | "Previous" | "Back" | "Contents" | "Menu" | "Search" | "Print"
                )
            }) =>
        {
            true
        }
        "use" | "click" | "tap" | "press" | "select" | "choose" | "open" | "scroll" | "jump"
        | "go" | "return" | "skip" | "turn" | "start" | "begin" | "continue" | "read" | "see"
        | "follow" | "expand" | "print" | "search" | "bookmark" | "browse" => {
            let text = format!(" {} ", lower.join(" "));
            [
                " this guide ",
                " this page ",
                " this chapter ",
                " this book ",
                " next chapter ",
                " previous chapter ",
                " the chapters ",
                " chapters in order ",
                " table of contents ",
                " contents list ",
                " the contents ",
                " the sidebar ",
                " the menu above ",
                " section below ",
                " section above ",
                " sections below ",
                " button below ",
                " button above ",
                " buttons below ",
                " arrow keys ",
            ]
            .iter()
            .any(|part| text.contains(part))
                || lower
                    .windows(2)
                    .any(|w| piece(&w[0]) && w[1].bytes().all(|b| b.is_ascii_digit()))
        }
        _ => false,
    }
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
    // What to do about a mistake: "The fix is to look it up."
    if line
        .get(..13)
        .is_some_and(|s| s.eq_ignore_ascii_case("the fix is to"))
    {
        return (Kind::Move, line);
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
    // "Step 3 matters most." is about the step.
    let about = tail.trim_start().starts_with(char::is_lowercase);
    if tail.len() == rest.len() || tail.is_empty() || about {
        return None;
    }
    // "Day 1, the audit. Track ..." or "Step 2: Ask ...".
    let body = if tail.starts_with(',') {
        tail.split_once('.')?.1.trim()
    } else {
        tail.trim_start_matches(['.', ':', '-', '–', '—', ')', ' '])
    };
    if long(line) {
        return None;
    }
    point(line, body)
}

/// The words of a point as a sentence of its own. Two marks that point to sources leave the
/// comma between them behind, and the words after a label start with a small letter.
fn sentence(text: &str) -> String {
    let text = text.replace(",.", ".").replace(",;", ";");
    let mut letters = text.chars();
    match (letters.next(), letters.next()) {
        // Not a name such as "iPhone".
        (Some(first), Some(next)) if !next.is_uppercase() => {
            first.to_uppercase().chain(text.chars().skip(1)).collect()
        }
        _ => text,
    }
}

fn long(text: &str) -> bool {
    text.chars().nth(LONGEST).is_some()
}

/// An instruction the guide gives in these words.
fn told(passage: &str, text: String) -> Point {
    Point {
        chapter: None,
        section: None,
        passage: passage.into(),
        kind: Kind::Move,
        text,
        stance: None,
    }
}

/// What not to do, said so that it cannot be read as advice.
fn avoided(text: &str) -> String {
    let lower = text.to_lowercase().replace('’', "'");
    let says_so = [
        "do not ", "don't ", "never ", "avoid ", "stop ", "not ", "no ",
    ];
    if says_so.iter().any(|w| lower.starts_with(w)) {
        text.into()
    } else {
        format!("Avoid: {text}")
    }
}

/// The first sentence, with the next one when it is only a few words.
fn opening(text: &str) -> &str {
    let mut sentences = passages(text);
    let Some(first) = sentences.next() else {
        return text;
    };
    if first.split_whitespace().count() > 3 {
        return first;
    }
    match sentences.next() {
        Some(next) => &text[..next.as_ptr() as usize + next.len() - text.as_ptr() as usize],
        None => first,
    }
}

/// The lines of a section, read from the top.
struct Lines<'a> {
    text: &'a str,
    all: Vec<(Role, &'a str)>,
    next: usize,
}

impl<'a> Lines<'a> {
    /// The next line, if it has no label of its own.
    fn plain(&mut self, role: impl Fn(Role) -> bool) -> Option<&'a str> {
        let (is, line) = *self.all.get(self.next)?;
        if !role(is) || labelled(line).is_some() {
            return None;
        }
        self.next += 1;
        Some(line)
    }

    /// The words of a label: the rest of its line, or the line below it.
    fn of(&mut self, rest: &'a str) -> Option<&'a str> {
        if rest.is_empty() {
            self.plain(|role| role != Role::Label)
        } else {
            Some(rest)
        }
    }

    /// The list under a label, or the one line that takes its place.
    fn list(&mut self, rest: &'a str) -> Vec<&'a str> {
        let mut items: Vec<&str> = (!rest.is_empty()).then_some(rest).into_iter().collect();
        while let Some(item) = self.plain(|role| role == Role::Item) {
            items.push(item);
        }
        if items.is_empty() {
            items.extend(self.plain(|role| role == Role::Text));
        }
        items
    }

    /// The text from the start of one excerpt to the end of another.
    fn passage(&self, first: &str, last: &str) -> &'a str {
        let at = |s: &str| s.as_ptr() as usize - self.text.as_ptr() as usize;
        &self.text[at(first)..at(last) + last.len()]
    }

    /// The steps under a label as one point, with the words to use and what to avoid where
    /// the guide gives them right after. Its passage is the guide's own text, from the first
    /// step to the last of those words. Steps too long for one point are one point each.
    fn method(&mut self, label: Option<&str>, rest: &'a str) -> Vec<Point> {
        let steps = self.list(rest);
        let (Some(first), Some(last)) = (steps.first(), steps.last()) else {
            return Vec::new();
        };
        let mut last = *last;
        let mut text = steps.join("\n");
        if let Some(label) = label {
            text = format!("{label}:\n{text}");
        }
        if long(&text) || long(self.passage(first, last)) {
            return steps
                .into_iter()
                .filter(|step| !long(step))
                .map(|step| told(step, step.into()))
                .collect();
        }
        loop {
            let back = self.next;
            let Some((says, rest)) = self.all.get(back).and_then(|(_, line)| labelled(line)) else {
                break;
            };
            self.next += 1;
            let more = match says {
                Says::Words => self.of(rest).map(|w| (w, format!("You can say: {w}"))),
                Says::Avoid => self.of(rest).map(opening).map(|w| (w, avoided(w))),
                _ => None,
            };
            let longer = more.as_ref().map(|(_, more)| format!("{text}\n{more}"));
            match (more, longer) {
                (Some((words, _)), Some(longer))
                    if !long(&longer) && !long(self.passage(first, words)) =>
                {
                    (text, last) = (longer, words);
                }
                _ => {
                    self.next = back;
                    break;
                }
            }
        }
        vec![told(self.passage(first, last), text)]
    }
}

/// The points of one section, best first. A quiz, front matter, labels, directions for the
/// reader and a line that only names a source give none. Neither do the scene of a
/// situation, an example of how not to do it, a claim the guide refuses or a foul move
/// itself. The steps under a label such as "What to do" are one method, and in a section on
/// how to do something each list item is one step. Drafting takes the first of these and
/// says how many it left.
pub(super) fn extract(section: &Section) -> Vec<(Worth, Point)> {
    if section.quiz() || section.front || section.refuted() {
        return Vec::new();
    }
    let foul = section.foul();
    let last = foul || section.background();
    let worth = |worth: Worth| if last { Worth::Background } else { worth };
    let mut lines = Lines {
        text: &section.text,
        all: section.lines().collect(),
        next: 0,
    };
    let exercises: Vec<_> = lines
        .all
        .iter()
        .filter(|(role, _)| *role != Role::Label)
        .filter_map(|(_, line)| Some((worth(Worth::Do), exercise(line)?)))
        .collect();
    if exercises.len() >= 2 {
        return exercises;
    }
    let avoid = section
        .path
        .last()
        .and_then(|title| labelled(title))
        .is_some_and(|(says, _)| says == Says::Avoid);
    let procedure = section.procedure();
    let mut best: Vec<(Worth, u8, Point)> = Vec::new();
    let mut seen = HashSet::new();
    while let Some(&(role, line)) = lines.all.get(lines.next) {
        lines.next += 1;
        match labelled(line) {
            Some((Says::Answer, rest)) => {
                let label = line[..line.len() - rest.len()].trim_end_matches(['.', ':', ' ']);
                let method = lines.method(Some(label), rest);
                best.extend(method.into_iter().map(|p| (worth(Worth::Do), 0, p)));
            }
            _ if foul => {}
            Some((Says::Steps, rest)) => {
                let method = lines.method(None, rest);
                best.extend(method.into_iter().map(|p| (worth(Worth::Do), 0, p)));
            }
            Some((Says::Words, rest)) => {
                if let Some(words) = lines.of(rest).filter(|w| !long(w)) {
                    let p = told(words, format!("You can say: {words}"));
                    best.push((worth(Worth::Idea), 1, p));
                }
            }
            Some((Says::Avoid, rest)) => {
                for words in lines.list(rest).into_iter().map(opening) {
                    if !long(words) {
                        best.push((worth(Worth::Idea), 1, told(words, avoided(words))));
                    }
                }
            }
            Some((Says::Remember, rest)) => {
                if let Some(words) = lines.of(rest).filter(|w| !long(w) && !direction(w))
                    && let Some(mut p) = point(words, words)
                {
                    if p.kind == Kind::Claim && stance::advises(words) {
                        p.kind = Kind::Move;
                    }
                    best.push((worth(Worth::Do), 0, p));
                }
            }
            Some((Says::Scene, rest)) => {
                lines.of(rest);
            }
            Some((Says::Example, rest)) => {
                while rest.is_empty() && lines.plain(|role| role != Role::Item).is_some() {}
            }
            Some((Says::Compared, _)) => while lines.plain(|_| true).is_some() {},
            None if role == Role::Label => {}
            None => {
                let whole = role == Role::Item && (procedure || avoid) && !long(line);
                let sentences: Box<dyn Iterator<Item = &str>> = if whole {
                    Box::new(std::iter::once(line))
                } else {
                    Box::new(passages(line))
                };
                for s in sentences {
                    if long(s)
                        || direction(s)
                        || supposes(s)
                        || section.attribution(s)
                        || !seen.insert(s)
                    {
                        continue;
                    }
                    if whole && avoid {
                        best.push((worth(Worth::Idea), 1, told(s, avoided(s))));
                        continue;
                    }
                    let Some(mut p) = point(s, s) else { continue };
                    if whole && p.kind == Kind::Claim && p.text == s {
                        p.kind = Kind::Move;
                    }
                    let (does, rank) = if p.text != s {
                        (Worth::Do, 0)
                    } else if whole {
                        (Worth::Do, 1)
                    } else if p.kind != Kind::Claim {
                        (Worth::Idea, 1)
                    } else {
                        (Worth::Idea, 2)
                    };
                    best.push((worth(does), rank, p));
                }
            }
        }
    }
    // Drafting takes them in this order; the review shows them in the document's order. The
    // sort keeps the document's order between two that are as good.
    best.sort_by_key(|(worth, rank, _)| (*worth, *rank));
    let said = |(worth, _, p): (_, _, Point)| {
        let text = sentence(&p.text);
        (worth, Point { text, ..p })
    };
    best.into_iter().map(said).collect()
}
