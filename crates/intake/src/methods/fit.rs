//! Which of many points in use fit the words at hand. A guide of forty chapters gives
//! hundreds of points that all apply to a person, and an answer has room for a few.
//!
//! The rule reads no meaning. A message shows what it does by its words: "when will it be
//! ready" asks for a date, "I can't take this on" says no. A guide shows what a point is
//! for by its headings: "Your lead wants a date by tonight". Where both name the same
//! occasion the point fits, and the occasion is the reason given with it. When a message
//! does nothing the table knows, a point fits if it shares words with it that few other
//! points have. With neither, what you ask for brings up what a guide says of asking.
//! Otherwise no point fits.
use super::{extract, guide};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::LazyLock;

/// The words you are answering, the ones you are about to send, and any others that only
/// say what it is about, such as a question of yours.
#[derive(Clone, Copy, Debug, Default)]
pub struct AtHand<'a> {
    pub theirs: &'a str,
    pub yours: &'a str,
    pub about: &'a str,
    /// The choice of a decision the points are for, as in "ask them what they think before
    /// deciding". One that names what you do counts before the other words.
    pub choice: &'a str,
}

/// A point to choose from, where its guide places it.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub guide: &'a str,
    pub chapter: Option<&'a str>,
    /// Its headings under the chapter, "What to do / The mill asks for a date".
    pub section: Option<&'a str>,
    pub text: &'a str,
    /// It says how things are, and not what to do.
    pub claim: bool,
    /// You tied it to this very person or occasion, or linked it to a template.
    pub yours: bool,
    /// The choices it helped, less those it harmed.
    pub record: i64,
}

/// A point that fits: its place in the list you gave, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub at: usize,
    /// "They ask when it will be done", or the words both share. None for a point that is
    /// only here because you tied it here.
    pub why: Option<String>,
}

/// Something a message does that guides have methods for.
struct Occasion {
    /// What they do with these words, and what you do. None where it is no occasion of
    /// that side.
    theirs: Option<&'static str>,
    yours: Option<&'static str>,
    /// How a message says it, between commas. A word that ends in a star stands for every
    /// word that starts so.
    said: &'static str,
    /// How a heading names it.
    headed: &'static str,
    /// Only a sentence that asks for something says it: "any progress?" asks how it is
    /// going, and "we made progress on the map" does not.
    asks: bool,
    /// Only a heading in which somebody asks something of the reader: "A lead wants a date"
    /// is for the one who is asked, "I need a date" for the one who asks.
    asked: bool,
}

const fn of_both(
    theirs: Option<&'static str>,
    yours: Option<&'static str>,
    said: &'static str,
    headed: &'static str,
) -> Occasion {
    Occasion {
        theirs,
        yours,
        said,
        headed,
        asks: false,
        asked: false,
    }
}

const fn of_theirs(why: &'static str, said: &'static str, headed: &'static str) -> Occasion {
    of_both(Some(why), None, said, headed)
}

const fn of_yours(why: &'static str, said: &'static str, headed: &'static str) -> Occasion {
    of_both(None, Some(why), said, headed)
}

/// One that only a sentence which asks for something says.
const fn an_ask(o: Occasion) -> Occasion {
    Occasion { asks: true, ..o }
}

/// Theirs, and only for the one who is asked.
const fn of_reader(why: &'static str, said: &'static str, headed: &'static str) -> Occasion {
    Occasion {
        asked: true,
        ..an_ask(of_theirs(why, said, headed))
    }
}

/// How a message speaks of handing work over, whoever does it.
const HANDS: &str = "hand over, handing over, handover, hand off, handing off, handoff, \
     taking over from, 交接, 移交";

/// How a message speaks of pay, whoever wants more of it.
const PAY: &str = "a raise, pay rise, promotion, promoted, salary, 加薪, 升职, 晋升";

const OCCASIONS: &[Occasion] = &[
    of_reader(
        "They ask when it will be done",
        "when will, when can you, when could you, when do you expect, when is it, by when, \
         how long, how soon, eta, timeline, what date, 什么时候, 多久, 何时, 几号",
        "when will, asks when, asking when, asks me when, asking me when, how long, eta, \
         wants a date, asks for a date, asks me for a date, a date for, firm date, estimate*",
    ),
    of_reader(
        "They want it sooner",
        "sooner, days earlier, week earlier, weeks earlier, any earlier, asap, \
         as soon as possible, move it up, bring it forward, 提前, 尽快, 加急",
        "sooner, impossible, unrealistic, deadline*, weekends, rush*, launch date, moved up",
    ),
    of_reader(
        "They ask you to take something on",
        "take on, take over, take this, take it on, take care of, can you take the, \
         could you take the, pick up, pick this up, cover for, own this, volunteer*, \
         help me, help us, help with, 帮忙, 接手",
        "take on, asking for help, asks for help, asks me for help, a favour, a favor, \
         urgent request, volunteer*, workload, more work, extra work",
    ),
    of_reader(
        "They ask how it is going",
        "status update, status of, the status, progress on, any progress, update on, \
         any update, how is it going, where are we, on track, blocked, unblocked, any blockers, \
         进展, 进度",
        "status, progress, update, on track",
    ),
    of_theirs(
        "They want to take over work of yours",
        "takes your, takes over your, take over your, taking over your, like to own, \
         want to own, wants to own",
        "scope, who owns what, take over my, takes over my, taking over my, takes my work",
    ),
    an_ask(of_theirs(
        "They ask for your feedback",
        "your feedback, feedback on, review my, review our, review this, review the, \
         please review, look at my, look over, take a look at, your thoughts, your comments, \
         what do you think, 评审, 看一下, 反馈, 意见",
        "give feedback, giving feedback, critical feedback, feedback to, feedback on",
    )),
    an_ask(of_theirs(
        "They ask you to decide",
        "approve, approval, sign off, yes or no, ok to, okay to, which option, \
         your decision, 批准, 审批, 同意吗",
        "waits on me, waiting on me, waits for me, waiting for me, asks me to decide, \
         asks me to approve, wants me to decide, my approval, my decision",
    )),
    of_theirs(
        "They say something you did broke",
        "broke, broken, your change, you caused, 坏了",
        "my change, i broke, i caused, my fault, my mistake",
    ),
    of_both(
        Some("They write about an outage"),
        Some("You write about an outage"),
        "outage*, incident*, is down, went down, are down, service down, 故障, 挂了",
        "outage*, incident*",
    ),
    of_both(
        Some("They disagree"),
        Some("You disagree"),
        "disagree*, don't agree, do not agree, not convinced, is wrong, are wrong, \
         won't work, will not work, won't scale, will not scale, bad idea, my concern, \
         concerns about, push back, 不同意, 不认同",
        "disagree*, argue*, arguing, argument*, push back, pushed back, pushes back, \
         does not agree, do not agree, cannot agree, prefers",
    ),
    of_theirs(
        "They are upset",
        "harsh, unfair, upset, disappoint*, angry, frustrat*, annoyed, not happy, unhappy, \
         生气, 失望, 不满",
        "attack, angry, upset, harsh, rude, hurt, offended, quarrel*, feud, \
         misunderstanding*, misunderstood",
    ),
    of_theirs(
        "They bring news of a delay",
        "slip, slips, slipped, delayed, be late, behind schedule, not be ready, \
         won't be ready, postpone*, need more time, 延期, 推迟, 来不及",
        "keeps slipping, keeps missing, misses its, missing its, always late, runs late, \
         late again",
    ),
    of_yours(
        "You bring news of a delay",
        "slip, slips, slipped, delayed, a delay, be late, behind schedule, miss the date, \
         miss the deadline, not be ready, won't be ready, not ready, postpone*, \
         need more time, take longer, 延期, 推迟, 来不及, 做不完, 赶不上, 赶不完",
        "bad news, miss the, miss its, miss my, be late, running late, is slipping, \
         are slipping, a delay",
    ),
    of_yours(
        "You say no",
        "can't take, cannot take, can't do, cannot do, can't make, not able to, unable to, \
         won't be able, have to say no, say no to, decline, no capacity, don't have time, \
         do not have time, plate is full, fully booked, 没时间, 做不了, 接不了, 没空",
        "say no, saying no, declin*, refus*, turn down, take on, workload, too much work, \
         fully booked, overloaded",
    ),
    of_yours(
        "You own a mistake",
        "my mistake, my fault, i was wrong, i broke, i caused, my change, apologi*, \
         sorry for, sorry about, sent the wrong, sent you the wrong, gave you the wrong, \
         by mistake, 我的错, 是我的问题, 道歉, 搞错, 弄错, 发错",
        "my change, i broke, i caused, i was wrong, my fault, mistake, mistakes, apolog*, \
         repair trust, went wrong",
    ),
    of_yours(
        "You follow up",
        "following up, follow up, nudge, any news, any word, reminder, remind you, checking in, \
         still waiting, haven't heard, have not heard, ask again, ask them again, \
         ask him again, ask her again, question again, message again, 跟进, 提醒你, 催",
        "nobody answers, nobody answered, not answer, no answer, no reply, heard nothing, \
         goes quiet, went quiet, silence, follow up, following up, remind*, \
         ask again, asking again, chas*",
    ),
    an_ask(of_yours(
        "You ask for a decision",
        "approve, approval, sign off, your decision, a decision, decide, which option, \
         yes or no, 批准, 审批, 拍板",
        "need a decision, needs a decision, a decision from, need approval, to approve, \
         a yes or no",
    )),
    of_yours(
        "You ask what they think",
        "what they think, what do you think, what you think, your opinion, your view, \
         your views, your input, 你怎么看, 你的意见, 你的看法",
        "better question*, good question*, open question*, questions that, their opinion, \
         their view, their views, their input, for feedback",
    ),
    of_yours(
        "You wait",
        "do nothing, hold off, leave it as it is, wait and see",
        "do nothing, hold off, too soon, give it time, give them time, when to wait, \
         how long to wait",
    ),
    an_ask(of_yours(
        "You ask for help",
        "help me, help us, can you help, could you help, would you help, need help, \
         your help, 帮我, 帮忙",
        "i need help, need help from, to ask for help, asking for help from",
    )),
    of_yours(
        "You give thanks",
        "great job, good job, well done, great work, nice work, congrat*, \
         could not have done, couldn't have done, 辛苦, 恭喜",
        "thank*, praise*, recognis*, recogniz*, appreciat*, credit",
    ),
    of_yours(
        "You announce a decision",
        "decided to, we decided, have decided, announc*, from now on, shut down, \
         deprecat*, will be removed, 决定, 宣布",
        "announc*, deprecat*, shutdown*, shut down, unpopular",
    ),
    of_theirs(
        "They hand something over",
        HANDS,
        "hand over, was handed, handover*, handoff*, inherit*",
    ),
    of_yours(
        "You hand something over",
        HANDS,
        "hand over, handing, i handed, handover*, handoff*",
    ),
    of_reader(
        "They bring up pay or a promotion",
        PAY,
        "for a raise, wants a raise, for a promotion, wants a promotion, wants to be promoted",
    ),
    of_yours(
        "You bring up pay or a promotion",
        PAY,
        "promotion*, promoted, salary, a raise, my pay, job offer",
    ),
    of_theirs(
        "They ask for a better price",
        "discount*, lower price, better price, cheaper, 折扣",
        "discount*, price, pricing",
    ),
    of_theirs(
        "They share good news",
        "good news, we shipped, we launched, got promoted, 好消息",
        "good news",
    ),
    of_theirs(
        "They bring up a reorganisation or a rumour",
        "reorg*, layoff*, laid off, rumour*, rumor*, 裁员, 重组",
        "reorg*, restructur*, layoff*, laid off, rumour*, rumor*, in confidence",
    ),
];

/// You ask for something, and do nothing more particular. Most messages do, so it counts
/// only where nothing else fits.
const PLAIN_ASK: Occasion = an_ask(of_yours(
    "You ask for something",
    "i ask, ask them, ask him, ask her, ask for, ask about, can you, could you, would you, \
     will you, please, let me know, need you to, need your, 请, 麻烦, 能不能",
    "your request, my request, our request, a request, clear request, ask for what, \
     better question*, good question*",
));

/// The words of a sentence that asks for something without a question mark.
const ASKS: &str = "please, can you, could you, would you, will you, can we, could we, \
     need you, need your, want you, i need, we need, let me know, how long, how soon, when can, \
     when will, any, 请, 麻烦, 能不能, 吗, 帮我, 什么时候, 多久";

/// Politeness that says nothing of what a message does.
const POLITE: &str = "sorry for the late, sorry for the slow, sorry for the delay, \
     sorry for my late, sorry about the delay, apologies for the delay, apologies for the late";

/// A heading with one of these words asks something of the reader, unless it is about "I".
const ASKED: &str = "ask, asks, asked, asking, want, wants, wanted, request*, say, says";

/// Words that do not tell what a message is about, and those of asking and of days.
const COMMON: &str = "about after again all also and answer any approve are ask back been before \
     being but call can can't chat check confirm could day did didn't does doesn't don't done each \
     even every find follow for free from full get give going good got had happy has have hello \
     help here hey him his how i'm it's its join just keep know last let let's like live look made \
     make many may meet message month more most much need new next not now off one only other our \
     out over own part people please put question ready really review right same say see send share \
     she should show some someone start still sure take talk team tell than thank thanks that \
     that's the their them then there these they thing think this those thread time today tomorrow \
     too two update use very want was way week well were what when where which while who why will \
     with without word work would write year yes yesterday yet you you're your \
     monday tuesday wednesday thursday friday saturday sunday \
     january february march april june july august september october november december";

/// Characters of a Chinese sentence that carry no subject.
const PARTICLES: &str = "的了是我你他她它们这那在有和就不也都很能会可以要把给吗呢吧啊么什怎一个上下来去到\
     说还没对请好再想让帮做看明今昨天点半分时候月日年周号另外发跟为与或及被从向于等";

/// A text in lower case, and its words in order.
struct Plain {
    text: String,
    words: Vec<String>,
}

impl Plain {
    fn of(text: &str) -> Plain {
        let text = text.to_lowercase().replace('’', "'");
        let words = text
            .split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .map(|w| w.trim_matches('\''))
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        Plain { text, words }
    }

    /// The same without what politeness adds.
    fn plainly(text: &str) -> Plain {
        let mut read = Plain::of(text);
        let mut words = read.words.join(" ");
        for polite in POLITE.split(", ") {
            words = words.replace(polite, " ");
        }
        read.words = words.split_whitespace().map(str::to_owned).collect();
        read
    }

    /// How many of these phrases, between commas, stand in it, each in words of its own:
    /// "wants a date for" is one way to ask, not two. Chinese has no spaces between words,
    /// so its phrases are looked for as written.
    fn count(&self, phrases: &str) -> usize {
        let mut taken = vec![false; self.words.len()];
        let mut says = |phrase: &str| {
            if !phrase.is_ascii() {
                return self.text.contains(phrase);
            }
            let phrase: Vec<&str> = phrase.split(' ').collect();
            let is = |(word, wanted): (&String, &&str)| match wanted.strip_suffix('*') {
                Some(start) => word.starts_with(start),
                None => word == wanted,
            };
            let at = (0..self.words.len()).find(|at| {
                let end = at + phrase.len();
                end <= self.words.len()
                    && !taken[*at..end].contains(&true)
                    && self.words[*at..end].iter().zip(&phrase).all(is)
            });
            if let Some(at) = at {
                taken[at..at + phrase.len()].fill(true);
            }
            at.is_some()
        };
        phrases.split(", ").filter(|phrase| says(phrase)).count()
    }

    /// The starts of the words that tell what it is about, each with the word itself.
    fn telling(&self) -> impl Iterator<Item = (&str, &str)> {
        self.words.iter().flat_map(|word| {
            let chinese =
                !word.is_ascii() && word.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            let mut found = Vec::new();
            if chinese {
                // Two characters make most words.
                let at: Vec<usize> = word
                    .char_indices()
                    .map(|(i, _)| i)
                    .chain([word.len()])
                    .collect();
                let pairs = at.windows(3).map(|w| &word[w[0]..w[2]]);
                found.extend(
                    pairs
                        .filter(|pair| !pair.contains(|c| PARTICLES.contains(c)))
                        .map(|pair| (pair, pair)),
                );
            } else if !common(word) {
                found.push((stem(word), word.as_str()));
            }
            found
        })
    }
}

/// The start a word shares with its other forms: "moves", "moved" and "moving".
fn stem(word: &str) -> &str {
    for end in ["ings", "ing", "ies", "ied", "ed", "es", "s", "e", "y"] {
        if let Some(start) = word.strip_suffix(end)
            && start.chars().count() >= 3
        {
            return start;
        }
    }
    word
}

fn common(word: &str) -> bool {
    /// The common words and their starts, but for "not", which is also that of "note".
    static WORDS: LazyLock<HashSet<&str>> = LazyLock::new(|| COMMON.split_whitespace().collect());
    static STARTS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
        let words = WORDS.iter().filter(|w| **w != "not");
        words.map(|w| stem(w)).collect()
    });
    word.chars().count() < 3
        || !word.chars().any(char::is_alphabetic)
        || WORDS.contains(word)
        || STARTS.contains(stem(word))
}

/// The words that tell what a text is about, by the start each shares with its other
/// forms. In Chinese, every two characters that carry a subject.
pub fn telling(text: &str) -> BTreeSet<String> {
    let text = Plain::of(text);
    text.telling().map(|(start, _)| start.to_owned()).collect()
}

/// Some of those words as the text has them, by their starts: each once, in its order, and
/// the characters of a longer Chinese word together again.
pub fn written(text: &str, starts: &BTreeSet<&str>) -> Vec<String> {
    let text = Plain::of(text);
    let mut seen = BTreeSet::new();
    let mut out: Vec<String> = Vec::new();
    for (start, word) in text.telling().filter(|(start, _)| starts.contains(start)) {
        if !seen.insert(start) {
            continue;
        }
        let whole = |last: &String| {
            let whole = format!("{last}{}", word.chars().next_back()?);
            (!word.is_ascii() && whole.ends_with(word) && text.text.contains(&whole))
                .then_some(whole)
        };
        match out.last().and_then(whole) {
            Some(whole) => *out.last_mut().expect("it has a last one") = whole,
            None => out.push(word.to_owned()),
        }
    }
    out
}

/// How rare a word is that `having` of `all` texts have: 1 for a word of one text, and
/// near 0 for one that most have.
pub fn rarity(all: usize, having: usize) -> f64 {
    let (all, having) = (all as f64, having as f64);
    ((all - having + 0.5) / (having + 0.5) + 1.0).ln() / (all + 1.0).ln()
}

/// The sentences of a text that ask for something.
fn asking(text: &str) -> String {
    text.split_inclusive(['.', '!', '?', '\n', '。', '！', '？'])
        .filter(|s| s.ends_with(['?', '？']) || Plain::of(s).count(ASKS) > 0)
        .collect()
}

/// Something the words at hand do, with the reason to give and whether they are your own.
type Done = (&'static Occasion, &'static str, bool);

/// What a choice does, where its words name it.
fn chosen(choice: &str) -> Vec<Done> {
    let choice = Plain::of(choice);
    let named = OCCASIONS.iter().filter(|o| choice.count(o.said) > 0);
    named.filter_map(|o| Some((o, o.yours?, true))).collect()
}

/// What the words at hand do, and what they do if nothing fits that.
fn occasions(hand: &AtHand) -> (Vec<Done>, Vec<Done>) {
    let read = |text: &str| (Plain::plainly(text), Plain::plainly(&asking(text)));
    let does = |(all, asks): &(Plain, Plain), o: &Occasion| {
        (if o.asks { asks } else { all }).count(o.said) > 0
    };
    let (theirs, yours) = (read(hand.theirs), read(hand.yours));
    let mine = OCCASIONS.iter().filter(|o| does(&yours, o));
    let other = OCCASIONS.iter().filter(|o| does(&theirs, o));
    let found = mine
        .filter_map(|o| Some((o, o.yours?, true)))
        .chain(other.filter_map(|o| Some((o, o.theirs?, false))));
    let plain = Some(&PLAIN_ASK).filter(|o| does(&yours, o));
    let plain = plain.and_then(|o| Some((o, o.yours?, true)));
    (found.collect(), plain.into_iter().collect())
}

/// The heading of a situation names what the message does, names it in a second way, and
/// stands in a chapter that names it too. The last says little: in a chapter on outages,
/// every situation is one.
const NAMED: f64 = 3.0;
const AGAIN: f64 = 1.0;
const TITLED: f64 = 1.0;
/// The line a chapter asks to remember, and its other points, where only the chapter names
/// what the message does.
const REMEMBER: f64 = 3.5;
const STEP: f64 = 2.5;
/// What you write matters more than what you answer.
const OWN: f64 = 1.3;
/// How rare the words must be, taken together, that a point shares with a message when
/// nothing else says that it fits, and what they count beside the occasion.
const ALIKE: f64 = 1.25;
const SHARED: f64 = 2.2;
/// They must be one in so many of the words that tell what the message is about: a long
/// message has a few words in common with anything.
pub const PART: usize = 4;
/// A heading with more words than this tells a situation. A shorter one names a part of
/// its chapter.
const NAMES: usize = 4;

/// A point's headings and words, as the rule compares them.
struct Read<'a> {
    /// Its heading, when it tells a situation.
    situation: Option<Plain>,
    chapter: Plain,
    /// The telling words it shares with the message, and those of them in a heading.
    shared: BTreeSet<&'a str>,
    headed: BTreeSet<&'a str>,
    length: usize,
}

impl Read<'_> {
    /// How well it fits an occasion.
    fn fits(&self, o: &Occasion, whole_chapter: bool) -> f64 {
        let titled = self.chapter.count(o.headed) > 0;
        let Some(told) = &self.situation else {
            return match (titled, whole_chapter) {
                (false, _) => 0.0,
                (true, true) => REMEMBER,
                (true, false) => STEP,
            };
        };
        let of_reader = || told.words.first().is_some_and(|w| w != "i") && told.count(ASKED) > 0;
        match told.count(o.headed) {
            0 => 0.0,
            _ if o.asked && !of_reader() => 0.0,
            n => NAMED + if n > 1 { AGAIN } else { 0.0 } + if titled { TITLED } else { 0.0 },
        }
    }
}

/// Whether a point has something to say on what you do, or on what is done to you. Under
/// the name of a foul move only the answer to it is guidance, and that is for the other
/// side. An earlier version drafted a guide sentence by sentence, and you may have accepted
/// its "What to do." too.
fn speaks(p: &Candidate, own: bool) -> bool {
    let answer = p.text.starts_with("The defen");
    let foul = p
        .section
        .is_some_and(|s| s.split(" / ").any(guide::is_foul));
    !(answer && own) && (answer || !foul) && !extract::is_label(p.text)
}

/// The points that fit the words at hand, best first. No two of the first come from one
/// chapter, so that the few that are given say different things. A point you tied to this
/// very person or occasion always fits.
pub fn fitting(points: &[Candidate], hand: &AtHand) -> Vec<Fit> {
    let chosen = chosen(hand.choice);
    if !chosen.is_empty() {
        return fitting_what(points, hand, &chosen, true);
    }
    let (does, plain) = occasions(hand);
    let fits = fitting_what(points, hand, &does, false);
    if plain.is_empty() || fits.iter().any(|f| f.why.is_some()) {
        return fits;
    }
    fitting_what(points, hand, &plain, false)
}

/// The points for what the words at hand do. `named` where a choice says it.
fn fitting_what(points: &[Candidate], hand: &AtHand, occasions: &[Done], named: bool) -> Vec<Fit> {
    let words = [hand.theirs, hand.yours, hand.about].map(Plain::of);
    let asked: BTreeSet<&str> = words
        .iter()
        .flat_map(Plain::telling)
        .map(|(start, _)| start)
        .collect();

    fn heading<'a>(p: &Candidate<'a>) -> Option<&'a str> {
        p.section.map(|s| s.rsplit(" / ").next().unwrap_or(s))
    }
    let mut chapters: BTreeMap<&str, BTreeSet<(&str, Option<&str>)>> = BTreeMap::new();
    for p in points {
        if let Some(own) = heading(p) {
            chapters
                .entry(own)
                .or_default()
                .insert((p.guide, p.chapter));
        }
    }
    let read: Vec<Read> = points
        .iter()
        .map(|p| {
            let own = heading(p).map(|own| (own, Plain::of(own)));
            let chapter = Plain::of(p.chapter.unwrap_or_default());
            let text = Plain::of(p.text);
            let has = |plain: &Plain| -> BTreeSet<&str> {
                let shared = plain.telling().filter_map(|(start, _)| asked.get(start));
                shared.copied().collect()
            };
            let mut headed = has(&chapter);
            headed.extend(own.iter().flat_map(|(_, own)| has(own)));
            let mut shared = has(&text);
            shared.extend(&headed);
            Read {
                // One that comes back in several chapters, as "How to do it" does, tells none.
                situation: own.and_then(|(own, plain)| {
                    (plain.words.len() > NAMES && chapters[own].len() < 3).then_some(plain)
                }),
                chapter,
                shared,
                headed,
                length: text.words.len().max(1),
            }
        })
        .collect();
    let mut having: BTreeMap<&str, usize> = BTreeMap::new();
    for word in read.iter().flat_map(|r| &r.shared) {
        *having.entry(word).or_default() += 1;
    }

    /// How well a point fits what the message does, and the words they share.
    struct Weighed<'a> {
        score: f64,
        why: Option<&'static str>,
        alike: Vec<(f64, &'a str)>,
    }
    let weighed: Vec<Weighed> = points
        .iter()
        .zip(&read)
        .map(|(p, r)| {
            let mut score = 0.0;
            let mut best: Option<(f64, &str)> = None;
            for (o, reason, own) in occasions.iter().filter(|(.., own)| speaks(p, *own)) {
                let fit = r.fits(o, p.section.is_none()) * if *own { OWN } else { 1.0 };
                if fit > best.map_or(0.0, |(fit, _)| fit) {
                    best = Some((fit, reason));
                }
                score += fit;
            }
            // A word in a heading counts in full, and one in a long text for less.
            let weigh = |w: &str| {
                let whole = r.headed.contains(w);
                let part = if whole {
                    1.0
                } else {
                    (12.0 / r.length as f64).min(1.0)
                };
                rarity(points.len(), having[w]) * part
            };
            let mut alike: Vec<(f64, &str)> = r.shared.iter().map(|w| (weigh(w), *w)).collect();
            alike.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
            alike.truncate(3);
            Weighed {
                score,
                why: best.map(|(_, reason)| reason),
                alike,
            }
        })
        .collect();

    // Shared words are the reason only where no point is for what the message does. They
    // say nothing of a choice that does something else, such as to wait.
    let by_words = !named && weighed.iter().all(|w| w.why.is_none());
    let mut fits: Vec<(f64, Fit)> = Vec::new();
    for (at, (p, w)) in points.iter().zip(&weighed).enumerate() {
        let sum: f64 = w.alike.iter().map(|(n, _)| n).sum();
        let why = match w.why {
            Some(reason) => Some(reason.to_owned()),
            None if by_words
                && speaks(p, false)
                && w.alike.len() > 1
                && w.alike.len() * PART >= asked.len()
                && sum >= ALIKE =>
            {
                let shared = w.alike.iter().map(|(_, start)| *start).collect();
                let said = [hand.theirs, hand.yours, hand.about].join("\n");
                let words = written(&said, &shared).join(", ");
                Some(format!("On the same thing: {words}"))
            }
            None if p.yours => None,
            None => continue,
        };
        let yours = if p.yours { NAMED } else { 0.0 };
        // One that has helped goes before another that fits as well and has not.
        let record = p.record.clamp(-3, 3) as f64 / 2.0;
        fits.push((w.score + yours + SHARED * sum + record, Fit { at, why }));
    }
    // What to do speaks for all that stands under its heading.
    let place = |at: usize| (points[at].guide, points[at].chapter, points[at].section);
    let told: BTreeSet<_> = fits
        .iter()
        .filter(|(_, f)| !points[f.at].claim)
        .map(|(_, f)| place(f.at))
        .collect();
    fits.retain(|(_, f)| {
        let p = &points[f.at];
        !p.claim || p.yours || !told.contains(&place(f.at))
    });
    fits.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.at.cmp(&b.1.at)));
    let mut seen = BTreeSet::new();
    let (mut first, again): (Vec<Fit>, Vec<Fit>) =
        fits.into_iter().map(|(_, f)| f).partition(|f| {
            let p = &points[f.at];
            p.chapter.is_none() || seen.insert((p.guide, p.chapter))
        });
    first.extend(again);
    first
}
