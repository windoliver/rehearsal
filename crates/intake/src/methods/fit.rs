//! Which of many points in use fit the words at hand. A guide of forty chapters gives
//! hundreds of points that all apply to a person, and an answer has room for a few.
//!
//! The rule reads no meaning. A message shows what it does by its words: "when will it be
//! ready" asks for a date, "I can't take this on" says no. A guide shows what a point is
//! for by its headings: "Your lead wants a date by tonight". Where both name the same
//! occasion the point fits, and the occasion is the reason given with it. A subject that
//! guides have chapters on, such as a pilot, counts too, but for less. When a message
//! does nothing the table knows, a point fits if it shares words with it that few other
//! points have. With neither, what you ask for brings up what a guide says of asking.
//! Otherwise no point fits. The table knows common phrases and no others: an agent, which
//! reads what is meant, chooses from the titles of the chapters instead.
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
    /// word that starts so, `#` for a day or a week, a month or a quarter, and `..` for a
    /// few words of the same sentence: "can't .. before" is also "can't get to it before".
    said: &'static str,
    /// How a heading names it.
    headed: &'static str,
    /// Only a sentence that asks for something says it: "any progress?" asks how it is
    /// going, and "we made progress on the map" does not.
    asks: bool,
    /// Only a heading in which somebody asks something of the reader: "A lead wants a date"
    /// is for the one who is asked, "I need a date" for the one who asks.
    asked: bool,
    /// What the message is about, and nothing it does. It counts for less.
    topic: bool,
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
        topic: false,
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

/// One where it tells nothing who writes of it.
const fn about(why: &'static str, said: &'static str, headed: &'static str) -> Occasion {
    of_both(Some(why), Some(why), said, headed)
}

/// A subject that a guide has chapters on, whatever is said of it.
const fn topic(why: &'static str, said: &'static str, headed: &'static str) -> Occasion {
    Occasion {
        topic: true,
        ..about(why, said, headed)
    }
}

/// How a message speaks of handing work over, whoever does it.
const HANDS: &str = "hand over, handing over, handed over, handover, hand off, handing off, \
     handoff, taking over from, take it from here, yours now, cover for me, covers for me, \
     covering for me, while i'm out, while i'm away, is yours, are yours, last day is, \
     交接, 移交, 交给你";

/// How a message speaks of pay, whoever wants more of it.
const PAY: &str = "a raise, pay rise, promotion, promoted, salary, my pay, my compensation, \
     paid more, paid less, underpaid, more than me, to the next level, to principal, my career, \
     加薪, 涨薪, 薪资, 升职, 晋升, 职级";

/// How a message says that a date will not hold, whoever moves it.
const LATE: &str = "a delay, not ready, slip, slips, slipped, slipping, delayed, be late, behind schedule, \
     not be ready, won't be ready, won't hit, won't meet, won't make the, miss the date, \
     miss the deadline, postpone*, need more time, need another #, takes longer, take longer, \
     moves by, moves to #, slips to, pushed to #, pushed out, \
     延期, 推迟, 来不及, 做不完, 赶不上, 赶不完, 还没好, 还没做完, 要晚, 要等到, 要到周, 要到下";

const OCCASIONS: &[Occasion] = &[
    of_reader(
        "They ask when it will be done",
        "when will, when can you, when could you, when do you expect, when do we get, \
         when do i get, when is it, by when, how long, how soon, eta, timeline, what date, \
         什么时候, 多久, 何时, 几号",
        "when will, asks when, asking when, asks me when, asking me when, how long, eta, \
         wants a date, asks for a date, asks me for a date, a date for, firm date, estimate*",
    ),
    of_reader(
        "They want it sooner",
        "sooner, days earlier, week earlier, weeks earlier, any earlier, asap, \
         as soon as possible, move it up, bring it forward, any chance .. before, \
         any chance .. by, need it #, need it by, need this #, need this by, need .. by #, \
         need .. done this #, 能提前, 提前到, 提前一, 尽快, 加急, 今天能, 今天给",
        "sooner, impossible, unrealistic, deadline*, weekends, rush*, launch date, moved up",
    ),
    of_reader(
        "They ask you to take something on",
        "take on, take over, take this, take it on, take care of, can you take the, \
         could you take the, pick up, pick this up, cover for, own this, also own, volunteer*, \
         can you run, could you run, can you present, \
         could you present, would you be willing, help me, help us, help with, \
         帮忙, 接手, 你来负责, 你来做",
        "take on, asking for help, asks for help, asks me for help, a favour, a favor, \
         urgent request, volunteer*, workload, more work, extra work",
    ),
    of_reader(
        "They ask how it is going",
        "status update, status of, the status, progress on, any progress, update on, \
         any update, how is it going, how is .. going, where are we, where do we stand, \
         on track, blocked, unblocked, any blockers, 进展, 进度",
        "status, progress, update, on track",
    ),
    of_theirs(
        "They want to take over work of yours",
        "takes your, takes over your, take over your, taking over your, like to own, \
         want to own, wants to own",
        "scope, who owns what, take over my, takes over my, taking over my, takes my work",
    ),
    about(
        "It is about who owns the work",
        "who owns, who own, who should own, who is responsible, who's responsible, whose job, \
         who does what, who looks after, who maintains, who runs the, took over our, took over my, \
         took our, 谁负责, 归谁",
        "who owns, nobody owns, ownership, scope",
    ),
    about(
        "It is about who did the work",
        "the credit, credit for, took credit, takes credit, take credit, as his own, as her own, \
         as their own, was hers, was his, was theirs, who built, who did the, 功劳, 抢功",
        "credit, my work as",
    ),
    an_ask(of_theirs(
        "They ask for your feedback",
        "your feedback, feedback on, review my, review our, review this, review the, \
         please review, look at my, look at this, look over, take a look at, your thoughts, \
         your comments, your take, what do you think, here's my draft, any good, \
         评审, 看一下, 帮我看, 反馈, 意见, 你觉得, 怎么看",
        "give feedback, giving feedback, critical feedback, feedback to, feedback on, \
         feedback that",
    )),
    an_ask(of_theirs(
        "They ask you to decide",
        "approve, approval, sign off, yes or no, ok to, okay to, your ok, your okay, \
         your go ahead, green light, which option, your decision, 批准, 审批, 同意吗",
        "waits on me, waiting on me, waits for me, waiting for me, asks me to decide, \
         asks me to approve, wants me to decide, my approval, my decision",
    )),
    of_theirs(
        "They say something you did broke",
        "broke, broken, your change, you caused, 坏了",
        "my change, i broke, i caused, my fault, my mistake",
    ),
    about(
        "It is about an outage",
        "outage*, incident*, is down, went down, are down, been down, service down, crashed, \
         crashes, crashing, throws errors, throwing errors, stopped working, stopped responding, \
         故障, 挂了, 崩了, 宕机",
        "outage*, incident*",
    ),
    of_both(
        Some("They disagree"),
        Some("You disagree"),
        "disagree*, don't agree, not convinced, is wrong, are wrong, won't work, won't scale, \
         bad idea, not a good idea, my concern, concerns about, push back, see it differently, \
         see this differently, see that differently, don't think so, don't think your, \
         don't think this, don't think that, don't think we should, not sure .. right, \
         not the right, i doubt, 不同意, 不认同, 不同看法, 不同意见, 不这么看, 不太对, 有点担心",
        "disagree*, argue*, arguing, argument*, push back, pushed back, pushes back, \
         doesn't agree, don't agree, can't agree, prefers",
    ),
    of_theirs(
        "They are upset",
        "harsh, rude, unfair, upset, disappoint*, angry, frustrat*, annoyed, hurtful, hurt me, \
         was hurt, felt hurt, offended, \
         not happy, unhappy, let me down, let us down, fed up, sick of, tired of this, \
         not acceptable, unacceptable, \
         you never, you always, 生气, 失望, 不满, 过分",
        "attack, angry, upset, harsh, rude, hurt, offended, quarrel*, feud, \
         misunderstanding*, misunderstood, feeling heard, feel heard, take feedback",
    ),
    of_yours(
        "You bring up something hard to hear",
        "need to talk about, have to be honest, need to be honest, bothered me, made me feel, \
         not ok with, not okay with, didn't like how, just the two of us, 不舒服",
        "dread*, hard conversation*, difficult conversation*, hard talk*, critical feedback, \
         feedback that",
    ),
    about(
        "Two people clash",
        "don't get along, can't work with him, can't work with her, keep fighting, keep arguing, \
         at each other, blame each other, blaming each other, 合不来",
        "clash*, conflict*, each other, quarrel*, feud",
    ),
    of_theirs(
        "They bring news of a delay",
        LATE,
        "keeps slipping, keeps missing, misses its, missing its, always late, runs late, \
         late again",
    ),
    of_yours(
        "You bring news of a delay",
        LATE,
        "bad news, miss the, miss its, miss my, be late, running late, is slipping, \
         are slipping, a delay",
    ),
    of_yours(
        "You bring bad news",
        "bad news, unfortunately, i'm afraid, sorry to say, we lost, didn't get the, didn't win, \
         坏消息, 很遗憾, 可惜",
        "bad news",
    ),
    of_yours(
        "You say no",
        "can't take, can't do, can't commit, can't help, can't get to, \
         can't .. by, can't .. before, can't .. until, can't .. today, can't .. tomorrow, \
         can't .. this #, can't .. next #, won't get to, won't have time, # won't work, not possible, not able to, unable to, won't be able, not this #, \
         not right now, have to say no, say no to, have to pass, rather not, decline, \
         no capacity, at capacity, no bandwidth, don't have time, don't have the time, \
         plate is full, hands are full, fully booked, swamped, have to drop, has to drop, \
         has to give, the earliest i, \
         没时间, 做不了, 接不了, 没空, 给不了, 帮不了, 来不了, 去不了, 顾不上, 太忙, \
         忙不过来, 事情太多, 最早周, 最早下, 最早要",
        "say no, saying no, declin*, refus*, turn down, take on, workload, too much work, \
         fully booked, overloaded",
    ),
    of_yours(
        "You own a mistake",
        "my mistake, my fault, my bad, i was wrong, it was me, that was me, that's on me, \
         i broke, i caused, my change, i should have told, i should have said, \
         i should have asked, i should have checked, i should have .. sooner, i shouldn't have, \
         i forgot, i messed up, \
         i got .. wrong, i sent .. wrong, i sent .. off, not how i meant, not what i meant, \
         didn't mean to, apologi*, sorry for, sorry about, sent the wrong, sent you the wrong, \
         gave you the wrong, by mistake, \
         我的错, 是我的问题, 道歉, 搞错, 弄错, 发错, 我忘了",
        "my change, i broke, i caused, i was wrong, my fault, mistake, mistakes, apolog*, \
         repair trust, went wrong",
    ),
    of_yours(
        "You follow up",
        "following up, follow up, bumping, bump this, nudge, pinging you, ping you, any news, \
         any word, any luck, any update, any progress, did you get a chance, \
         did you have a chance, had a chance to, \
         did you see my, have you seen my, did you get my, seen my, circling back, circle back, \
         reminder, remind you, checking in, still waiting, haven't heard, ask again, \
         ask them again, ask him again, ask her again, question again, message again, \
         跟进, 提醒你, 催, 有结果了, 有消息, 有进展, 看到了吗, 怎么样了",
        "nobody answers, nobody answered, not answer, no answer, no reply, heard nothing, \
         goes quiet, went quiet, silence, follow up, following up, remind*, \
         ask again, asking again, chas*",
    ),
    an_ask(of_yours(
        "You ask for a decision",
        "approve, approval, sign off, your decision, a decision, decide, which option, \
         yes or no, your go ahead, the go ahead, a go ahead, green light, your ok, your okay, \
         批准, 审批, 拍板, 您定, 你定, 定一下",
        "need a decision, needs a decision, a decision from, need approval, to approve, \
         a yes or no",
    )),
    of_yours(
        "You ask what they think",
        "what they think, what do you think, what you think, your opinion, your view, \
         your views, your input, your thoughts, your take, look at my, review my, read my, \
         feedback on my, 你怎么看, 你的意见, 你的看法, 帮我看",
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
         your help, a hand with, i'm stuck, can't figure, does anyone, anyone here, anyone who, \
         帮我, 帮忙",
        "i need help, need help from, to ask for help, asking for help from",
    )),
    of_yours(
        "You give thanks",
        "great job, good job, well done, great work, nice work, congrat*, thanks so much for, \
         thank you so much for, saved us, saved me, saved my, saved our, \
         couldn't have done, 辛苦, 恭喜, 太感谢, 多亏",
        "thank*, praise*, recognis*, recogniz*, appreciat*, credit",
    ),
    of_yours(
        "You announce a decision",
        "decided to, we decided, have decided, have chosen to, we chose, we're stopping, \
         we will stop, announc*, starting #, starting next #, from # on, as of #, as of next #, \
         shut down, be turned off, be switched off, be retired, sunset*, deprecat*, \
         will be removed, goes away on, goes dark, will go away, 决定, 宣布, 停用, 下线",
        "we announced, i announced, was announced, to announce, announcing, announcement*, \
         deprecat*, shutdown*, shut down, unpopular",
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
        "for a raise, wants a raise, for a promotion, wants a promotion, wants to be promoted, \
         about pay",
    ),
    of_yours(
        "You bring up pay or a promotion",
        PAY,
        "promotion*, promoted, salary, a raise, my pay, about pay, job offer",
    ),
    of_theirs(
        "They ask for a better price",
        "discount*, lower price, better price, cheaper, too expensive, price .. high, \
         can't afford, over budget, percent off, match the price, your quote, \
         折扣, 太贵, 便宜, 超预算, 让一点",
        "discount*, price, pricing",
    ),
    topic(
        "It is about a pilot",
        "pilot, proof of concept, poc, 试点",
        "pilot*, trial*, proof of concept",
    ),
    topic(
        "It is about a talk or slides",
        "my talk, my slides, my deck, the slides, the deck, my presentation, the keynote, \
         演讲, 幻灯片, 汇报",
        "slide*, a talk, your talk, my talk, talks, presentation*, audience*, demo, demos",
    ),
    topic(
        "It is about what comes first",
        "priorit*, too many projects, which one first, drop one, 优先级, 先做哪",
        "priorit*, what not to do, what matters, too many",
    ),
    topic(
        "It is about hiring",
        "candidate*, interview*, hire, hiring, the offer, 候选人, 面试, 招人",
        "hire, hiring, candidate*, interviewing",
    ),
    topic(
        "It is about explaining something",
        "explain .. to, in plain, in simple terms, in normal, not technical, non technical, \
         讲清楚, 说清楚, 解释一下",
        "explain technical, plain words, to explain, jargon",
    ),
    of_theirs(
        "They share good news",
        "good news, we shipped, we launched, got promoted, 好消息",
        "good news",
    ),
    of_theirs(
        "They bring up a reorganisation or a rumour",
        "reorg*, restructur*, layoff*, laid off, rumour*, rumor*, be merged with, \
         being merged with, i heard our, i heard we, 裁员, 重组, 架构调整, 并到",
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
     when will, any, did you, have you, want to talk, like to talk, 请, 麻烦, 能不能, 吗, 帮我, 什么时候, 多久";

/// Politeness that says nothing of what a message does.
const POLITE: &str = "sorry for the late, sorry for the slow, sorry for the delay, \
     sorry for my late, sorry about the delay, apologies for the delay, apologies for the late, \
     can't wait";

/// Two ways to write one thing, and the one that the phrases above use.
const SAME: &[(&str, &str)] = &[
    ("can not", "can't"),
    ("cannot", "can't"),
    ("cant", "can't"),
    ("do not", "don't"),
    ("dont", "don't"),
    ("did not", "didn't"),
    ("didnt", "didn't"),
    ("does not", "doesn't"),
    ("doesnt", "doesn't"),
    ("will not", "won't"),
    ("wont", "won't"),
    ("have not", "haven't"),
    ("isn't", "is not"),
    ("aren't", "are not"),
    ("wasn't", "was not"),
    ("i am", "i'm"),
    ("im", "i'm"),
];

/// A heading with one of these words asks something of the reader, unless it is about "I".
const ASKED: &str = "ask, asks, asked, asking, want, wants, wanted, request*, say, says, \
     set, sets, expects, demands";

/// Words that do not tell what a message is about, and those of asking and of days.
const COMMON: &str = "about after again all also and answer any approve are ask attached back been before \
     being but call can can't chat check confirm could day did didn't does doesn't don't done each \
     even every find follow for free from full get give going good got had happy has have haven't hello \
     help here hey him his how i'm it's its join just keep know last let let's like live look made \
     make many may meet message month more most much need new next not now off one only open other our \
     out over own part people please put question ready really review right same say see send share \
     she should show some someone start still sure take talk team tell than thank thanks that \
     that's the their them then there these they thing think this those thread through time too two \
     update use very want was way well were what when where which while who why will with \
     without won't word work would write yes yesterday yet you you're your";

/// Words for a day, or for a time as long as a week or more.
const DAYS: &str = "today tonight tomorrow week weekend month quarter year \
     monday tuesday wednesday thursday friday saturday sunday \
     january february march april june july august september october november december";

/// Characters of a Chinese sentence that carry no subject.
const PARTICLES: &str = "的了是我你他她它们这那在有和就不也都很能会可以要把给吗呢吧啊么什怎一个上下来去到\
     说还没对请好再想让帮做看明今昨天点半分时候月日年周号另外发跟为与或及被从向于等";

/// The words that `..` in a phrase may stand for, at most.
const GAP: usize = 4;
/// Stands between two sentences, so that no phrase goes from one into the next.
const STOP: &str = ".";

/// A text in lower case, and its words in order.
struct Plain {
    text: String,
    words: Vec<String>,
}

impl Plain {
    fn of(text: &str) -> Plain {
        Plain::without(text, "")
    }

    /// The same without what politeness adds.
    fn plainly(text: &str) -> Plain {
        Plain::without(text, POLITE)
    }

    fn without(text: &str, phrases: &str) -> Plain {
        let text = text.to_lowercase().replace('’', "'");
        let mut words = " ".to_owned();
        for piece in text.split_whitespace() {
            let parts = piece.split(|c: char| !(c.is_alphanumeric() || c == '\''));
            for word in parts
                .map(|w| w.trim_matches('\''))
                .filter(|w| !w.is_empty())
            {
                words += word;
                words.push(' ');
            }
            if piece.ends_with(['.', '!', '?', ';', ':']) && words.len() > 1 {
                words += STOP;
                words.push(' ');
            }
        }
        for (other, one) in SAME {
            words = words.replace(&format!(" {other} "), &format!(" {one} "));
        }
        for phrase in phrases.split(", ").filter(|p| !p.is_empty()) {
            words = words.replace(&format!(" {phrase} "), " ");
        }
        let words = words.trim_end_matches([' ', '.']).split_whitespace();
        let words = words.map(str::to_owned).collect();
        Plain { text, words }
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
            let mut starts = 0..self.words.len();
            let found = starts.find_map(|at| Some((at, self.end(&phrase, at, &taken)?)));
            if let Some((at, end)) = found {
                taken[at..end].fill(true);
            }
            found.is_some()
        };
        phrases.split(", ").filter(|phrase| says(phrase)).count()
    }

    /// Where a phrase ends that starts at a word, if it stands there.
    fn end(&self, phrase: &[&str], at: usize, taken: &[bool]) -> Option<usize> {
        let Some((wanted, rest)) = phrase.split_first() else {
            return Some(at);
        };
        let left = &self.words[at..];
        if *wanted == ".." {
            let within = left.iter().take_while(|w| *w != STOP).count().min(GAP);
            return (at..=at + within).find_map(|at| self.end(rest, at, taken));
        }
        let word = left.first().filter(|_| !taken[at])?;
        let is = match wanted.strip_suffix('*') {
            Some(start) => word.starts_with(start),
            None => word == wanted || *wanted == "#" && DAYS.split_whitespace().any(|d| d == word),
        };
        is.then(|| self.end(rest, at + 1, taken))?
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
    static WORDS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
        let words = COMMON.split_whitespace();
        words.chain(DAYS.split_whitespace()).collect()
    });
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
/// What it is about matters less than what it does.
const TOPIC: f64 = 0.7;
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
                let side = if *own { OWN } else { 1.0 };
                let part = if o.topic { TOPIC } else { 1.0 };
                let fit = r.fits(o, p.section.is_none()) * side * part;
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
