//! The language of one message, read in code: its script first, then, for the Latin
//! script, which language's common words it holds most. A message too short or too mixed
//! to tell has none, and is not counted for the language line.

use std::collections::BTreeMap;

use super::measure::ideograph;

/// Common short words of each language read in the Latin script. A word may be in two
/// lists; the language with the most words in a message is its language, if it leads.
const COMMON: &[(&str, &[&str])] = &[
    (
        "English",
        &[
            "the", "and", "is", "are", "you", "to", "of", "for", "it", "this", "that", "with",
            "can", "could", "please", "have", "will", "we", "would", "be", "not", "my", "your",
            "on", "if", "what", "when", "thanks",
        ],
    ),
    (
        "German",
        &[
            "der",
            "die",
            "das",
            "und",
            "ist",
            "nicht",
            "ich",
            "du",
            "sie",
            "wir",
            "mit",
            "auf",
            "für",
            "bitte",
            "kannst",
            "könntest",
            "ein",
            "eine",
            "zu",
            "es",
            "mir",
            "dir",
            "dich",
            "noch",
            "wenn",
            "auch",
            "schon",
            "danke",
            "hallo",
            "aber",
            "oder",
            "sind",
        ],
    ),
    (
        "French",
        &[
            "le", "la", "les", "et", "est", "je", "tu", "vous", "nous", "pas", "pour", "avec",
            "une", "des", "du", "que", "merci", "peux", "pourrais", "ce", "cette", "sont", "mais",
            "ou", "bonjour", "salut", "très", "il", "elle",
        ],
    ),
    (
        "Spanish",
        &[
            "el", "los", "las", "y", "es", "que", "por", "para", "con", "una", "no", "puedes",
            "podrías", "gracias", "hola", "está", "lo", "se", "pero", "muy", "estoy", "tengo",
            "del", "al", "también", "mañana",
        ],
    ),
    (
        "Portuguese",
        &[
            "o", "os", "as", "e", "é", "que", "para", "com", "uma", "não", "você", "obrigado",
            "obrigada", "pode", "podes", "está", "do", "da", "em", "um", "mas", "muito", "olá",
            "também", "amanhã",
        ],
    ),
    (
        "Italian",
        &[
            "il", "gli", "e", "è", "che", "di", "per", "con", "una", "non", "puoi", "potresti",
            "grazie", "ciao", "sono", "del", "della", "mi", "un", "ma", "anche", "domani", "molto",
            "questo",
        ],
    ),
    (
        "Dutch",
        &[
            "de", "het", "een", "en", "is", "niet", "ik", "je", "jij", "we", "met", "voor", "op",
            "van", "kun", "kunt", "bedankt", "dat", "die", "te", "maar", "ook", "graag", "hallo",
            "dank", "morgen",
        ],
    ),
];

/// A message's language in the Latin script: the language with the most common words in
/// it, with at least two, ahead of every other.
fn latin(text: &str) -> Option<&'static str> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut scores: Vec<(usize, &str)> = COMMON
        .iter()
        .map(|(name, common)| {
            let n = words
                .iter()
                .filter(|w| common.contains(&w.as_str()))
                .count();
            (n, *name)
        })
        .collect();
    scores.sort_by_key(|&(n, _)| std::cmp::Reverse(n));
    match scores.as_slice() {
        [(best, name), (second, _), ..] if *best >= 2 && best > second => Some(name),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Script {
    Latin,
    Han,
    Kana,
    Hangul,
    Cyrillic,
    Greek,
    Arabic,
    Hebrew,
    Devanagari,
    Thai,
}

fn script(c: char) -> Option<Script> {
    Some(match c as u32 {
        0x3040..=0x30FF => Script::Kana,
        _ if ideograph(c) => Script::Han,
        0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => Script::Hangul,
        0x0400..=0x04FF => Script::Cyrillic,
        0x0370..=0x03FF => Script::Greek,
        0x0600..=0x06FF => Script::Arabic,
        0x0590..=0x05FF => Script::Hebrew,
        0x0900..=0x097F => Script::Devanagari,
        0x0E00..=0x0E7F => Script::Thai,
        _ if c.is_ascii_alphabetic() || (c.is_alphabetic() && (c as u32) < 0x0250) => Script::Latin,
        _ => return None,
    })
}

/// The language a message is written in, if it can be told. Words are counted by
/// script: each ideograph or kana is a word, and every other word goes to the script of
/// its first letter.
pub(crate) fn language(text: &str) -> Option<&'static str> {
    let mut count: BTreeMap<Script, usize> = BTreeMap::new();
    for token in text.split_whitespace() {
        for c in token.chars().filter(|c| ideograph(*c)) {
            *count.entry(script(c)?).or_default() += 1;
        }
        if let Some(s) = token
            .chars()
            .filter(|c| c.is_alphabetic() && !ideograph(*c))
            .find_map(script)
        {
            *count.entry(s).or_default() += 1;
        }
    }
    let kana = count.get(&Script::Kana).copied().unwrap_or(0);
    let han = count.remove(&Script::Han).unwrap_or(0) + count.remove(&Script::Kana).unwrap_or(0);
    if han > 0 {
        count.insert(if kana > 0 { Script::Kana } else { Script::Han }, han);
    }
    let most = *count.values().max()?;
    let mut tops = count.iter().filter(|(_, n)| **n == most).map(|(s, _)| *s);
    let top = tops.next()?;
    if tops.next().is_some() {
        return None;
    }
    match top {
        Script::Latin => latin(text),
        Script::Han => Some("Chinese"),
        Script::Kana => Some("Japanese"),
        Script::Hangul => Some("Korean"),
        Script::Cyrillic => Some("Cyrillic script"),
        Script::Greek => Some("Greek"),
        Script::Arabic => Some("Arabic script"),
        Script::Hebrew => Some("Hebrew"),
        Script::Devanagari => Some("Devanagari script"),
        Script::Thai => Some("Thai"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_read_from_the_script_then_common_words() {
        assert_eq!(
            language("Hi Maya,\nCould you look over the seating plan before Friday?\nThanks"),
            Some("English")
        );
        assert_eq!(
            language("Hallo Maya, kannst du mir die Liste schicken? Danke"),
            Some("German")
        );
        assert_eq!(
            language("Bonjour, pourrais-tu vérifier le menu avec eux ? Merci"),
            Some("French")
        );
        assert_eq!(language("明天麻烦你看一下这个PR"), Some("Chinese"));
        assert_eq!(language("明日このPRを見てください"), Some("Japanese"));
        assert_eq!(language("내일 이것 좀 봐 주세요"), Some("Korean"));
        assert_eq!(
            language("Спасибо, посмотрю завтра"),
            Some("Cyrillic script")
        );
    }

    #[test]
    fn a_message_too_short_or_too_mixed_has_no_language() {
        assert_eq!(language("Thanks!"), None);
        assert_eq!(language("OK"), None);
        assert_eq!(language(""), None);
        assert_eq!(language("👍"), None);
    }
}
