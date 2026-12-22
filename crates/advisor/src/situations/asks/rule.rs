//! The rule that finds an ask in English text without a model, and whether an ask is put
//! to you.
//!
//! A sentence is an ask when it is a question, or when it makes a request: "can you",
//! "could you", "please send", "let me know what you think". A question about how you
//! are, a polite closing ("let me know if you have any questions") and a "please" that
//! asks nothing ("please find attached", "please note") are not, and neither is a bare
//! approval ("please go ahead"): it answers what you asked. Text quoted from an earlier
//! message is not read: a line that starts with ">", and everything after a line
//! such as "On Mon, 30 Mar 2026, Sam wrote:".
//!
//! An ask that says "by Friday" or "before Wednesday" is due on the next such day after
//! the message's own day (issue #264), and a chat mention in it, `<@id>`, is written as a
//! name.

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use kernel::nouns::Time;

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

/// What an approval says after "please", with nothing asked beside it.
const APPROVALS: &[&str] = &[
    "go ahead",
    "go ahead as planned",
    "go ahead with it",
    "go ahead with that",
    "go ahead with this",
    "proceed",
    "proceed as planned",
    "carry on",
    "continue",
    "do",
    "do so",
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

/// What a greeting starts with.
const GREETINGS: &[&str] = &[
    "dear",
    "hi",
    "hello",
    "hey",
    "greetings",
    "good",
    "morning",
    "afternoon",
    "evening",
    "to",
    "attention",
];

/// The words a greeting calls a group by.
const GROUPS: &[&str] = &[
    "all",
    "everyone",
    "everybody",
    "team",
    "folks",
    "guys",
    "residents",
    "tenants",
    "neighbours",
    "neighbors",
    "owners",
    "homeowners",
    "members",
    "guests",
    "customers",
    "colleagues",
    "friends",
    "families",
    "parents",
    "students",
    "volunteers",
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

/// "Please go ahead." or "Yes, please do.": an approval of what you asked, and no more.
/// "Please go ahead and send it" asks for something.
fn approves(lower: &str) -> bool {
    let said = lower.trim_end_matches(|c: char| !c.is_alphanumeric());
    PLEASE.iter().any(|p| {
        said.rsplit_once(*p).is_some_and(|(before, after)| {
            (before.is_empty() || before.ends_with(", ")) && APPROVALS.contains(&after.trim())
        })
    })
}

/// How sure the rule is that one sentence asks the reader for something.
fn sure(sentence: &str) -> Option<f64> {
    let s = sentence.to_lowercase();
    let question = s.ends_with('?') || s.ends_with('？');
    if question && PLEASANTRIES.iter().any(|p| s.contains(p)) {
        return None;
    }
    let polite = NOT_ASKS.iter().any(|p| s.contains(p)) || !question && approves(&s);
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

/// The asks the rule finds in a message's own text, in order.
pub fn by_rule(text: &str) -> impl Iterator<Item = Ask> {
    sentences(&own_text(text)).into_iter().filter_map(|s| {
        let confidence = sure(&s)?;
        Some(Ask {
            what: s.chars().take(WHAT_CHARS).collect(),
            sentence: s,
            confidence,
            by: By::Rule,
        })
    })
}

/// A line that greets a group: "Dear Residents,", "Hi all", "Dear Maple Court residents:",
/// "Team,". With no greeting word it must name the group and nothing else.
fn greets_group(line: &str) -> bool {
    let lower = line.to_lowercase();
    let opening = lower
        .split([',', '.', ':', ';', '!', '?', '–', '—'])
        .next()
        .unwrap_or_default();
    let mut said: Vec<&str> = words(opening).map(|w| w.trim_start_matches('@')).collect();
    let greeting = said.iter().take_while(|w| GREETINGS.contains(w)).count();
    said.drain(..greeting);
    let group = |w: &&str| GROUPS.contains(w);
    if greeting == 0 {
        return !said.is_empty() && said.iter().all(group);
    }
    said.first().is_some_and(group) || (said.len() <= 4 && said.last().is_some_and(group))
}

/// The line in which a message greets a group, if it opens with one. A heading above it, a
/// line that ends with no mark and asks nothing, is passed over.
fn group_greeting(text: &str) -> Option<String> {
    let own = own_text(text);
    for line in own.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if greets_group(line) {
            return Some(line.to_owned());
        }
        if line.ends_with([',', '.', ':', ';', '!', '?']) || sure(line).is_some() {
            return None;
        }
    }
    None
}

/// Whether an ask is put to you. In a message to a `group`, or one that greets a group
/// ("Dear Residents"), it is only when the ask, the first line or that greeting names you.
pub fn put_to_you(sentence: &str, text: &str, group: bool, names: &[String]) -> bool {
    let greeting = group_greeting(text);
    (!group && greeting.is_none())
        || names_you(sentence, text, names)
        || greeting.is_some_and(|line| names_you(&line, text, names))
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

/// Words that make the weekday after them, or after "this", the day an ask is due: "by
/// Friday", "before Wednesday", "until this Monday".
const BY: &[&str] = &["by", "before", "until", "till", "due"];

/// A weekday, Monday first from 0, by its name or a short form of it.
fn weekday(word: &str) -> Option<i8> {
    Some(match word {
        "monday" | "mon" => 0,
        "tuesday" | "tue" | "tues" => 1,
        "wednesday" | "wed" => 2,
        "thursday" | "thu" | "thur" | "thurs" => 3,
        "friday" | "fri" => 4,
        "saturday" | "sat" => 5,
        "sunday" | "sun" => 6,
        _ => return None,
    })
}

/// When an ask that names a weekday is due: the next such day after the day it was sent
/// in `zone`, kept until the end of that day as every due date is. None when no weekday
/// follows a word such as "by" or "before".
pub fn due_by_weekday(sentence: &str, sent: Time, zone: &TimeZone) -> Option<Time> {
    let lower = sentence.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let day = words.iter().enumerate().find_map(|(n, w)| {
        if !BY.contains(w) {
            return None;
        }
        let next = match words.get(n + 1) {
            Some(&"this") => words.get(n + 2),
            next => next,
        };
        weekday(next?)
    })?;
    let on = Timestamp::from_second(sent.0)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    let ahead = (day - on.weekday().to_monday_zero_offset()).rem_euclid(7);
    let days = if ahead == 0 { 7 } else { i64::from(ahead) };
    let due = on.checked_add(days.days()).ok()?;
    commitments::extract::parse_due(&due.to_string())
}

/// A chat text with each mention, `<@id>` or `<@id|name>`, written as `name` gives it
/// from the id and the name the mention carries. A mention that starts the text starts
/// with a capital, and one cut off where the text was shortened still counts.
pub fn mentions_named(text: &str, name: &dyn Fn(&str, Option<&str>) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<@") {
        let inside = &rest[start + 2..];
        let end = match inside.find('>') {
            Some(end) => end,
            None if !inside.contains(char::is_whitespace) => inside.len(),
            None => break,
        };
        out.push_str(&rest[..start]);
        let said = match inside[..end].split_once('|') {
            Some((id, label)) => name(id, Some(label)),
            None => name(&inside[..end], None),
        };
        if out.is_empty() {
            let mut chars = said.chars();
            out.extend(chars.next().into_iter().flat_map(char::to_uppercase));
            out.extend(chars);
        } else {
            out.push_str(&said);
        }
        rest = inside.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    out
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

    /// "Please go ahead." was listed under You owe, four times over.
    #[test]
    fn a_bare_approval_asks_for_nothing() {
        for said in [
            "Please go ahead.",
            "Yes, please do!",
            "Looks good, please proceed as planned.",
            "Hi Sam, please go ahead with it",
        ] {
            assert_eq!(sure(said), None, "{said}");
        }
        for asked in [
            "Please go ahead and send the invoice.",
            "Yes, please do the review.",
            "Please continue the count on Monday.",
        ] {
            assert_eq!(sure(asked), Some(REQUEST), "{asked}");
        }
        assert_eq!(sure("Can you please go ahead?"), Some(REQUEST_QUESTION));
    }

    fn t(s: &str) -> Time {
        Time::parse(s).unwrap()
    }

    #[test]
    fn a_weekday_after_by_or_before_is_the_next_such_day_after_the_message() {
        // Tuesday 15 December 2026, at noon.
        let tuesday = t("2026-12-15T12:00:00Z");
        let due = |s: &str| due_by_weekday(s, tuesday, &TimeZone::UTC);
        let end_of = |day: &str| Some(t(&format!("{day}T23:59:59Z")));
        assert_eq!(
            due("<@sam> schema review for Kestrel, batch 6: can you look before Wednesday?"),
            end_of("2026-12-16")
        );
        assert_eq!(due("Could you send it by Friday?"), end_of("2026-12-18"));
        assert_eq!(due("Can you file it by this Fri?"), end_of("2026-12-18"));
        assert_eq!(due("Can you hold it until Monday?"), end_of("2026-12-21"));
        // The message's own weekday is a week on.
        assert_eq!(due("Can you look by Tuesday?"), end_of("2026-12-22"));
        // A weekday no deadline word comes before gives no date.
        assert_eq!(due("Can you send Wednesday's notes?"), None);
        assert_eq!(due("Can you send what we said on Monday?"), None);
        assert_eq!(due("Can you send the notes by then?"), None);
    }

    #[test]
    fn the_messages_own_day_is_the_one_in_your_time_zone() {
        // Tuesday 23:00 in New York is already Wednesday in UTC.
        let sent = t("2026-12-16T04:00:00Z");
        let new_york = TimeZone::get("America/New_York").unwrap();
        assert_eq!(
            due_by_weekday("Can you look by Wednesday?", sent, &new_york),
            Some(t("2026-12-16T23:59:59Z"))
        );
        assert_eq!(
            due_by_weekday("Can you look by Wednesday?", sent, &TimeZone::UTC),
            Some(t("2026-12-23T23:59:59Z"))
        );
    }

    #[test]
    fn a_mention_reads_as_the_name_it_is_given() {
        let name = |id: &str, label: Option<&str>| match id {
            "sam" => "you".to_owned(),
            "U0INES" => "Ines Vale".to_owned(),
            _ => format!("@{}", label.unwrap_or(id)),
        };
        assert_eq!(
            mentions_named(
                "<@sam> schema review for Kestrel, batch 6: can you look before Wednesday?",
                &name
            ),
            "You schema review for Kestrel, batch 6: can you look before Wednesday?"
        );
        assert_eq!(
            mentions_named(
                "Can you ask <@U0INES|ines> and <@U0DAN|dan>, or <@sam>?",
                &name
            ),
            "Can you ask Ines Vale and @dan, or you?"
        );
        assert_eq!(mentions_named("Ping <@U0DAN>", &name), "Ping @U0DAN");
        // A mention cut off where a long ask was shortened.
        assert_eq!(
            mentions_named("Can you ask <@U0INES", &name),
            "Can you ask Ines Vale"
        );
        // Text with no mention is left as it is.
        assert_eq!(mentions_named("Is 3 < 4 > 2?", &name), "Is 3 < 4 > 2?");
    }

    #[test]
    fn a_greeting_to_a_group_is_told_from_one_to_a_person() {
        for group in [
            "Dear Residents,",
            "Dear Maple Court Residents:",
            "Dear residents of Maple Court",
            "Hi all",
            "Hi all - can you move your bikes?",
            "Hello @team!",
            "Good morning everyone, please read this.",
            "Morning all",
            "To all residents:",
            "Team, can you send your figures?",
            "All residents:",
        ] {
            assert!(greets_group(group), "{group}");
        }
        for person in [
            "Hi Sam,",
            "Dear James,",
            "Hi, all good here?",
            "Hi there,",
            "All good?",
            "Team lunch is on Friday",
            "To everyone's surprise it is done",
            "Hi Samantha hope you can still come and join the team",
            "Can you ask everyone?",
        ] {
            assert!(!greets_group(person), "{person}");
        }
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
