//! The rule that finds an ask in English text without a model, and whether an ask in a
//! group is put to you.
//!
//! A sentence is an ask when it is a question, or when it makes a request: "can you",
//! "could you", "please send", "let me know what you think". A question about how you
//! are, a polite closing ("let me know if you have any questions") and a "please" that
//! asks nothing ("please find attached", "please note") are not. Text quoted from an
//! earlier message is not read: a line that starts with ">", and everything after a line
//! such as "On Mon, 30 Mar 2026, Sam wrote:".

use super::{Ask, By};

/// A question with a request in it, such as "Can you send the budget?".
pub const REQUEST_QUESTION: f64 = 0.9;
/// A request that is not a question, such as "Please send the survey."
pub const REQUEST: f64 = 0.85;
/// A question put to you with no request words, such as "Did you see the figures?".
pub const QUESTION: f64 = 0.8;

/// The longest "what" kept, in characters.
const WHAT_CHARS: usize = 120;

/// Words that ask the reader for something.
const REQUESTS: &[&str] = &[
    "can you",
    "could you",
    "would you",
    "will you",
    "do you mind",
    "can i ask you",
    "need you to",
    "i'd like you to",
    "i would like you to",
    "let me know",
    "get back to me",
    "send me",
];

/// What starts a request: "please send", "Sam, please send", "pls check".
const PLEASE: &[&str] = &["please ", "pls ", "kindly "];

/// Phrases that look like a request and ask for nothing.
const NOT_ASKS: &[&str] = &[
    "please find",
    "please see",
    "please note",
    "please ignore",
    "please disregard",
    "please be advised",
    "please feel free",
    "please don't hesitate",
    "please do not hesitate",
    "please do not reply",
    "let me know if you have any questions",
    "let me know if you have questions",
    "let me know if you need",
    "let me know if there is anything",
    "let me know if there's anything",
    "let me know if anything",
    "let me know if i can",
];

/// Questions that are a greeting or a closing.
const PLEASANTRIES: &[&str] = &[
    "how are you",
    "how are things",
    "how's it going",
    "how is it going",
    "how was your",
    "how have you been",
    "how're you",
    "hope you",
    "hope all is well",
    "any questions",
];

/// The text the author wrote, without what it quotes.
fn own_text(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let lower = t.to_lowercase();
        let quote_starts = (lower.starts_with("on ") && lower.ends_with("wrote:"))
            || lower.starts_with("-----original message")
            || lower == "--";
        if quote_starts {
            break;
        }
        if t.starts_with('>') {
            continue;
        }
        out.push(line);
    }
    out.join("\n")
}

/// The sentences of a text, each with the mark that ends it.
pub fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' {
            push(&mut out, &mut current);
            continue;
        }
        current.push(c);
        let ends = matches!(c, '?' | '!' | '？' | '！' | '。')
            || (c == '.' && chars.peek().is_none_or(|n| n.is_whitespace()));
        if ends && chars.peek().is_none_or(|n| n.is_whitespace()) {
            push(&mut out, &mut current);
        }
    }
    push(&mut out, &mut current);
    out
}

fn push(out: &mut Vec<String>, current: &mut String) {
    let s = current.trim();
    if !s.is_empty() {
        out.push(s.to_owned());
    }
    current.clear();
}

/// How sure the rule is that one sentence asks the reader for something.
fn sure(sentence: &str) -> Option<f64> {
    let s = sentence.to_lowercase();
    let question = s.ends_with('?') || s.ends_with('？');
    if question && PLEASANTRIES.iter().any(|p| s.contains(p)) {
        return None;
    }
    let polite = NOT_ASKS.iter().any(|p| s.contains(p));
    let request = !polite
        && (REQUESTS.iter().any(|r| s.contains(r))
            || PLEASE
                .iter()
                .any(|p| s.starts_with(p) || s.contains(&format!(", {p}"))));
    match (question, request) {
        (true, true) => Some(REQUEST_QUESTION),
        (true, false) => Some(QUESTION),
        (false, true) => Some(REQUEST),
        (false, false) => None,
    }
}

/// The first ask the rule finds in a message's own text, if any.
pub fn by_rule(text: &str) -> Option<Ask> {
    sentences(&own_text(text)).into_iter().find_map(|s| {
        let confidence = sure(&s)?;
        Some(Ask {
            what: s.chars().take(WHAT_CHARS).collect(),
            sentence: s,
            confidence,
            by: By::Rule,
        })
    })
}

/// The ask names you or mentions you, or the message's first line does: "Sam, can
/// you…", "@sam could you…", "Hi Sam,". `names` are your names and handles, lower case.
pub fn names_you(sentence: &str, text: &str, names: &[String]) -> bool {
    let first = own_text(text)
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_owned();
    [sentence, first.as_str()].iter().any(|part| {
        let lower = part.to_lowercase();
        names.iter().any(|n| {
            lower.contains(&format!("@{n}"))
                || lower.contains(&format!("<@{n}>"))
                || words(&lower).any(|w| w == n.as_str())
        })
    })
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '.' || c == '@'))
        .map(|w| w.trim_matches(|c: char| c == '.' || c == '\''))
        .filter(|w| !w.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_keep_their_marks_and_split_on_lines() {
        assert_eq!(
            sentences("Sam, can you send it? I need it.\nThanks! Done"),
            ["Sam, can you send it?", "I need it.", "Thanks!", "Done"]
        );
        assert_eq!(sentences("It is 10.30 now."), ["It is 10.30 now."]);
    }

    #[test]
    fn a_request_without_a_question_mark_is_less_sure_than_one_with() {
        assert_eq!(sure("Can you send it?"), Some(REQUEST_QUESTION));
        assert_eq!(sure("Sam, please send it."), Some(REQUEST));
        assert_eq!(sure("Is it ready?"), Some(QUESTION));
        assert_eq!(sure("Please note the change."), None);
        assert_eq!(sure("How are you?"), None);
    }

    #[test]
    fn a_name_counts_as_a_whole_word_or_a_mention() {
        let names = vec!["sam".to_owned()];
        assert!(names_you("Sam, can you?", "Sam, can you?", &names));
        assert!(names_you("@sam can you?", "@sam can you?", &names));
        assert!(names_you("Can you?", "Hi Sam,\nCan you?", &names));
        assert!(!names_you(
            "Samantha, can you?",
            "Samantha, can you?",
            &names
        ));
        assert!(!names_you("Can someone?", "Can someone?", &names));
    }
}
