//! Notes on your wording, and variations of your draft (Builds 2 and 7). Both read your
//! draft alone: nothing here is given a card, a sample or a prediction, so neither can
//! imply a reaction the gate withholds. A note quotes the words you wrote and says what
//! to change; a variation rewrites the draft and leaves a placeholder in brackets wherever
//! only you know what goes there. The app never invents a date, a plan or a name.

use serde::{Deserialize, Serialize};

use super::Channel;
use crate::situations::asks::{by_rule, rule::sentences};

/// What a note is drawn from: your draft, never a prediction.
pub const DRAFT: &str = "your draft";

/// One note on your wording.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Note {
    /// The words of your draft it is about, as you wrote them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    pub note: String,
    /// Always [`DRAFT`].
    pub basis: &'static str,
}

/// Words that put off a date without giving one.
const VAGUE: &[&str] = &[
    "as soon as possible",
    "in a bit",
    "in a while",
    "at some point",
    "a few days",
    "a couple of days",
    "a few weeks",
    "a couple of weeks",
    "soon",
    "shortly",
    "asap",
    "later",
    "sometime",
    "eventually",
];

/// Words that name a day.
const DAYS: &[&str] = &[
    "today",
    "tonight",
    "tomorrow",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Words a time follows: `by 5pm`, `before 3 March`.
const BY: &[&str] = &["by", "before", "on", "at", "until"];

/// Days in Chinese, and what a weekday or a date is written with: 周三, 星期三, 3月5号.
const DAYS_CHINESE: &[&str] = &["今天", "今晚", "明天", "明早", "后天", "月底", "年底"];
const WEEK: &[&str] = &["周", "星期", "礼拜"];
const WEEKDAYS: &[char] = &['一', '二', '三', '四', '五', '六', '日', '天'];
const DATED: &[char] = &['月', '号', '日', '点'];

/// Whether a draft in Chinese names a day, a date or an hour.
fn names_a_time_in_chinese(draft: &str) -> bool {
    let after = |start: &str, of: &[char]| {
        let ends = draft.match_indices(start).map(|(at, s)| at + s.len());
        ends.into_iter().any(|end| draft[end..].starts_with(of))
    };
    let mut figures = (0..10).map(|n: u8| n.to_string());
    DAYS_CHINESE.iter().any(|day| draft.contains(day))
        || WEEK.iter().any(|week| after(week, WEEKDAYS))
        || figures.any(|figure| after(&figure, DATED))
}

/// Whether the draft already names a time: a day or a month, or a figure after `by`,
/// `before`, `on`, `at` or `until`.
fn names_a_time(draft: &str) -> bool {
    let words = tokens(draft);
    names_a_time_in_chinese(draft)
        || words.iter().enumerate().any(|(i, w)| {
            DAYS.contains(&w.2.as_str())
                || (BY.contains(&w.2.as_str())
                    && words
                        .get(i + 1)
                        .is_some_and(|next| next.2.starts_with(|c: char| c.is_ascii_digit())))
        })
}

/// Words that make a figure a guess.
const ABOUT: &[&str] = &["about", "around", "roughly", "approximately", "maybe"];

const UNITS: &[&str] = &[
    "hour", "hours", "day", "days", "week", "weeks", "month", "months",
];

const NUMBERS: &[&str] = &[
    "a", "an", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];

/// Words that soften what you ask.
const HEDGES: &[&str] = &[
    "just wanted",
    "i was wondering",
    "sorry to bother",
    "perhaps",
    "hopefully",
    "sort of",
    "kind of",
];

/// Words that ask for something.
const ASKS: &[&str] = &[
    "?",
    "please",
    "can you",
    "could you",
    "would you",
    "will you",
    "let me know",
    "can i",
    "could i",
    "can we",
    "shall we",
];

/// Past this many words, a note says to cut.
pub const LONG: usize = 120;

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'\''
}

/// Every place `phrase` stands as whole words in `lower`, as byte ranges.
fn find_all(lower: &str, phrase: &str) -> Vec<(usize, usize)> {
    let bytes = lower.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find(phrase) {
        let start = from + i;
        let end = start + phrase.len();
        let before = start == 0 || !is_word_byte(bytes[start - 1]);
        let after = end == bytes.len() || !is_word_byte(bytes[end]);
        let p = phrase.as_bytes();
        let edges_are_words = is_word_byte(p[0]) && is_word_byte(p[p.len() - 1]);
        if !edges_are_words || (before && after) {
            out.push((start, end));
        }
        from = end;
    }
    out
}

/// The words of a text, each with where it stands, lowercased. Only ASCII letters and
/// digits make a word, so every offset falls between characters.
fn tokens(text: &str) -> Vec<(usize, usize, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_word_byte(bytes[i]) {
            let s = i;
            while i < bytes.len() && is_word_byte(bytes[i]) {
                i += 1;
            }
            out.push((s, i, text[s..i].to_ascii_lowercase()));
        } else {
            i += 1;
        }
    }
    out
}

/// A vague time, or a guessed figure: where it stands in the draft, and whether it is a
/// guessed figure (`about two weeks`) rather than no figure at all (`soon`).
fn vague_times(draft: &str) -> Vec<(usize, usize, bool)> {
    // Lowercased byte for byte, so offsets into it are offsets into the draft.
    let lower = draft.to_ascii_lowercase();
    let mut found: Vec<(usize, usize, bool)> = Vec::new();
    let words = tokens(draft);
    let word = |j: usize| words.get(j).map(|w| w.2.as_str());
    for i in 0..words.len() {
        if !ABOUT.contains(&words[i].2.as_str()) {
            continue;
        }
        // `about two weeks`, `about 3 days`, `about a few weeks`, `about a couple of days`
        let mut j = i + 1;
        match (word(j), word(j + 1)) {
            (Some("a"), Some("few")) => j += 2,
            (Some("a"), Some("couple")) => {
                j += 2;
                if word(j) == Some("of") {
                    j += 1;
                }
            }
            (Some(n), _) if NUMBERS.contains(&n) || n.bytes().all(|b| b.is_ascii_digit()) => j += 1,
            _ => continue,
        }
        if word(j).is_some_and(|u| UNITS.contains(&u)) {
            found.push((words[i].0, words[j].1, true));
        }
    }
    for phrase in VAGUE {
        found.extend(
            find_all(&lower, phrase)
                .into_iter()
                .map(|(s, e)| (s, e, false)),
        );
    }
    // Keep the longest of any that overlap, in the order they stand.
    found.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut kept: Vec<(usize, usize, bool)> = Vec::new();
    for f in found {
        if kept.last().is_none_or(|k| f.0 >= k.1) {
            kept.push(f);
        }
    }
    kept
}

/// The rule that finds an ask in a message also reads Chinese.
fn asks(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ASKS.iter().any(|a| !find_all(&lower, a).is_empty()) || by_rule(text).next().is_some()
}

/// What the words of a draft show, for a point of a guide to be checked against (issue
/// #337). Read from the draft alone, as the notes are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub words: usize,
    /// Whether it is longer than [`LONG`].
    pub long: bool,
    /// The sentences that ask for something.
    pub asks: usize,
    /// Whether the first sentence after a greeting asks. None when it has one sentence, or
    /// asks nothing.
    pub opens_with_ask: Option<bool>,
    pub names_a_time: bool,
}

/// Words a greeting starts with.
const GREETINGS: &[&str] = &["hi", "hello", "hey", "dear", "morning", "good"];

pub fn reading(draft: &str) -> Reading {
    let mut said = sentences(draft);
    let greets = said.first().is_some_and(|first| {
        let words = tokens(first);
        words.len() <= 4
            && words
                .first()
                .is_some_and(|w| GREETINGS.contains(&w.2.as_str()))
    });
    if greets {
        said.remove(0);
    }
    let asking: Vec<bool> = said.iter().map(|s| asks(s)).collect();
    let count = asking.iter().filter(|a| **a).count();
    let words = draft.split_whitespace().count();
    Reading {
        words,
        long: words > LONG,
        asks: count,
        opens_with_ask: (asking.len() > 1 && count > 0).then(|| asking[0]),
        names_a_time: names_a_time(draft),
    }
}

/// Notes on the words of a draft, read from the draft alone. One that `answers` an ask of
/// theirs needs no ask of its own.
pub fn notes(draft: &str, answers: bool) -> Vec<Note> {
    let mut out = Vec::new();
    let note = |words: Option<&str>, text: String| Note {
        words: words.map(str::to_owned),
        note: text,
        basis: DRAFT,
    };
    for (s, e, guessed) in vague_times(draft) {
        let words = &draft[s..e];
        out.push(note(
            Some(words),
            if guessed {
                format!("“{words}” is a guess. Give a range: the earliest and the latest.")
            } else {
                format!("Give a date range for “{words}”.")
            },
        ));
    }
    let lower = draft.to_ascii_lowercase();
    for hedge in HEDGES {
        if let Some((s, e)) = find_all(&lower, hedge).first() {
            let words = &draft[*s..*e];
            out.push(note(
                Some(words),
                format!("“{words}” softens what you ask. Say it plainly."),
            ));
        }
    }
    let said = sentences(draft);
    if !said.is_empty() && !asks(draft) {
        if !answers {
            out.push(note(
                None,
                "There is no ask in it. If you want something back, say what, and by when.".into(),
            ));
        }
    } else if said.len() >= 3
        && let Some(first) = said.iter().position(|s| asks(s))
        && first == said.len() - 1
    {
        out.push(note(
            Some(&said[first]),
            format!(
                "The ask comes after {} sentences. Put it first.",
                said.len() - 1
            ),
        ));
    }
    let words = draft.split_whitespace().count();
    if words > LONG {
        out.push(note(
            None,
            format!("It runs to {words} words. Cut it to what they need to answer."),
        ));
    }
    out
}

/// A rewrite "Try a variation" offers, in either mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Variation {
    DateRange,
    PlanFirst,
    Email,
    BriefFirst,
}

impl Variation {
    pub const ALL: [Variation; 4] = [
        Variation::DateRange,
        Variation::PlanFirst,
        Variation::Email,
        Variation::BriefFirst,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Variation::DateRange => "date_range",
            Variation::PlanFirst => "plan_first",
            Variation::Email => "email",
            Variation::BriefFirst => "brief_first",
        }
    }

    pub fn parse(text: &str) -> Option<Variation> {
        Variation::ALL.into_iter().find(|v| v.name() == text)
    }

    /// The chip, as the screen and the command show it.
    pub fn label(self, someone: Option<&str>) -> String {
        match self {
            Variation::DateRange => "Add a date range".into(),
            Variation::PlanFirst => "Open with the plan".into(),
            Variation::Email => "Send as email".into(),
            Variation::BriefFirst => format!("Brief {} first", someone.unwrap_or("someone")),
        }
    }
}

/// A draft rewritten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Varied {
    pub variation: Variation,
    pub draft: String,
    pub channel: Channel,
    /// What changed, and what is left for you to fill in.
    pub note: String,
}

/// The placeholder for a date only you know.
const DATE: &str = "[date]";

/// Rewrite `draft`, written to `to` on `channel`. `someone` is who to brief first, when
/// one is known.
pub fn vary(
    draft: &str,
    variation: Variation,
    to: &str,
    channel: Channel,
    someone: Option<&str>,
) -> Varied {
    let draft = draft.trim();
    let (text, channel, note) = match variation {
        Variation::DateRange => {
            let found = vague_times(draft);
            if found.is_empty() && names_a_time(draft) {
                (
                    draft.to_owned(),
                    channel,
                    "It already gives a time, so no range was added.".to_owned(),
                )
            } else if found.is_empty() {
                (
                    format!("{draft} I expect it between {DATE} and {DATE}."),
                    channel,
                    "Added a range at the end. Fill in both dates before you send it.".to_owned(),
                )
            } else {
                let mut text = String::new();
                let mut at = 0;
                for (s, e, guessed) in &found {
                    text.push_str(&draft[at..*s]);
                    if *guessed {
                        // "about two weeks" becomes "[fewest] to [most] weeks".
                        let unit = draft[*s..*e].split_whitespace().last().unwrap_or("");
                        text.push_str(&format!("[fewest] to [most] {unit}"));
                    } else {
                        text.push_str(&format!("between {DATE} and {DATE}"));
                    }
                    at = *e;
                }
                text.push_str(&draft[at..]);
                (
                    text,
                    channel,
                    "Each vague time is now a range. Fill in the bounds before you send it."
                        .to_owned(),
                )
            }
        }
        Variation::PlanFirst => {
            let mut said = sentences(draft);
            match said
                .iter()
                .position(|s| !find_all(&s.to_ascii_lowercase(), "plan").is_empty())
            {
                Some(0) => (
                    draft.to_owned(),
                    channel,
                    "It already opens with the plan.".to_owned(),
                ),
                Some(i) => {
                    let plan = said.remove(i);
                    said.insert(0, plan);
                    (
                        said.join(" "),
                        channel,
                        "The sentence about the plan now comes first.".to_owned(),
                    )
                }
                None => (
                    format!("My plan: [the plan, in one line]. {draft}"),
                    channel,
                    "It now opens with a line for the plan. Write the plan in.".to_owned(),
                ),
            }
        }
        Variation::Email => {
            if draft.to_ascii_lowercase().starts_with("subject:") {
                (
                    draft.to_owned(),
                    Channel::Email,
                    "It is already written as an email.".to_owned(),
                )
            } else {
                let first = sentences(draft).into_iter().next().unwrap_or_default();
                let subject: String = first
                    .trim_end_matches(['.', '!', '?'])
                    .chars()
                    .take(60)
                    .collect();
                (
                    format!("Subject: {subject}\n\nHi {to},\n\n{draft}\n\nThanks,"),
                    Channel::Email,
                    "Sent as email: a subject line, a greeting and a sign-off.".to_owned(),
                )
            }
        }
        Variation::BriefFirst => {
            let who = someone.unwrap_or("[someone]");
            (
                format!("{draft} {who} has seen this already."),
                channel,
                if someone.is_some() {
                    format!("Brief {who} before you send this, so they hear it from you first.")
                } else {
                    "Name who you will brief first, and brief them before you send this.".to_owned()
                },
            )
        }
    };
    Varied {
        variation,
        draft: text,
        channel,
        note,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(draft: &str) -> Vec<Note> {
        super::notes(draft, false)
    }

    fn words(notes: &[Note]) -> Vec<Option<String>> {
        notes.iter().map(|n| n.words.clone()).collect()
    }

    #[test]
    fn a_vague_time_and_a_guessed_figure_each_get_a_note() {
        let n = notes("Can we talk? We will miss the 19th by about two weeks. I can fix it soon.");
        assert_eq!(
            words(&n),
            vec![Some("about two weeks".into()), Some("soon".into())]
        );
        assert!(n[0].note.contains("Give a range"), "{n:?}");
        assert!(n[1].note.contains("date range for “soon”"), "{n:?}");
        assert!(n.iter().all(|n| n.basis == DRAFT));
        // `soonest` is not `soon`; `about 3 days` is a guess.
        let n = notes("The soonest slot is in about 3 days. Can you take it?");
        assert_eq!(words(&n), vec![Some("about 3 days".into())]);
    }

    #[test]
    fn a_draft_with_no_ask_and_one_that_asks_last() {
        let n = notes("The cutover slipped.");
        assert_eq!(n.len(), 1);
        assert!(n[0].note.starts_with("There is no ask"), "{n:?}");
        let n = notes("The cutover slipped. Storage was the cause. Can you review the plan?");
        assert!(
            n.iter().any(|n| n.note.contains("after 2 sentences")),
            "{n:?}"
        );
        assert!(notes("Can you review the plan? The cutover slipped.").is_empty());
        // An answer needs no ask of its own.
        assert!(super::notes("I will send it on Friday.", true).is_empty());
    }

    #[test]
    fn a_draft_in_chinese_is_read_for_its_ask_and_its_day() {
        for asked in [
            "预算表下周三给你可以吗？",
            "预算我们什么时候对一下？",
            "麻烦你看一下第二部分",
        ] {
            assert_eq!(notes(asked), [], "{asked}");
        }
        let n = notes("预算表已经发了。");
        assert!(n[0].note.starts_with("There is no ask"), "{n:?}");
        for dated in [
            "下周三给你可以吗？",
            "明天能看一下吗？",
            "12月3号前可以吗？",
        ] {
            assert!(reading(dated).names_a_time, "{dated}");
        }
        assert!(!reading("这周能看一下吗？").names_a_time);
        // Each sentence is counted by itself, though no space stands between them.
        assert_eq!(reading("能看一下吗？能发给我吗？").asks, 2);
    }

    // Issue 337. What a point of a guide is checked against.
    #[test]
    fn a_reading_counts_the_asks_and_says_which_comes_first() {
        let r = reading(
            "Hi Ann,\nCan you review the plan? The cutover slipped. Please send the figures too.",
        );
        assert_eq!((r.asks, r.opens_with_ask), (2, Some(true)), "{r:?}");
        assert!(!r.names_a_time && !r.long, "{r:?}");
        let r = reading("The cutover slipped. Can you review the plan by Friday?");
        assert_eq!((r.asks, r.opens_with_ask), (1, Some(false)), "{r:?}");
        assert!(r.names_a_time);
        assert_eq!(reading("Can you review it?").opens_with_ask, None);
        assert_eq!(
            reading("The cutover slipped. It was storage.").opens_with_ask,
            None
        );
    }

    #[test]
    fn variations_rewrite_the_draft_and_leave_what_only_you_know_in_brackets() {
        let d = "We will miss the 19th by about two weeks. I have a plan that keeps the date.";
        let v = vary(d, Variation::DateRange, "ann", Channel::Message, None);
        assert_eq!(
            v.draft,
            "We will miss the 19th by [fewest] to [most] weeks. I have a plan that keeps the date."
        );
        let v = vary(d, Variation::PlanFirst, "ann", Channel::Message, None);
        assert!(v.draft.starts_with("I have a plan"), "{}", v.draft);
        let v = vary(d, Variation::Email, "ann", Channel::Message, None);
        assert_eq!(v.channel, Channel::Email);
        assert!(
            v.draft.starts_with("Subject: We will miss the 19th"),
            "{}",
            v.draft
        );
        assert!(v.draft.contains("Hi ann,"), "{}", v.draft);
        let v = vary(
            d,
            Variation::BriefFirst,
            "ann",
            Channel::Message,
            Some("ben"),
        );
        assert!(
            v.draft.ends_with("ben has seen this already."),
            "{}",
            v.draft
        );
        // #121. A draft that already names its time is left as it is.
        for dated in [
            "Could you review section two by Friday?",
            "Can we meet tomorrow?",
            "Please send it before 3 March.",
        ] {
            let v = vary(dated, Variation::DateRange, "ann", Channel::Message, None);
            assert_eq!(v.draft, dated, "{}", v.note);
            assert!(v.note.contains("already"), "{}", v.note);
        }
        let v = vary(
            "Could you review section two?",
            Variation::DateRange,
            "ann",
            Channel::Message,
            None,
        );
        assert!(
            v.draft.ends_with("between [date] and [date]."),
            "{}",
            v.draft
        );
        let v = vary("Soon.", Variation::DateRange, "ann", Channel::Email, None);
        assert_eq!(v.draft, "between [date] and [date].");
        assert_eq!(v.channel, Channel::Email);
    }
}
