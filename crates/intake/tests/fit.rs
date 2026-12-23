//! Which points of a guide are brought up for a message (issue 337): a few, for what the
//! message and the guide both name, and none when they name nothing in common.
#[path = "../../learn/tests/support/mod.rs"]
mod support;
use intake::methods::fit::{AtHand, Candidate, fitting, telling, written};
use intake::methods::{Kind, Library, Origin, Source, Statement};
use support::*;

const DATES: &str = "The mill asks when its gauges will be ready";
const NO: &str = "A colleague asks you to take on a job you cannot carry";
const AGAIN: &str = "Nobody answers your note about the pumps";

/// The points of an invented guide, as the app drafts them.
fn guide() -> Vec<Statement> {
    let db = folder("fit");
    let text = include_str!("fixtures/reply-guide.html").to_owned();
    let source = Source {
        name: "Reply field guide".into(),
        origin: Origin::Given,
        text,
    };
    Library::new(&db, t("2026-12-02T08:00:00Z"))
        .draft(source)
        .unwrap()
}

fn candidates(rows: &[Statement]) -> Vec<Candidate<'_>> {
    rows.iter()
        .map(|r| Candidate {
            guide: &r.name,
            chapter: r.chapter.as_deref(),
            section: r.section.as_deref(),
            text: &r.text,
            claim: r.kind == Kind::Claim,
            yours: false,
            record: 0,
        })
        .collect()
}

/// The heading each point that fits stands under, or its chapter, with the reason.
fn picked<'a>(rows: &'a [Statement], hand: AtHand) -> Vec<(&'a str, String)> {
    fitting(&candidates(rows), &hand)
        .into_iter()
        .map(|f| {
            let row = &rows[f.at];
            let under = row.section.as_deref().or(row.chapter.as_deref()).unwrap();
            (under.rsplit(" / ").next().unwrap(), f.why.unwrap())
        })
        .collect()
}

fn theirs(theirs: &str) -> AtHand<'_> {
    AtHand {
        theirs,
        ..AtHand::default()
    }
}

fn yours(yours: &str) -> AtHand<'_> {
    AtHand {
        yours,
        ..AtHand::default()
    }
}

#[test]
fn a_message_brings_up_the_situation_that_a_guide_has_a_method_for() {
    let rows = guide();
    let when = "They ask when it will be done";
    for (hand, heading, why) in [
        (
            theirs("Hi Sam, when will the valves be ready?"),
            DATES,
            when,
        ),
        (theirs("你什么时候能做完？"), DATES, when),
        (yours("I can’t take this on this month."), NO, "You say no"),
        (yours("这个月我没时间做这个。"), NO, "You say no"),
        (yours("Any news on the valves?"), AGAIN, "You follow up"),
    ] {
        let found = picked(&rows, hand);
        assert_eq!(found[0], (heading, why.to_owned()), "{hand:?}: {found:?}");
    }
    // The same heading does not fit the one who asks for a date.
    let found = picked(&rows, yours("When will the valves be ready?"));
    assert!(found.iter().all(|(under, _)| *under != DATES), "{found:?}");
    // Neither does the answer to a foul move, for the one who might make it.
    assert_eq!(
        picked(&rows, yours("There is a delay with the valves.")),
        []
    );
    // Work that you were handed has another method than work you hand over.
    let point = Candidate {
        guide: "Notes",
        chapter: None,
        section: Some("I was handed a pump with no note"),
        text: "Ask what it is for.",
        claim: false,
        yours: false,
        record: 0,
    };
    let words = "On handing over the pump: it stays with Kim until June.";
    assert_eq!(fitting(&[point], &theirs(words)).len(), 1);
    assert_eq!(fitting(&[point], &yours(words)), []);
}

#[test]
fn a_message_that_no_guide_is_about_brings_up_nothing() {
    let rows = guide();
    for hand in [
        theirs("Can you join a call at ten tomorrow?"),
        theirs("Thanks for the notes! Lunch on Friday?"),
        theirs("另外，明天一点半可以开会吗"),
        yours(""),
    ] {
        assert_eq!(picked(&rows, hand), [], "{hand:?}");
    }
    // Good manners own no mistake.
    let point = Candidate {
        guide: "Notes",
        chapter: None,
        section: Some("You tell them about a mistake of yours"),
        text: "Say what broke first.",
        claim: false,
        yours: false,
        record: 0,
    };
    let found = |words| fitting(&[point], &yours(words)).len();
    assert_eq!(found("Sorry for the delay, Friday works for me."), 0);
    assert_eq!(found("Sorry for the wrong map."), 1);
    assert_eq!(found("I sent you the wrong map yesterday."), 1);
}

/// The same thing is said in many ways: with words in the middle, any day at the end, or
/// "cannot". A phrase never goes from one sentence into the next.
#[test]
fn a_phrase_is_found_with_other_words_in_it_and_in_one_sentence() {
    let under = |section| Candidate {
        guide: "Notes",
        chapter: None,
        section: Some(section),
        text: "Put it in the first line.",
        claim: false,
        yours: false,
        record: 0,
    };
    let no = [under("You say no to a job")];
    for (words, fits) in [
        ("I cannot paint the whole fence by Friday.", true),
        ("I can not get to the pumps before June.", true),
        ("Thursday won’t work, the boat is out.", true),
        ("I can't see the lamp. By the way, the boat is back.", false),
        ("I can't wait to see the lamps by the quay!", false),
        ("The new rope won't work.", false),
    ] {
        assert_eq!(!fitting(&no, &yours(words)).is_empty(), fits, "{words}");
    }
    // What a message is only about counts for less than what it does.
    let points = [
        under("Run a trial that decides something"),
        under("They set an unrealistic date"),
    ];
    let both = "Can the pilot at the mill start sooner?";
    let found: Vec<usize> = fitting(&points, &theirs(both))
        .iter()
        .map(|f| f.at)
        .collect();
    assert_eq!(found, [1, 0]);
}

#[test]
fn only_a_sentence_that_asks_is_read_as_asking() {
    let chapter = |chapter| Candidate {
        guide: "Notes",
        chapter: Some(chapter),
        section: None,
        text: "Put it in the first line.",
        claim: false,
        yours: false,
        record: 0,
    };
    let points = [
        chapter("Report the status honestly"),
        chapter("Giving feedback on a sketch"),
        chapter("Hold on to your scope"),
        chapter("How to ask for help"),
    ];
    for (hand, why) in [
        (
            theirs("Any progress on the pumps"),
            Some("They ask how it is going"),
        ),
        (
            theirs("We made progress on the pumps, so we can skip Friday."),
            None,
        ),
        (
            theirs("Could you look over the plan"),
            Some("They ask for your feedback"),
        ),
        (theirs("Thanks for your feedback on the plan."), None),
        (
            theirs("Is it fine if Kim takes your pump work ahead?"),
            Some("They want to take over work of yours"),
        ),
        (
            yours("Could you help us with the crates?"),
            Some("You ask for help"),
        ),
        // A plain request is what most messages hold. None of these is on how to make one.
        (yours("Can you send me the map?"), None),
        (yours("Can you remind me who has the map?"), None),
    ] {
        let found = fitting(&points, &hand);
        let first = found.first().and_then(|f| f.why.as_deref());
        assert_eq!(first, why, "{hand:?}: {found:?}");
    }
}

#[test]
fn what_you_write_goes_first_and_the_next_point_comes_from_another_chapter() {
    let rows = guide();
    let found = picked(
        &rows,
        AtHand {
            theirs: "When will the valves be ready?",
            yours: "I can't take this on before June.",
            ..AtHand::default()
        },
    );
    let under: Vec<&str> = found.iter().map(|(under, _)| *under).collect();
    let chapter = "Say no and keep the door open";
    assert_eq!(under[..3], [NO, DATES, chapter], "{found:?}");
}

/// Every choice of a decision was given what fits its question, "do nothing" too.
#[test]
fn a_choice_that_names_what_you_do_is_looked_up_by_that() {
    let of = |chapter, section, text| Candidate {
        guide: "Notes",
        chapter: Some(chapter),
        section,
        text,
        claim: false,
        yours: false,
        record: 0,
    };
    let points = [
        of(
            "Ask again",
            Some("Nobody answers your note about the pumps"),
            "Name the pump.",
        ),
        of("Ask a good question", None, "Ask which step worries them."),
        of(
            "Leave it alone",
            Some("You wonder how long to wait for the mill"),
            "Give it a week.",
        ),
        of(
            "Pumps",
            Some("The mill changes its pumps in May"),
            "Ask which pump goes first.",
        ),
    ];
    let found = |question, choice| -> Vec<(usize, Option<String>)> {
        let hand = AtHand {
            yours: question,
            choice,
            ..AtHand::default()
        };
        let fits = fitting(&points, &hand).into_iter();
        fits.map(|f| (f.at, f.why)).collect()
    };
    let why = |why: &str| Some(why.to_owned());
    let again = "Should I follow up with the mill now?";
    for (choice, at, reason) in [
        // It says nothing of what you do, so the question tells.
        ("send them the message now", 0, "You follow up"),
        (
            "ask them what they think before deciding",
            1,
            "You ask what they think",
        ),
        ("do nothing", 2, "You wait"),
    ] {
        assert_eq!(found(again, choice), [(at, why(reason))], "{choice}");
    }
    // To ask again is to follow up.
    let twice = "Should I send the mill the pump question again?";
    let twice = found(twice, "send them the message now");
    assert_eq!(twice, [(0, why("You follow up"))]);
    // Words in common with the question say nothing of waiting.
    let pumps = "Will the mill change the pumps in May?";
    assert_eq!(found(pumps, "send them the message now")[0].0, 3);
    let waits = found(pumps, "do nothing");
    assert!(waits.iter().all(|(at, _)| *at == 2), "{waits:?}");
}

/// "Should I ask the mill about the valves?" brought up nothing from a guide with a chapter
/// on requests.
#[test]
fn what_you_ask_for_brings_up_how_to_ask_where_nothing_else_fits() {
    let of = |chapter, section| Candidate {
        guide: "Notes",
        chapter: Some(chapter),
        section,
        text: "Name the pump.",
        claim: false,
        yours: false,
        record: 0,
    };
    let points = [
        of("Word your request", None),
        of(
            "Word your request",
            Some("A colleague's request arrived as a plan"),
        ),
        of(
            "Ask again",
            Some("Nobody answers your note about the pumps"),
        ),
        of("Valves", Some("The mill changes its valves in May")),
    ];
    let found = |hand| -> Vec<(usize, Option<String>)> {
        let fits = fitting(&points, &hand).into_iter();
        fits.map(|f| (f.at, f.why)).collect()
    };
    let plain = [(0, Some("You ask for something".to_owned()))];
    assert_eq!(
        found(yours("Should I ask the mill about the crates?")),
        plain
    );
    assert_eq!(found(yours("Could you send me the list by Friday")), plain);
    // Whatever it does more particularly, and what it is about, come first.
    let again = found(yours("Any news on the crates? Could you send me the list?"));
    assert_eq!(again[0].0, 2, "{again:?}");
    let valves = found(yours("Could you change the valves in May?"));
    assert_eq!(valves[0].0, 3, "{valves:?}");
    // Nothing is asked here, or somebody else asks.
    assert_eq!(found(yours("I sent the crates this morning.")), []);
    assert_eq!(found(theirs("Could you send me the list by Friday?")), []);
}

/// The first situation of a chapter on outages was given for any outage.
#[test]
fn a_word_in_common_says_more_than_the_title_of_the_chapter() {
    let of = |chapter, section| Candidate {
        guide: "Notes",
        chapter,
        section: Some(section),
        text: "",
        claim: false,
        yours: false,
        record: 0,
    };
    let points = [
        of(Some("Write in an outage"), "Your shift ends in an outage"),
        of(
            Some("Lead a crew"),
            "Someone pulled a lever and caused an outage",
        ),
        of(Some("Speak of pay"), "I ask for a raise before the summer"),
        of(Some("Lead a crew"), "Someone on the crew asks for a raise"),
    ];
    let first = |words| fitting(&points, &theirs(words)).first().map(|f| f.at);
    assert_eq!(
        first("The outage cost us a day. Was it the lever?"),
        Some(1)
    );
    // Pay has two sides, and most methods are for the one who wants more.
    assert_eq!(first("Can I get a raise this year?"), Some(3));
}

#[test]
fn a_question_of_yours_is_matched_by_the_words_that_few_points_have() {
    let rows = guide();
    let about = |about| AtHand {
        about,
        ..AtHand::default()
    };
    let found = picked(&rows, about("What do I do about a note nobody replies to?"));
    let why = "On the same thing: note, nobody".to_owned();
    assert_eq!(found[0], (AGAIN, why), "{found:?}");
    // One word in common says little, and so do two of a long message.
    assert_eq!(picked(&rows, about("Who wrote the first note?")), []);
    let long = "Nobody has watered the garden since the harbour walk. The note on the shed \
                lists the oars, the ropes, the lamps, the crates and the winter blankets.";
    assert_eq!(picked(&rows, about(long)), []);
    // What a message does comes before the words it has in common with a point.
    let found = picked(
        &rows,
        theirs("When will I hear about the note on the pumps?"),
    );
    assert_eq!(found[0].0, DATES, "{found:?}");
    assert!(found.iter().all(|(under, _)| *under != AGAIN), "{found:?}");
}

#[test]
fn a_point_tied_here_always_fits_and_one_that_helped_goes_first() {
    let point = |text, yours, record| Candidate {
        guide: "Notes",
        chapter: None,
        section: Some("Your lead wants a date for the relay by tonight"),
        text,
        claim: false,
        yours,
        record,
    };
    let found = |points: &[Candidate], hand| -> Vec<(usize, bool)> {
        let fits = fitting(points, &hand);
        fits.into_iter().map(|f| (f.at, f.why.is_some())).collect()
    };
    let points = [
        point("Send the range.", false, 0),
        point("Name the day.", false, 2),
        point("Ask Maya in the morning.", true, 0),
    ];
    let asked = found(&points, theirs("When will the relay be done?"));
    assert_eq!(asked, [(2, true), (1, true), (0, true)]);
    // Said of nothing at all, only your own tie brings it up, and it needs no reason.
    assert_eq!(found(&points, theirs("Good morning!")), [(2, false)]);
}

/// An earlier version drafted a guide sentence by sentence, with its labels and the moves it
/// calls foul, and you may have accepted those points.
#[test]
fn of_points_an_earlier_version_drafted_only_what_to_do_is_given() {
    let point = |section, text, claim| Candidate {
        guide: "Notes",
        chapter: Some("Say when it will be done"),
        section: Some(section),
        text,
        claim,
        yours: false,
        record: 0,
    };
    let foul = "Where the line is / Foul: hiding a delay until the last day";
    let points = [
        point(DATES, "The mapping team asks every Monday.", true),
        point(DATES, "Ask what waits for the date on their side.", false),
        point(foul, "Say that all is well until the day itself.", false),
    ];
    let found = |points: &[Candidate], hand| -> Vec<usize> {
        fitting(points, &hand).iter().map(|f| f.at).collect()
    };
    let asked = theirs("When will the gauges be ready?");
    assert_eq!(found(&points, asked), [1]);
    // A foul move is no advice, for what it does or for the words it is told in.
    for hand in [
        yours("There is a delay with the gauges."),
        theirs("Is he hiding a delay?"),
    ] {
        assert!(found(&points, hand).is_empty(), "{hand:?}");
    }
    // Where a guide only says how things are, that is what it has to say. A label is not.
    assert_eq!(found(&points[..1], asked), [0]);
    for label in ["What to do.", "Words you can use", "The defence."] {
        assert!(
            found(&[point(DATES, label, true)], asked).is_empty(),
            "{label}"
        );
    }
}

#[test]
fn the_words_that_tell_what_a_text_is_about_leave_out_asking_and_days() {
    let words = |text| {
        let starts = telling(text);
        written(text, &starts.iter().map(String::as_str).collect())
    };
    let asked = words(
        "Following up on my question in the thread: can you approve the relay budget on Friday? \
         It is the last budget.",
    );
    assert_eq!(asked, ["relay", "budget"]);
    // Two characters make most Chinese words, and a longer one is read back whole.
    assert_eq!(telling("预算表").len(), 2);
    assert_eq!(words("你能把预算表也发给我吗？"), ["预算表"]);
    assert_eq!(words("另外，明天一点半可以开会吗"), Vec::<String>::new());
    // Two forms of one word are one.
    assert_eq!(telling("moving the crates"), telling("a crate moved"));
}
