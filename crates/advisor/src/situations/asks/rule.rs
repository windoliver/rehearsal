//! The rule that finds an ask in English text without a model, and whether an ask is put
//! to you.
//!
//! A sentence is an ask when it is a question, or when it makes a request: "can you",
//! "could you", "please send", "let me know what you think". A question about how you
//! are, a polite closing ("let me know if you have any questions") and a "please" that
//! asks nothing ("please find attached", "please note") are not, and neither is a bare
//! approval ("please go ahead"): it answers what you asked. Text quoted from an earlier
//! message is not read ([`own_text`]). Chinese is read by the same rule: a question by its
//! mark or a closing 吗, a request by 请, 麻烦 or 帮我. Any other language waits for a model.
//! A chat message often leaves the mark out, so one that opens in the word order of a
//! question is one too ([`unmarked`]).
//!
//! An ask that says "by Friday" or "before Wednesday" is due on the next such day after
//! the message's own day (issue #264), and one that says "today" or "tomorrow" is due
//! then. A chat mention in it, `<@id>`, is written as a name.

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use kernel::nouns::Time;
use sources::files::quoted::own_text;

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

/// What starts a request in Chinese: "please", "may I trouble you" and "help me".
const PLEASE_CHINESE: &[&str] = &["请", "麻烦", "帮我"];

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
    "请查收",
    "请注意",
    "请见",
    "请参",
    "请忽略",
    "请放心",
    "请勿",
    "请假",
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
    "你好吗",
    "还好吗",
    "最近怎么样",
];

/// What opens a chat message before the question in it: "also where is the survey".
const LEADS: &[&str] = &[
    "hi", "hey", "hello", "thanks", "also", "and", "so", "but", "ok", "okay", "btw", "sorry", "oh",
];

/// The verbs that stand before their subject in a question.
const VERBS: &[&str] = &[
    "is", "are", "was", "were", "do", "does", "did", "has", "have", "can", "could", "will",
    "would", "should",
];

/// What starts a question in Chinese that ends in no mark: "can or can't", "where are you".
const ASKS_CHINESE: &[&str] = &[
    "能不能",
    "可不可以",
    "要不要",
    "方不方便",
    "有没有空",
    "你在哪",
    "你什么时候",
    "你怎么看",
    "你觉得呢",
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
        // Chinese puts no space after a mark.
        let ends = matches!(c, '？' | '！' | '。')
            || matches!(c, '?' | '!' | '.') && chars.peek().is_none_or(|n| n.is_whitespace());
        if ends {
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
    let question = s.ends_with(['?', '？', '吗']);
    if question && PLEASANTRIES.iter().any(|p| s.contains(p)) {
        return None;
    }
    let polite = NOT_ASKS.iter().any(|p| s.contains(p)) || !question && approves(&s);
    let request = !polite
        && (REQUESTS.iter().any(|r| s.contains(r))
            || PLEASE
                .iter()
                .any(|p| s.starts_with(p) || s.contains(&format!(", {p}")))
            || PLEASE_CHINESE
                .iter()
                .any(|p| s.starts_with(p) || s.contains(&format!("，{p}"))));
    match (question, request) {
        (true, true) => Some(REQUEST_QUESTION),
        (true, false) => Some(QUESTION),
        (false, true) => Some(REQUEST),
        (false, false) => None,
    }
}

/// Whether a sentence that ends in no mark has the word order of a question: "where is the
/// survey", "Hey Maya, do we have a boat". An order ("do the count first") and a condition
/// ("should you need it") have another subject.
fn unmarked(sentence: &str) -> bool {
    let s = sentence.to_lowercase();
    let marks = ['.', '!', ':', ';', ',', '。', '！', '：', '，'];
    if s.ends_with(marks) || PLEASANTRIES.iter().any(|p| s.contains(p)) {
        return false;
    }
    let inverted = |part: &str| {
        let mut said = words(part).skip_while(|w| LEADS.contains(w));
        let (Some(first), Some(second)) = (said.next(), said.next()) else {
            return false;
        };
        match first.strip_suffix("'s").unwrap_or(first) {
            "where" | "when" | "who" | "why" | "how" | "what" => {
                first.ends_with("'s") || second == "about" || VERBS.contains(&second)
            }
            "do" | "have" => ["you", "we", "i", "they"].contains(&second),
            "should" => ["we", "i", "they"].contains(&second),
            verb => {
                let subjects = [
                    "you", "we", "i", "they", "he", "she", "it", "this", "that", "there", "the",
                    "your", "our", "any", "anyone",
                ];
                VERBS.contains(&verb) && subjects.contains(&second)
            }
        }
    };
    // Also after a name or a thank you.
    let after = s
        .split_once(',')
        .filter(|(lead, _)| words(lead).count() < 4);
    ASKS_CHINESE.iter().any(|a| s.starts_with(a))
        || inverted(&s)
        || after.is_some_and(|(_, rest)| inverted(rest))
}

/// Whether a sentence is only the greeting before what a message says: "Hi Maya,".
fn only_greets(sentence: &str) -> bool {
    let lower = sentence.to_lowercase();
    let mut said = words(&lower);
    let greets = |w: &str| GREETINGS.contains(&w) || LEADS.contains(&w);
    said.next().is_some_and(greets) && said.count() < 3
}

/// The "what" of an ask that the rule finds: the start of its sentence.
pub fn in_short(sentence: &str) -> String {
    sentence.chars().take(WHAT_CHARS).collect()
}

/// The asks the rule finds in a message's own text, in order.
pub fn by_rule(text: &str) -> impl Iterator<Item = Ask> {
    let said = sentences(&own_text(text));
    // Only what a message opens with. Further on, a line can start in the middle of a
    // sentence that a mail program broke.
    let opening = said.iter().position(|s| !only_greets(s));
    said.into_iter().enumerate().filter_map(move |(n, s)| {
        let open = || (Some(n) == opening && unmarked(&s)).then_some(QUESTION);
        let confidence = sure(&s).or_else(open)?;
        Some(Ask {
            what: in_short(&s),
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
    if lower.starts_with("大家") || lower.starts_with("各位") {
        return true;
    }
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

/// Words for the message's own day, and for the next.
const TODAY: &[&str] = &["today", "tonight", "eod", "今天", "今晚"];
const TOMORROW: &[&str] = &["tomorrow", "明天", "明早"];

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
/// in `zone`, kept until the end of that day as every due date is. An ask with no such
/// weekday that names today or tomorrow is due then. None otherwise.
pub fn due_by_day(sentence: &str, sent: Time, zone: &TimeZone) -> Option<Time> {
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
    });
    let on = Timestamp::from_second(sent.0)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    // "today's notes" is no day to have them by.
    let names = |day: &[&str]| {
        words
            .iter()
            .enumerate()
            .any(|(n, w)| day.contains(w) && words.get(n + 1) != Some(&"s"))
            || day.iter().any(|d| !d.is_ascii() && lower.contains(d))
    };
    let days = match day {
        Some(day) => match (day - on.weekday().to_monday_zero_offset()).rem_euclid(7) {
            0 => 7,
            ahead => i64::from(ahead),
        },
        None if names(TOMORROW) => 1,
        None if names(TODAY) => 0,
        None => return None,
    };
    let due = on.checked_add(days.days()).ok()?;
    commitments::extract::parse_due(&due.to_string())
}

/// What follows a mention of you that starts a text when the mention is part of the
/// sentence: "<@you> and <@dan> can you".
const JOINED: &[&str] = &["and ", "& ", "<@", "'", "’"];

/// A chat text with each mention, `<@id>` or `<@id|name>`, written as `name` gives it
/// from the id and the name the mention carries. A mention of you that starts the text
/// says only who it is for, and is left out. A text that starts with a mention starts with
/// a capital, and a mention cut off where the text was shortened still counts.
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
        rest = inside.get(end + 1..).unwrap_or("");
        let after = rest.trim_start_matches([',', ':', '，', '：', ' ']);
        let joined = after.is_empty() || JOINED.iter().any(|j| after.starts_with(j));
        if out.is_empty() && said == "you" && !joined {
            rest = after;
        } else {
            out.push_str(&said);
        }
    }
    out.push_str(rest);
    if !text.starts_with("<@") {
        return out;
    }
    let mut chars = out.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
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
        // Chinese puts no space after a mark.
        assert_eq!(
            sentences("收到，谢谢！你能把预算表也发给我吗？多谢。"),
            ["收到，谢谢！", "你能把预算表也发给我吗？", "多谢。"]
        );
    }

    #[test]
    fn a_question_or_a_request_in_chinese_is_an_ask() {
        assert_eq!(sure("你能把预算表也发给我吗？"), Some(QUESTION));
        // A chat message often leaves the mark out.
        assert_eq!(sure("另外，明天一点半可以开会吗"), Some(QUESTION));
        for asked in [
            "请把预算表发给我",
            "麻烦你看一下第二部分。",
            "Sam，请确认一下时间",
            "帮我看一下这张图",
        ] {
            assert_eq!(sure(asked), Some(REQUEST), "{asked}");
        }
        for said in [
            "收到，谢谢！",
            "看过了，没问题。",
            "附件是预算表，请查收。",
            "请注意，周一放假。",
            "我周五请假。",
            "你好吗？",
        ] {
            assert_eq!(sure(said), None, "{said}");
        }
    }

    #[test]
    fn a_request_without_a_question_mark_is_less_sure_than_one_with() {
        assert_eq!(sure("Can you send it?"), Some(REQUEST_QUESTION));
        assert_eq!(sure("Sam, please send it."), Some(REQUEST));
        assert_eq!(sure("Is it ready?"), Some(QUESTION));
        assert_eq!(sure("Please note the change."), None);
        assert_eq!(sure("How are you?"), None);
    }

    /// "Thanks, where is the logbook" waited for an answer, and nothing said so.
    #[test]
    fn a_message_that_opens_in_the_order_of_a_question_needs_no_mark() {
        let asks = |text: &str| Vec::from_iter(by_rule(text).map(|a| a.sentence));
        for asked in [
            "Thanks, where is the logbook we count the visits in",
            "Hey Maya, do we have a map I can show to Dan",
            "are you able to carry the lamp/",
            "also where's the second gauge",
            "how about Friday",
            "Should we move the count",
            "你在哪呢",
            "能不能把图纸也发一份",
        ] {
            assert_eq!(asks(asked), [asked], "{asked}");
        }
        assert_eq!(
            asks("Hi Maya,\nis the survey ready"),
            ["is the survey ready"]
        );
        for said in [
            "Do the count first",
            "Have the survey ready on Monday",
            "Should you need the map",
            "What I need is the map",
            "How to read the gauge",
            "Hi, this is the survey team",
            "I know where the map is",
            "how are you",
            "What is new:",
            "看你什么时候去码头",
            // A mail program broke the line.
            "The gauge we looked at with the others last week\nis the one that failed",
        ] {
            assert_eq!(asks(said), [""; 0], "{said}");
        }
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
        let due = |s: &str| due_by_day(s, tuesday, &TimeZone::UTC);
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

    /// "Lunch today?" had no date, so it was still owed two weeks later.
    #[test]
    fn an_ask_that_names_today_or_tomorrow_is_due_then() {
        let tuesday = t("2026-12-15T12:00:00Z");
        let due = |s: &str| due_by_day(s, tuesday, &TimeZone::UTC);
        let end_of = |day: &str| Some(t(&format!("{day}T23:59:59Z")));
        for today in [
            "Can you approve the budget today?",
            "Lunch today?",
            "Could you send it by EOD?",
            "今天能看一下吗？",
        ] {
            assert_eq!(due(today), end_of("2026-12-15"), "{today}");
        }
        for tomorrow in ["Are you free today or tomorrow?", "明天有空吗？"] {
            assert_eq!(due(tomorrow), end_of("2026-12-16"), "{tomorrow}");
        }
        // A deadline it states is the date, and a day it only mentions is not.
        let friday = "Can you send today's numbers, or tomorrow's, by Friday?";
        assert_eq!(due(friday), end_of("2026-12-18"));
        assert_eq!(due("Can you send today's numbers?"), None);
        assert_eq!(due("Can you send today’s numbers?"), None);
    }

    #[test]
    fn the_messages_own_day_is_the_one_in_your_time_zone() {
        // Tuesday 23:00 in New York is already Wednesday in UTC.
        let sent = t("2026-12-16T04:00:00Z");
        let new_york = TimeZone::get("America/New_York").unwrap();
        assert_eq!(
            due_by_day("Can you look by Wednesday?", sent, &new_york),
            Some(t("2026-12-16T23:59:59Z"))
        );
        assert_eq!(
            due_by_day("Can you look by Wednesday?", sent, &TimeZone::UTC),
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
            "Schema review for Kestrel, batch 6: can you look before Wednesday?"
        );
        // It was read "You can you approve the budget today?".
        for said in ["<@sam> can you approve it?", "<@sam>, can you approve it?"] {
            assert_eq!(mentions_named(said, &name), "Can you approve it?");
        }
        assert_eq!(
            mentions_named("<@U0INES> is off", &name),
            "Ines Vale is off"
        );
        assert_eq!(mentions_named("<@sam>", &name), "You");
        assert_eq!(
            mentions_named("<@sam> can you ask <@U0INES>?", &name),
            "Can you ask Ines Vale?"
        );
        assert_eq!(
            mentions_named("<@sam> and <@U0INES> can you look?", &name),
            "You and Ines Vale can you look?"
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
            "大家好，",
            "各位同事：",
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
