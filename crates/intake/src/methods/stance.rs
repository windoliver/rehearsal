//! What a point speaks for or against (issue 337), and the plain rule that compares two of
//! them. A drafter records it and you confirm it when you accept the point. The rule reads
//! no meaning: two stances are compared only when they are on the same topic, and a text
//! with none of these words has no stance.
use serde::{Deserialize, Serialize};

/// One side of one topic: "ask late in the day", or a choice of a pack.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stance {
    /// The topic, or the choice.
    pub on: String,
    /// The side of the topic it is about. A choice has one: to take it.
    pub way: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub against: bool,
}

/// The only side of a choice.
pub const TAKE: &str = "take";

pub struct Way {
    pub id: &'static str,
    /// What it advises, as in "for asking late in the day".
    pub about: &'static str,
    words: &'static [&'static str],
}

pub struct Topic {
    pub id: &'static str,
    pub about: &'static str,
    pub ways: &'static [Way],
}

/// The time of day has a topic of its own name, because records show it too.
pub const TIME_OF_DAY: &str = "time_of_day";
pub const EARLY: &str = "early";
pub const LATE: &str = "late";

pub const TOPICS: &[Topic] = &[
    Topic {
        id: TIME_OF_DAY,
        about: "Time of day",
        ways: &[
            Way {
                id: EARLY,
                about: "early in the day",
                words: &[
                    "in the morning",
                    "early in the day",
                    "early in the morning",
                    "first thing",
                    "before noon",
                    "before lunch",
                    "next morning",
                    "mornings",
                    "start of the day",
                ],
            },
            Way {
                id: LATE,
                about: "late in the day",
                words: &[
                    "late in the day",
                    "in the afternoon",
                    "in the evening",
                    "end of the day",
                    "after lunch",
                    "after noon",
                    "late afternoon",
                    "at night",
                    "afternoons",
                    "evenings",
                ],
            },
        ],
    },
    Topic {
        id: "size_of_request",
        about: "How much to ask at once",
        ways: &[
            Way {
                id: "whole",
                about: "the whole request at once",
                words: &[
                    "in one message",
                    "in a single message",
                    "whole request",
                    "full request",
                    "all at once",
                    "everything at once",
                    "in one go",
                ],
            },
            Way {
                id: "steps",
                about: "one step at a time",
                words: &[
                    "in two steps",
                    "in three steps",
                    "in steps",
                    "in small steps",
                    "in parts",
                    "step by step",
                    "one step at a time",
                    "one thing at a time",
                    "small request first",
                    "small ask first",
                    "break the request",
                    "split the request",
                ],
            },
        ],
    },
    Topic {
        id: "follow_up",
        about: "When to follow up",
        ways: &[
            Way {
                id: "soon",
                about: "a quick follow-up",
                words: &[
                    "follow up the same day",
                    "follow up within a day",
                    "follow up quickly",
                    "follow up soon",
                    "follow up early",
                    "remind them early",
                    "chase early",
                ],
            },
            Way {
                id: "wait",
                about: "time before a follow-up",
                words: &[
                    "wait before following up",
                    "wait before you follow up",
                    "wait a few days",
                    "wait a week",
                    "give them time",
                    "leave them time",
                ],
            },
        ],
    },
    Topic {
        id: "length",
        about: "Length of the message",
        ways: &[
            Way {
                id: "short",
                about: "a short message",
                words: &[
                    "short message",
                    "short messages",
                    "keep it short",
                    "keep the message short",
                    "keep it brief",
                    "be brief",
                    "in one line",
                ],
            },
            Way {
                id: "long",
                about: "a detailed message",
                words: &[
                    "long message",
                    "long messages",
                    "in full detail",
                    "full detail",
                    "all the detail",
                    "in detail",
                    "full context",
                ],
            },
        ],
    },
    Topic {
        id: "opening",
        about: "What comes first",
        ways: &[
            Way {
                id: "ask",
                about: "the request first",
                words: &[
                    "lead with the ask",
                    "lead with the request",
                    "start with the ask",
                    "start with the request",
                    "open with the request",
                    "put the ask first",
                    "put the request first",
                    "say what you need first",
                ],
            },
            Way {
                id: "context",
                about: "the context first",
                words: &[
                    "context first",
                    "background first",
                    "reason first",
                    "start with the context",
                    "start with the background",
                    "explain why first",
                ],
            },
        ],
    },
    Topic {
        id: "channel",
        about: "How to reach them",
        ways: &[
            Way {
                id: "write",
                about: "writing",
                words: &["in writing", "by email", "by message", "write to them"],
            },
            Way {
                id: "talk",
                about: "talking",
                words: &[
                    "in person",
                    "face to face",
                    "by phone",
                    "on a call",
                    "call them",
                    "talk to them",
                ],
            },
        ],
    },
    Topic {
        id: "deadline",
        about: "A date for the answer",
        ways: &[
            Way {
                id: "named",
                about: "a named date",
                words: &[
                    "name a date",
                    "give a date",
                    "set a date",
                    "set a deadline",
                    "give a deadline",
                    "state a deadline",
                    "say by when",
                ],
            },
            Way {
                id: "open",
                about: "no date",
                words: &[
                    "leave the date open",
                    "without a deadline",
                    "without a date",
                    "no deadline",
                ],
            },
        ],
    },
    Topic {
        id: "audience",
        about: "Who sees it",
        ways: &[
            Way {
                id: "private",
                about: "a private message",
                words: &["in private", "privately", "one to one"],
            },
            Way {
                id: "public",
                about: "a message others see",
                words: &[
                    "in public",
                    "publicly",
                    "in front of others",
                    "in front of the team",
                    "in the group",
                ],
            },
        ],
    },
];

/// The words an instruction starts with.
const TELLS: &[&str] = &[
    "agree", "always", "answer", "approach", "ask", "avoid", "begin", "break", "bring", "call",
    "chase", "choose", "deliver", "do", "don't", "email", "explain", "follow", "give", "hold",
    "keep", "lead", "leave", "let", "make", "meet", "message", "name", "never", "offer", "open",
    "pick", "prefer", "put", "raise", "reach", "remind", "reply", "say", "send", "set", "share",
    "show", "speak", "split", "start", "state", "stop", "take", "talk", "tell", "try", "use",
    "wait", "write",
];

/// Whether a sentence tells the reader what to do. "On a call you lose the written words"
/// names a side of a topic and does not advise it.
pub fn advises(text: &str) -> bool {
    let text = plain(text);
    let first = text.split_whitespace().next().unwrap_or_default();
    TELLS.contains(&first)
}

/// The words of a text, lower case, with one space around each.
fn plain(text: &str) -> String {
    let mut out = String::from(" ");
    for word in text
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '’')))
        .filter(|w| !w.is_empty())
    {
        out.push_str(&word.to_lowercase().replace('’', "'"));
        out.push(' ');
    }
    out
}

/// Whether the words just before turn what follows into its opposite.
fn negated(before: &str) -> bool {
    let words: Vec<&str> = before.split_whitespace().collect();
    let near = &words[words.len().saturating_sub(5)..];
    near.iter().any(|w| {
        matches!(
            *w,
            "not"
                | "never"
                | "avoid"
                | "stop"
                | "don't"
                | "doesn't"
                | "won't"
                | "rarely"
                | "seldom"
                | "without"
        )
    }) || near.ends_with(&["instead", "of"])
        || near.ends_with(&["rather", "than"])
        || near
            .windows(2)
            .any(|w| w == ["rather", "than"] || w == ["instead", "of"])
}

/// What a text speaks for or against, by its own words. The first side it speaks for
/// counts before one it speaks against, as in "in two steps, not all at once".
pub fn read(text: &str) -> Option<Stance> {
    let mut found: Vec<(bool, usize, usize, Stance)> = Vec::new();
    // A sentence at a time, so that "not" in one does not turn the next.
    let mut from = 0;
    for sentence in text.split(['.', ';', '!', '?', '\n']) {
        let plain = plain(sentence);
        for topic in TOPICS {
            for way in topic.ways {
                for words in way.words {
                    let Some(at) = plain.find(&format!(" {words} ")) else {
                        continue;
                    };
                    let against = negated(&plain[..at]);
                    found.push((
                        against,
                        from + at,
                        usize::MAX - words.len(),
                        Stance {
                            on: topic.id.into(),
                            way: way.id.into(),
                            against,
                        },
                    ));
                }
            }
        }
        from += sentence.len() + 1;
    }
    found.into_iter().min().map(|(.., stance)| stance)
}

impl Stance {
    /// Speaking for or against a choice of a pack.
    pub fn choice(id: &str, against: bool) -> Stance {
        Stance {
            on: id.into(),
            way: TAKE.into(),
            against,
        }
    }

    /// The plain rule. On one topic, two sides are opposite when each speaks for its own,
    /// or when one speaks for a side and the other against the same side.
    pub fn opposes(&self, other: &Stance) -> bool {
        self.on == other.on
            && if self.way == other.way {
                self.against != other.against
            } else {
                !self.against && !other.against
            }
    }

    /// The topic and the side in words. A choice has its own words, which a pack holds.
    pub fn topic(&self) -> Option<(&'static Topic, &'static Way)> {
        let topic = TOPICS.iter().find(|t| t.id == self.on)?;
        Some((topic, topic.ways.iter().find(|w| w.id == self.way)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stance(on: &str, way: &str, against: bool) -> Option<Stance> {
        Some(Stance {
            on: on.into(),
            way: way.into(),
            against,
        })
    }

    #[test]
    fn plain_words_say_which_side_a_text_is_on() {
        for (text, want) in [
            ("Ask late in the day.", stance(TIME_OF_DAY, LATE, false)),
            ("Answers in the morning", stance(TIME_OF_DAY, EARLY, false)),
            (
                "Never ask late in the day.",
                stance(TIME_OF_DAY, LATE, true),
            ),
            (
                "Put the whole request in one message.",
                stance("size_of_request", "whole", false),
            ),
            (
                "Ask in two steps.",
                stance("size_of_request", "steps", false),
            ),
            (
                "Do not send everything at once; ask in two steps.",
                stance("size_of_request", "steps", false),
            ),
            (
                "Ask in steps rather than all at once.",
                stance("size_of_request", "steps", false),
            ),
            ("Name one owner for each task.", None),
            // Words inside other words are not the words.
            ("Take part in stepsister plays.", None),
        ] {
            assert_eq!(read(text), want, "{text}");
        }
    }

    #[test]
    fn two_sides_are_opposite_only_on_one_topic() {
        let read = |text| read(text).unwrap();
        let whole = read("Put the whole request in one message.");
        let steps = read("Ask in two steps.");
        let never_steps = read("Never ask in two steps.");
        let late = read("Ask late in the day.");
        assert!(whole.opposes(&steps) && steps.opposes(&whole));
        assert!(steps.opposes(&never_steps));
        // Against one side and for the other is the same advice.
        assert!(!whole.opposes(&never_steps));
        assert!(!whole.opposes(&late) && !whole.opposes(&whole));
        let take = Stance::choice("people/person_send_now", false);
        assert!(take.opposes(&Stance::choice("people/person_send_now", true)));
        assert!(!take.opposes(&Stance::choice("people/person_ask_them", false)));
    }
}
