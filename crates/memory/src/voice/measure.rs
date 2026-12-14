//! What your messages show of how you write, read in code from their text alone: length
//! in words, opening, closing, language and the phrase you ask with. No model reads them.
//!
//! A line is stated only when your messages show it: a general line needs [`SHOWN`]
//! messages and more than half of those read for it. A line for one reader needs
//! [`BY_READER`] messages to them alone and as many to everyone else; the reader's way
//! must hold in two thirds of their messages and in at most a third of the others' (for
//! length, most of theirs on one side of the others' middle, half again apart).

use std::collections::BTreeMap;

use kernel::nouns::{EntityId, EventId, SourceId, Time};

use super::language::language;
use super::{Cited, Measure};

/// A general line needs this many messages showing it.
pub const SHOWN: usize = 3;
/// A line for one reader needs this many messages to them, and to everyone else.
pub const BY_READER: usize = 3;

/// Han ideographs and kana: each is a word.
pub(crate) fn ideograph(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

/// Words in a text: each run between spaces that holds a letter or a digit, and each
/// ideograph or kana on its own.
pub(crate) fn words(text: &str) -> usize {
    text.split_whitespace()
        .map(|token| {
            let ideographs = token.chars().filter(|c| ideograph(*c)).count();
            let other = token.chars().any(|c| c.is_alphanumeric() && !ideograph(c));
            ideographs + usize::from(other)
        })
        .sum()
}

/// Lower case, without the marks around it.
fn bare(text: &str) -> String {
    text.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

/// What a message opens with: the first word of a greeting of at most three words, set
/// off by a comma, an exclamation mark, a colon or a line of its own. `None`: no
/// greeting.
pub(crate) fn opening(text: &str) -> Option<String> {
    let lines = lines(text);
    let first = *lines.first()?;
    let head = match first.find([',', '!', ':', '，', '！', '：']) {
        Some(i) => &first[..i],
        None if lines.len() > 1 => first,
        None => return None,
    };
    if !(1..=3).contains(&words(head)) {
        return None;
    }
    let word = bare(head.split_whitespace().next()?);
    (!word.is_empty()).then_some(word)
}

const ENDS: [char; 6] = ['.', '!', '?', '。', '！', '？'];

/// The last sentence of a line that holds more than one.
fn last_sentence(line: &str) -> Option<&str> {
    let body = line.trim_end_matches(|c: char| ENDS.contains(&c) || c.is_whitespace());
    let (i, c) = body.char_indices().rev().find(|(_, c)| ENDS.contains(c))?;
    Some(body[i + c.len_utf8()..].trim())
}

/// What a message closes with: a sign-off of at most three words, on a line of its own
/// (before a name of at most two words, when a comma ends it) or as the last sentence.
/// `None`: no sign-off.
pub(crate) fn closing(text: &str) -> Option<String> {
    let lines = lines(text);
    let last = *lines.last()?;
    let sign = match lines.len() {
        1 => last_sentence(last)?,
        n => {
            let before = lines[n - 2];
            if before.ends_with([',', '，']) && words(before) <= 3 && words(last) <= 2 {
                before
            } else if words(last) <= 3 {
                last
            } else {
                last_sentence(last)?
            }
        }
    };
    if !(1..=3).contains(&words(sign)) {
        return None;
    }
    let sign = bare(sign);
    (!sign.is_empty()).then_some(sign)
}

/// Phrases that ask for something, in the languages the card names.
const ASKS: &[&str] = &[
    "could you",
    "can you",
    "would you",
    "will you",
    "would you mind",
    "do you mind",
    "please",
    "let me know",
    "are you able to",
    "is it possible",
    "would it be possible",
    "can we",
    "could we",
    "i need you to",
    "kannst du",
    "könntest du",
    "können sie",
    "könnten sie",
    "würdest du",
    "bitte",
    "peux-tu",
    "pourrais-tu",
    "pouvez-vous",
    "pourriez-vous",
    "s'il te plaît",
    "s'il vous plaît",
    "merci de",
    "puedes",
    "podrías",
    "por favor",
    "请",
    "麻烦",
    "能不能",
    "可不可以",
    "能否",
    "帮我",
    "お願い",
    "ください",
];

/// A phrase in letters stands as whole words; one in ideographs may sit anywhere.
fn whole(text: &str, at: usize, phrase: &str) -> bool {
    if phrase.chars().next().is_some_and(ideograph) {
        return true;
    }
    let free = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() || ideograph(c));
    free(text[..at].chars().next_back()) && free(text[at + phrase.len()..].chars().next())
}

/// How a message asks for something. `None`: it asks nothing. `Some(None)`: it asks (a
/// question mark) in no listed phrase. Otherwise the listed phrase it asks with first;
/// of two at one place, the longer.
pub(crate) fn request(text: &str) -> Option<Option<&'static str>> {
    let lower = text.to_lowercase();
    let mut first: Option<(usize, &'static str)> = None;
    for &phrase in ASKS {
        let found = lower
            .match_indices(phrase)
            .map(|(at, _)| at)
            .find(|&at| whole(&lower, at, phrase));
        if let Some(at) = found
            && first.is_none_or(|(b, p)| at < b || (at == b && phrase.len() > p.len()))
        {
            first = Some((at, phrase));
        }
    }
    match first {
        Some((_, phrase)) => Some(Some(phrase)),
        None if text.contains(['?', '？']) => Some(None),
        None => None,
    }
}

/// One message you sent, as the card reads it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Read {
    pub record: EventId,
    pub source: SourceId,
    pub at: Time,
    /// The one person it was to, when its thread is about one person alone.
    pub reader: Option<EntityId>,
    pub words: usize,
    pub opening: Option<String>,
    pub closing: Option<String>,
    pub language: Option<&'static str>,
    pub request: Option<Option<&'static str>>,
}

impl Read {
    pub fn new(
        record: EventId,
        source: SourceId,
        at: Time,
        reader: Option<EntityId>,
        text: &str,
    ) -> Read {
        Read {
            record,
            source,
            at,
            reader,
            words: words(text),
            opening: opening(text),
            closing: closing(text),
            language: language(text),
            request: request(text),
        }
    }

    fn cited(&self) -> Cited {
        Cited {
            record: self.record.clone(),
            source: self.source.clone(),
            at: self.at,
        }
    }

    /// Its value for a measure read as a category: `None` when the message is not read
    /// for it, `Some(None)` when it shows no listed value.
    fn value(&self, m: Measure) -> Option<Option<&str>> {
        match m {
            Measure::Length => None,
            Measure::Opening => Some(self.opening.as_deref()),
            Measure::Closing => Some(self.closing.as_deref()),
            Measure::Language => self.language.map(Some),
            Measure::Request => self.request,
        }
    }
}

/// A line as read from your messages, before your edits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Built {
    pub measure: Measure,
    pub reader: Option<EntityId>,
    pub text: String,
    pub shown: usize,
    pub of: usize,
    pub records: Vec<Cited>,
}

/// The value at a share of a sorted list, by nearest rank.
fn at_share(sorted: &[usize], share: f64) -> usize {
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

fn sorted_words(reads: &[&Read]) -> Vec<usize> {
    let mut w: Vec<usize> = reads.iter().map(|r| r.words).collect();
    w.sort_unstable();
    w
}

/// "Hi" from "hi"; a phrase stays as it is.
fn shown_as(m: Measure, value: &str) -> String {
    if m == Measure::Request {
        return value.to_owned();
    }
    let mut c = value.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// What a line says a value is, in the words after "you": "open with “Hi”".
fn way(m: Measure, value: Option<&str>) -> Option<String> {
    Some(match (m, value) {
        (Measure::Opening, Some(v)) => format!("open with “{}”", shown_as(m, v)),
        (Measure::Opening, None) => "open without a greeting".into(),
        (Measure::Closing, Some(v)) => format!("close with “{}”", shown_as(m, v)),
        (Measure::Closing, None) => "end without a sign-off".into(),
        (Measure::Language, Some(v)) => format!("write in {v}"),
        (Measure::Request, Some(v)) => format!("ask with “{v}”"),
        (Measure::Language | Measure::Request | Measure::Length, _) => return None,
    })
}

/// What "of" counts for a measure.
fn unit(m: Measure) -> &'static str {
    match m {
        Measure::Request => "requests",
        _ => "messages",
    }
}

/// The most common value among messages read for a measure, if one value alone is most
/// common: its count, and the messages showing it.
fn top<'a>(reads: &[&'a Read], m: Measure) -> Option<(Option<&'a str>, Vec<&'a Read>)> {
    let mut by: BTreeMap<Option<&str>, Vec<&Read>> = BTreeMap::new();
    for &r in reads {
        if let Some(v) = r.value(m) {
            by.entry(v).or_default().push(r);
        }
    }
    let most = by.values().map(Vec::len).max()?;
    let mut tops = by.into_iter().filter(|(_, rs)| rs.len() == most);
    let first = tops.next()?;
    tops.next().is_none().then_some(first)
}

fn read_for(reads: &[&Read], m: Measure) -> usize {
    reads.iter().filter(|r| r.value(m).is_some()).count()
}

fn general(reads: &[&Read], m: Measure) -> Option<Built> {
    if m == Measure::Length {
        if reads.len() < SHOWN {
            return None;
        }
        let w = sorted_words(reads);
        return Some(Built {
            measure: m,
            reader: None,
            text: format!(
                "Your messages run about {} words; half of them between {} and {}.",
                at_share(&w, 0.5),
                at_share(&w, 0.25),
                at_share(&w, 0.75)
            ),
            shown: reads.len(),
            of: reads.len(),
            records: reads.iter().map(|r| r.cited()).collect(),
        });
    }
    let of = read_for(reads, m);
    let (value, showing) = top(reads, m)?;
    let way = way(m, value)?;
    let shown = showing.len();
    (shown >= SHOWN && 2 * shown > of).then(|| Built {
        measure: m,
        reader: None,
        text: format!("You {way} in {shown} of {of} {}.", unit(m)),
        shown,
        of,
        records: showing.iter().map(|r| r.cited()).collect(),
    })
}

fn by_reader(to: &[&Read], others: &[&Read], reader: &EntityId, m: Measure) -> Option<Built> {
    if m == Measure::Length {
        if to.len() < BY_READER || others.len() < BY_READER {
            return None;
        }
        let (w, o) = (sorted_words(to), sorted_words(others));
        let (mid, theirs) = (at_share(&w, 0.5), at_share(&o, 0.5));
        let (shorter, longer) = (
            at_share(&w, 0.75) < theirs && 3 * mid <= 2 * theirs,
            at_share(&w, 0.25) > theirs && 2 * mid >= 3 * theirs,
        );
        if !shorter && !longer {
            return None;
        }
        let showing: Vec<&&Read> = to
            .iter()
            .filter(|r| (r.words < theirs) == shorter)
            .collect();
        return Some(Built {
            measure: m,
            reader: Some(reader.clone()),
            text: format!(
                "To {reader} your messages are {}: about {mid} words, against {theirs} to everyone else.",
                if shorter { "shorter" } else { "longer" }
            ),
            shown: showing.len(),
            of: to.len(),
            records: showing.iter().map(|r| r.cited()).collect(),
        });
    }
    let (of, of_others) = (read_for(to, m), read_for(others, m));
    if of < BY_READER || of_others < BY_READER {
        return None;
    }
    let (value, showing) = top(to, m)?;
    let way = way(m, value)?;
    let shown = showing.len();
    let elsewhere = others.iter().filter(|r| r.value(m) == Some(value)).count();
    (shown >= SHOWN && 3 * shown >= 2 * of && 3 * elsewhere <= of_others).then(|| Built {
        measure: m,
        reader: Some(reader.clone()),
        text: format!(
            "To {reader} you {way} in {shown} of {of} {}; to everyone else in {elsewhere} of {of_others}.",
            unit(m)
        ),
        shown,
        of,
        records: showing.iter().map(|r| r.cited()).collect(),
    })
}

/// The lines your messages show: the general ones in the order of [`Measure::ALL`],
/// then each reader's, by reader.
pub(crate) fn lines_of(reads: &[Read]) -> Vec<Built> {
    let all: Vec<&Read> = reads.iter().collect();
    let mut out: Vec<Built> = Measure::ALL
        .iter()
        .filter_map(|&m| general(&all, m))
        .collect();
    let mut readers: BTreeMap<&EntityId, Vec<&Read>> = BTreeMap::new();
    for r in reads {
        if let Some(reader) = &r.reader {
            readers.entry(reader).or_default().push(r);
        }
    }
    for (reader, to) in readers {
        let others: Vec<&Read> = reads
            .iter()
            .filter(|r| r.reader.as_ref() != Some(reader))
            .collect();
        out.extend(
            Measure::ALL
                .iter()
                .filter_map(|&m| by_reader(&to, &others, reader, m)),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_count_runs_between_spaces_and_each_ideograph() {
        assert_eq!(words("Could you look over it?"), 5);
        assert_eq!(words("  — Hi,  Maya —  "), 2);
        assert_eq!(words("请帮我看一下PR"), 7);
        assert_eq!(words(""), 0);
    }

    #[test]
    fn an_opening_is_a_short_greeting_set_off_from_the_message() {
        assert_eq!(opening("Hi Maya,\nCould you call?").as_deref(), Some("hi"));
        assert_eq!(opening("Hey! Quick question").as_deref(), Some("hey"));
        assert_eq!(
            opening("Morning\nThe plan is attached.").as_deref(),
            Some("morning")
        );
        assert_eq!(opening("你好，请帮我看一下").as_deref(), Some("你好"));
        assert_eq!(opening("Could you look over the plan today?"), None);
        assert_eq!(
            opening("Thanks for sending the plan so quickly, it works."),
            None
        );
        assert_eq!(opening(""), None);
    }

    #[test]
    fn a_closing_is_a_short_sign_off_before_a_name_or_as_the_last_sentence() {
        assert_eq!(
            closing("Hi,\nCould you call?\nThanks").as_deref(),
            Some("thanks")
        );
        assert_eq!(
            closing("Could you call?\nBest,\nDan").as_deref(),
            Some("best")
        );
        assert_eq!(
            closing("Can you check it? Thanks!").as_deref(),
            Some("thanks")
        );
        assert_eq!(
            closing("Kannst du das prüfen? Danke").as_deref(),
            Some("danke")
        );
        assert_eq!(closing("Can you check it?"), None);
        assert_eq!(
            closing("Hi Maya,\nThe report is done and in the folder."),
            None
        );
    }

    #[test]
    fn a_request_is_named_by_the_first_listed_phrase_it_uses() {
        assert_eq!(
            request("Hi,\nCould you call? Please do."),
            Some(Some("could you"))
        );
        assert_eq!(
            request("Would you mind calling?"),
            Some(Some("would you mind"))
        );
        assert_eq!(request("I am pleased with it. Thoughts?"), Some(None));
        assert_eq!(
            request("Kannst du mir die Liste schicken?"),
            Some(Some("kannst du"))
        );
        assert_eq!(request("明天麻烦你看一下"), Some(Some("麻烦")));
        assert_eq!(request("The invoice is attached."), None);
    }

    fn read(n: usize, reader: Option<&str>, text: &str) -> Read {
        Read::new(
            EventId::new(format!("r{n}")),
            SourceId::new("mail"),
            Time(n as i64),
            reader.map(EntityId::new),
            text,
        )
    }

    #[test]
    fn a_general_line_needs_three_messages_and_more_than_half() {
        let mut reads: Vec<Read> = [
            "Hi,\nA.\nThanks",
            "Hi,\nB.\nThanks",
            "Hi,\nC.\nThanks",
            "Hey,\nD.\nThanks",
            "Hey,\nE.\nThanks",
            "Yo,\nF.\nThanks",
        ]
        .iter()
        .enumerate()
        .map(|(n, t)| read(n, None, t))
        .collect();
        let measures = |reads: &[Read]| -> Vec<Measure> {
            lines_of(reads).iter().map(|l| l.measure).collect()
        };
        assert!(
            !measures(&reads).contains(&Measure::Opening),
            "three of six is not more than half"
        );
        assert!(measures(&reads).contains(&Measure::Closing));
        reads[5] = read(5, None, "Hi,\nF.\nThanks");
        assert!(
            measures(&reads).contains(&Measure::Opening),
            "four of six is"
        );
        assert!(
            lines_of(&reads[..2]).is_empty(),
            "two messages show nothing"
        );
    }

    #[test]
    fn a_reader_line_needs_a_clear_difference() {
        let mut reads = Vec::new();
        for n in 0..3 {
            reads.push(read(
                n,
                Some("p/a"),
                "Hallo,\nkannst du mir die Liste schicken?\nDanke",
            ));
        }
        for n in 3..6 {
            reads.push(read(
                n,
                Some("p/b"),
                "Hi,\ncould you send me the list for the trip?\nThanks",
            ));
        }
        let lines = lines_of(&reads);
        let a = |m: Measure| {
            lines
                .iter()
                .any(|l| l.measure == m && l.reader == Some(EntityId::new("p/a")))
        };
        assert!(a(Measure::Language) && a(Measure::Opening) && a(Measure::Closing));
        assert!(
            !a(Measure::Length),
            "eight words against ten is no difference"
        );
        // One of the others in German too: still at most a third of them.
        reads[3] = read(
            3,
            Some("p/b"),
            "Hallo,\nkannst du mir die Liste schicken?\nDanke",
        );
        assert!(
            lines_of(&reads)
                .iter()
                .any(|l| l.measure == Measure::Language && l.reader == Some(EntityId::new("p/a")))
        );
        // Two of three: no longer a difference.
        reads[4] = read(
            4,
            Some("p/b"),
            "Hallo,\nkannst du mir die Liste schicken?\nDanke",
        );
        assert!(
            !lines_of(&reads)
                .iter()
                .any(|l| l.measure == Measure::Language && l.reader.is_some())
        );
    }
}
