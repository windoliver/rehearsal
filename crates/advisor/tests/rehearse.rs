//! Package 4.3, rehearsal: practise the conversation. Each test names the sentence of
//! issue #26 it checks: "Build n" for what it builds, "Done n" for when it is done.
//! Real components throughout: the people pack's world, a data folder, the fidelity gate
//! of package 3.5 run first on invented people, the gateway and its cache, and the
//! situations of package 4.2. Persona replies replay stored responses; no test calls a
//! model.

#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;
mod rehearse_support;
mod situation_support;
mod support;

use std::collections::BTreeSet;
use std::sync::Arc;

use advisor::rehearse::{
    Error, Mode, Origin, Rehearse, Replies as Shown20, SAMPLES, Shown, Start, TurnShown, Variation,
    notes,
};
use advisor::situations::{Advisor, Fc};
use fidelity_support::{ann, cal, days, dee, e, prompts, t0};
use kernel::api::{Cursor, Cut, LogId, Row, Store};
use kernel::nouns::{Event, EventId, SourceId, Span, Time, Value};
use learn::fidelity::{Behavioural, Fidelity};
use rehearse_support::*;
use store::Db;

/// Your drafts, in the order of the turns.
const DRAFTS: [&str; 3] = [
    "Can we move the launch soon? It needs about two weeks more.",
    "I can send the plan today. Can you agree to the new date by Friday?",
    "Thanks. I will put the new date in the calendar.",
];

fn at(minutes: i64) -> Time {
    t0().plus(Span(3_600 + minutes * 60))
}

fn start(person: &str, draft: &str) -> Start {
    Start {
        person: e(person),
        draft: Some(draft.to_owned()),
        ..Start::default()
    }
}

fn payload(shown: &impl serde::Serialize) -> String {
    serde_json::to_string(shown).unwrap()
}

/// The released replies of a turn: panics if they are withheld.
fn released(t: &TurnShown) -> &Shown20 {
    match &t.reply {
        Behavioural::Shown { predictions, .. } => predictions,
        withheld => panic!("turn {} is withheld: {withheld:?}", t.n),
    }
}

/// A closed rehearsal: practice mode, every turn withheld, and no reply, stance, sample
/// count, seed or spread anywhere in what it returns.
fn practice_only(shown: &Shown) {
    let text = payload(shown);
    assert_eq!(shown.mode, Mode::Practice, "{text}");
    assert!(leaks(&text).is_empty(), "{:?} in {text}", leaks(&text));
    for t in &shown.turns {
        assert!(
            matches!(t.reply, Behavioural::Withheld { .. }),
            "turn {}: {text}",
            t.n
        );
    }
    assert!(!shown.resample.allowed, "{text}");
}

fn ledger_rows(db: &Db) -> usize {
    db.read(
        LogId::Ledger,
        &Cut {
            recorded_at: Time(i64::MAX / 4),
        },
    )
    .unwrap()
    .rows
    .len()
}

fn observed_rows(db: &Db) -> usize {
    db.read(
        LogId::Observed,
        &Cut {
            recorded_at: Time(i64::MAX / 4),
        },
    )
    .unwrap()
    .rows
    .len()
}

// ---------------------------------------------------------------------------
// Done 1 and Build 3: a fork replays the permitted prefix from the cache and diverges
// only after it.

#[test]
fn done_1_a_fork_replays_the_prefix_from_the_cache_and_diverges_only_after_it() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-fork");
    let world = world();
    let wired = Wired::new(fx.clone());
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();

    let first = r.start(&start("ann", DRAFTS[0]), at(0)).unwrap();
    let id = first.rehearsal.clone();
    r.turn(&id, DRAFTS[1], None, at(1)).unwrap();
    let whole = r.turn(&id, DRAFTS[2], None, at(2)).unwrap();
    assert_eq!(whole.mode, Mode::Simulated, "{}", payload(&whole));
    assert_eq!(wired.replies.calls(), 3 * SAMPLES);

    // The fork keeps turns 1 and 2: the same drafts, seeds and replies, with no call.
    let calls = wired.replies.calls();
    let fork = r.fork(&id, 2, None, at(3)).unwrap();
    assert_eq!(
        wired.replies.calls(),
        calls,
        "the prefix replays from the cache"
    );
    assert_eq!(fork.forked_from.as_deref(), Some(id.as_str()));
    assert_eq!(fork.forked_at, Some(2));
    assert_eq!(fork.turns.len(), 2);
    for (kept, was) in fork.turns.iter().zip(&whole.turns) {
        assert_eq!(kept.draft, was.draft);
        assert_eq!(kept.reply, was.reply, "turn {}", kept.n);
    }

    // It diverges after turn 2: a new draft, twenty new calls on seeds of its own.
    let draft = "Could we keep the date and cut the scope instead?";
    let diverged = r.turn(&fork.rehearsal, draft, None, at(4)).unwrap();
    assert_eq!(wired.replies.calls(), calls + SAMPLES);
    let new = released(&diverged.turns[2]);
    let old = released(&whole.turns[2]);
    let new_seeds: BTreeSet<u64> = new.seeds.iter().copied().collect();
    assert!(
        old.seeds.iter().all(|s| !new_seeds.contains(s)),
        "the fork's turn draws its own seeds"
    );
    assert_eq!(wired.replies.seeds()[calls..], new.seeds[..]);
    // Each new call carries the kept turns, replayed: your drafts and the replies shown.
    let prompts = wired.replies.prompts.lock().unwrap();
    for prompt in &prompts[calls..] {
        for kept in &whole.turns[..2] {
            assert!(prompt.contains(&kept.draft), "{prompt}");
            let says = &released(kept).shown.as_ref().unwrap().says;
            assert!(prompt.contains(says.as_str()), "{prompt}");
        }
        assert!(
            !prompt.contains(DRAFTS[2]),
            "the dropped turn is not replayed"
        );
        assert!(prompt.contains(draft));
    }
    drop(prompts);
    // The original is unchanged.
    assert_eq!(r.show(&id, at(5)).unwrap().turns, whole.turns);
}

// ---------------------------------------------------------------------------
// Done 2 and Build 4: rehearsing commits no forecast. Taking the choice commits them;
// otherwise they go void, "not taken".

#[test]
fn done_2_rehearsing_commits_no_forecast_and_taking_the_choice_does() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-commits");
    let world = world();
    let advisor = Advisor::new(&db, &world, situation_support::templates())
        .unwrap()
        .with_runs(situation_support::runs());
    let s = advisor
        .describe(
            "Ann wants the launch dates in writing",
            Some(&e("ann")),
            t0(),
        )
        .unwrap();
    let choice = s.choices[0].choice.clone();
    let wired = Wired::new(fx.clone());
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    let ledger = ledger_rows(&db);
    let observed = observed_rows(&db);

    let shown = r
        .start(
            &Start {
                situation: Some(s.id.clone()),
                choice: Some(choice.clone()),
                ..start("ann", DRAFTS[0])
            },
            at(0),
        )
        .unwrap();
    let id = shown.rehearsal.clone();
    r.turn(&id, DRAFTS[1], None, at(1)).unwrap();
    r.fork(&id, 1, Some(DRAFTS[2]), at(2)).unwrap();
    r.resample(&id, None, at(3)).unwrap();
    r.vary(&id, Variation::Email, None).unwrap();
    let shown = r.show(&id, at(4)).unwrap();
    assert_eq!(shown.mode, Mode::Simulated);

    assert_eq!(
        ledger_rows(&db),
        ledger,
        "no forecast, settlement or correction"
    );
    assert_eq!(observed_rows(&db), observed, "no event");
    let after = advisor.situation(&s.id).unwrap();
    assert!(
        after.committed.is_empty() && after.taken.is_none(),
        "{after:#?}"
    );
    assert!(
        after.forecasts.values().all(|f| *f == Fc::Open),
        "{after:#?}"
    );
    let forecasts = shown.forecasts.as_ref().unwrap();
    assert_eq!((forecasts.state, forecasts.reason), (Fc::Open, None));
    assert!(shown.commits.starts_with("nothing"));
    let take = shown.take.as_ref().unwrap();
    assert!(take.open && take.choice == choice, "{take:?}");

    // "I'm taking this" is handed to 4.2: it commits the choice's forecasts, and the
    // plan offered after the last turn is kept with it.
    let plan = shown.plan.clone().unwrap();
    advisor.take(&s.id, choice.as_str(), at(5)).unwrap();
    let record = advisor
        .plan(&s.id, plan.cue.clone(), &plan.ask, plan.expires, at(5))
        .unwrap();
    assert_eq!(record.ask, plan.ask);
    let shown = r.show(&id, at(6)).unwrap();
    assert_eq!(shown.forecasts.unwrap().state, Fc::Committed);
    assert!(!shown.take.unwrap().open);
    let still = shown.plan.as_ref().map(|p| (&p.ask, &p.basis));
    assert_eq!(
        still,
        Some((&plan.ask, &plan.basis)),
        "the plan is still offered, to keep with the choice you took"
    );
}

#[test]
fn done_2_a_rehearsed_choice_never_taken_goes_void_not_taken() {
    let db = folder("rehearse-void");
    let world = world();
    let advisor = Advisor::new(&db, &world, situation_support::templates())
        .unwrap()
        .with_runs(situation_support::runs());
    let s = advisor
        .describe(
            "Ann wants the launch dates in writing",
            Some(&e("ann")),
            t0(),
        )
        .unwrap();
    let choice = s.choices[0].choice.clone();
    let r = Rehearse::open(&db, &world, None).unwrap();
    let with_cal = Start {
        situation: Some(s.id.clone()),
        choice: Some(choice.clone()),
        ..start("cal", DRAFTS[0])
    };
    let refused = r.start(&with_cal, at(0));
    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    let id = r
        .start(
            &Start {
                situation: Some(s.id.clone()),
                choice: Some(choice),
                ..start("ann", DRAFTS[0])
            },
            at(0),
        )
        .unwrap()
        .rehearsal;
    // The deadline passes and you took nothing.
    let late = s.deadline.plus(Span(60));
    advisor.review(late).unwrap();
    let shown = r.show(&id, late).unwrap();
    let forecasts = shown.forecasts.unwrap();
    assert_eq!(
        (forecasts.state, forecasts.reason),
        (Fc::Void, Some("not taken"))
    );
    assert!(shown.plan.is_none() && !shown.take.unwrap().open);
}

// ---------------------------------------------------------------------------
// Done 3 and Build 1: for a person who passed, the twenty replies of a turn come from
// seeds recorded in the frame. A re-run draws twenty new recorded seeds.

#[test]
fn done_3_the_twenty_replies_of_a_turn_come_from_seeds_recorded_in_the_frame() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-seeds");
    let root = db.root().to_path_buf();
    let world = world();
    let wired = Wired::new(fx.clone());
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();

    let shown = r.start(&start("ann", DRAFTS[0]), at(0)).unwrap();
    let id = shown.rehearsal.clone();
    let first = released(&shown.turns[0]).clone();
    assert_eq!(first.basis, "simulated", "a prediction, never a record");
    assert_eq!((first.samples, first.seeds.len()), (SAMPLES, SAMPLES));
    assert_eq!(
        wired.replies.seeds(),
        first.seeds,
        "each call used a recorded seed"
    );
    let distinct: BTreeSet<u64> = first.seeds.iter().copied().collect();
    assert_eq!(distinct.len(), SAMPLES);
    // The reply shown and the spread are what those seeds' stored replies say.
    let (says, stance) = Replies::stored("ann", first.seeds[0]);
    let one = first.shown.as_ref().unwrap();
    assert_eq!((one.says.as_str(), one.stance), (says.as_str(), stance));
    for count in &first.spread {
        let expected = first
            .seeds
            .iter()
            .filter(|s| Replies::stored("ann", **s).1 == count.stance)
            .count();
        assert_eq!(count.count, expected, "stance {}", count.stance);
    }
    assert_eq!(first.failed, 0);

    // After a restart the same seeds give the same replies, from the cache.
    drop(r);
    drop(db);
    let db = Db::open(&root).unwrap();
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    let again = r.saved_turn(&id, 1, at(1)).unwrap();
    assert_eq!(released(&again), &first);
    assert_eq!(wired.replies.calls(), SAMPLES);

    // Re-run 20 samples: new seeds, recorded, and only those asked.
    let rerun = r.resample(&id, None, at(2)).unwrap();
    let second = released(&rerun.turns[0]);
    assert_eq!(second.draw, 1);
    assert!(
        second.seeds.iter().all(|s| !distinct.contains(s)),
        "new seeds"
    );
    assert_eq!(wired.replies.seeds()[SAMPLES..], second.seeds[..]);
}

// ---------------------------------------------------------------------------
// Build 1: the gate first. Failed and untested set-ups make no persona call and return
// no reply, stance, sample count or spread; they say why, with notes on the draft and
// the timing the timing layer permits.

#[test]
fn build_1_failed_and_untested_people_get_practice_with_no_persona_call() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-gate");
    let world = world();
    let wired = Wired::new(fx.clone());
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    for (person, why) in [("cal", "failed"), ("dee", "not tested yet")] {
        let shown = r.start(&start(person, DRAFTS[0]), at(0)).unwrap();
        let id = shown.rehearsal.clone();
        practice_only(&shown);
        assert!(shown.why.contains(why), "{person}: {}", shown.why);
        let turn = &shown.turns[0];
        assert!(!turn.notes.is_empty(), "feedback on the draft");
        assert!(turn.timing.expect.is_some(), "{:?}", turn.timing);
        match &turn.reply {
            Behavioural::Withheld { why: w } => assert!(w.contains(why), "{w}"),
            shown => panic!("{shown:?}"),
        }
        // Every other door is closed the same way.
        practice_only(&r.turn(&id, DRAFTS[1], None, at(1)).unwrap());
        practice_only(&r.fork(&id, 1, Some(DRAFTS[2]), at(2)).unwrap());
        practice_only(&r.show(&id, at(3)).unwrap());
        let refused = r.resample(&id, None, at(4));
        assert!(matches!(refused, Err(Error::Refused(_))), "{refused:?}");
        r.vary(&id, Variation::DateRange, None).unwrap();
    }
    assert_eq!(wired.replies.calls(), 0, "no persona call for Cal or Dee");

    // With nothing wired, even Ann gets practice and nothing is sampled.
    let unwired = Rehearse::open(&db, &world, None).unwrap();
    let shown = unwired.start(&start("ann", DRAFTS[0]), at(5)).unwrap();
    practice_only(&shown);
    assert_eq!(wired.replies.calls(), 0);
}

// ---------------------------------------------------------------------------
// Build 2: notes on wording come from the draft alone, the same in either mode; replies
// are marked simulated and timing names what it rests on.

#[test]
fn build_2_notes_come_from_the_draft_alone_in_either_mode() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-notes");
    let world = world();
    let wired = Wired::new(fx.clone());
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    let ann = r.start(&start("ann", DRAFTS[0]), at(0)).unwrap();
    let cal = r.start(&start("cal", DRAFTS[0]), at(0)).unwrap();
    assert_eq!(ann.mode, Mode::Simulated);
    assert_eq!(cal.mode, Mode::Practice);
    assert_eq!(ann.turns[0].notes, notes(DRAFTS[0], false));
    assert_eq!(cal.turns[0].notes, ann.turns[0].notes);
    let said: Vec<&str> = ann.turns[0].notes.iter().map(|n| n.note.as_str()).collect();
    assert!(said.iter().any(|n| n.contains("soon")), "{said:?}");
    assert!(
        said.iter().any(|n| n.contains("about two weeks")),
        "{said:?}"
    );
    // No note, timing line or plan speaks of a reaction.
    for shown in [&ann, &cal] {
        for t in &shown.turns {
            let text = payload(&(&t.notes, &t.timing));
            assert!(leaks(&text).is_empty(), "{text}");
            assert!(!text.contains("Stored reply"), "{text}");
        }
    }
    // Timing is the timing layer's in either mode, and says what it rests on.
    let (a, c) = (&ann.turns[0].timing, &cal.turns[0].timing);
    assert_eq!(
        (&a.behaviour, a.grounding, &a.basis),
        (&c.behaviour, c.grounding, &c.basis)
    );
    assert!(a.basis.contains("not yet scored"), "{a:?}");
}

// ---------------------------------------------------------------------------
// Build 7: "Try a variation" works in both modes; only a current pass re-runs samples.

#[test]
fn build_7_variations_work_in_both_modes() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-vary");
    let world = world();
    let wired = Wired::new(fx.clone());
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    let ann = r.start(&start("ann", DRAFTS[0]), at(0)).unwrap();
    let cal = r.start(&start("cal", DRAFTS[0]), at(0)).unwrap();
    assert!(ann.resample.allowed);
    assert!(!cal.resample.allowed);
    for v in Variation::ALL {
        let a = r.vary(&ann.rehearsal, v, None).unwrap();
        let c = r.vary(&cal.rehearsal, v, None).unwrap();
        assert_ne!(a.draft, DRAFTS[0], "{v:?}");
        assert_eq!(a.variation, v);
        assert_eq!(c.variation, v);
    }
    let brief = r.vary(&ann.rehearsal, Variation::BriefFirst, None).unwrap();
    assert!(
        brief.draft.contains("maya"),
        "Ann reports to Maya: {}",
        brief.draft
    );
    let calls = wired.replies.calls();
    // A variation sent as a turn is a turn like any other.
    let email = r.vary(&cal.rehearsal, Variation::Email, None).unwrap();
    let sent = r
        .turn(&cal.rehearsal, &email.draft, Some(email.channel), at(1))
        .unwrap();
    assert_eq!(sent.turns[1].channel, email.channel);
    assert_eq!(wired.replies.calls(), calls);
}

// ---------------------------------------------------------------------------
// Done 4 and Build 3, in the advisor: Ann passed and a turn was saved; the prompt
// changes A → B → C → A within 30 days, and the folder is opened again. After each
// change and the restart, no prediction from an earlier activation comes back by a saved
// turn, a re-read, a fork or a re-run, and practice still works without a persona call.

#[test]
fn done_4_a_rolled_back_prompt_never_brings_back_a_saved_reply() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-rollback");
    let root = db.root().to_path_buf();
    let world = world();
    let wired = Wired::new(fx.clone());
    let saved = {
        let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
        let shown = r.start(&start("ann", DRAFTS[0]), at(0)).unwrap();
        released(&shown.turns[0]);
        shown.rehearsal
    };
    let calls = wired.replies.calls();
    assert_eq!(calls, SAMPLES);

    let check = |db: &Db, when: Time, step: &str| {
        let r = Rehearse::open(db, &world, Some(&wired)).unwrap();
        practice_only(&r.show(&saved, when).unwrap());
        let turn = r.saved_turn(&saved, 1, when).unwrap();
        assert!(
            matches!(turn.reply, Behavioural::Withheld { .. }),
            "{step}: {turn:?}"
        );
        assert!(leaks(&payload(&turn)).is_empty(), "{step}");
        practice_only(&r.fork(&saved, 1, None, when).unwrap());
        practice_only(&r.fork(&saved, 1, Some(DRAFTS[1]), when).unwrap());
        let refused = r.resample(&saved, None, when);
        assert!(
            matches!(refused, Err(Error::Refused(_))),
            "{step}: {refused:?}"
        );
        let fresh = r.start(&start("ann", DRAFTS[0]), when).unwrap();
        practice_only(&fresh);
        assert!(
            !fresh.turns[0].notes.is_empty(),
            "{step}: practice still works"
        );
        assert_eq!(wired.replies.calls(), calls, "{step}: no persona call");
    };
    for (day, step) in [(1, "B"), (2, "C"), (3, "A")] {
        wired.set(prompts(step));
        check(&db, t0().plus(days(day)), step);
    }
    drop(db);
    let db = Db::open(&root).unwrap();
    check(&db, t0().plus(days(4)), "restart");

    // Ann's next hundred replies come in, and after the cooldown she passes again under
    // A, the prompt set the turn was saved under, as a new activation. The saved turn
    // still comes back without its reply; new turns get simulated replies.
    wired.fixture.import(&[ann(440), cal(340), dee(299)]);
    let later = t0().plus(days(31));
    Fidelity::open(&db)
        .unwrap()
        .tick(&*wired.fixture, later)
        .unwrap();
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    let gate = r.gate(&e("ann"), later).unwrap();
    assert!(gate.open && gate.activation == Some(4), "{gate:#?}");
    let shown = r.show(&saved, later).unwrap();
    assert_eq!(shown.mode, Mode::Simulated);
    let earlier = |t: &TurnShown| match &t.reply {
        Behavioural::Withheld { why } => assert_eq!(why, "sampled under an earlier set-up"),
        shown => panic!("a reply from activation 1 came back: {shown:?}"),
    };
    earlier(&shown.turns[0]);
    assert!(leaks(&payload(&shown.turns[0])).is_empty());
    earlier(&r.saved_turn(&saved, 1, later).unwrap());
    let fork = r.fork(&saved, 1, Some(DRAFTS[1]), later).unwrap();
    earlier(&fork.turns[0]);
    let new = released(&fork.turns[1]);
    assert_eq!(wired.replies.calls(), calls + SAMPLES);
    // Its replies carry no word of the withheld turn's: the conversation so far is your
    // draft alone.
    let prompts = wired.replies.prompts.lock().unwrap();
    assert!(prompts[calls..].iter().all(|p| !p.contains("Stored reply")));
    drop(prompts);
    assert_eq!(new.seeds.len(), SAMPLES);
}

// ---------------------------------------------------------------------------
// Build 8: the "Ask about" tab: a question about the person, answered from the card and
// its evidence with the rows it used, in the app's own voice.

#[test]
fn build_8_ask_about_answers_from_the_card_and_its_records_the_same_in_either_mode() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-ask");
    let world = world();
    let now = at(5);
    remember_ann(&db, now);
    let wired = Wired::new(fx.clone());
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    assert!(r.gate(&e("ann"), now).unwrap().open, "Ann passed under A");

    // The row it used, and the records behind it with their words and dates.
    let slips = "Does ann ask for a range when a date slips?";
    let open = r.ask(&e("ann"), slips, now).unwrap();
    assert_eq!(open.rows.len(), 1, "{open:#?}");
    let row = &open.rows[0];
    assert_eq!(
        (row.situation.as_str(), row.behaviour.as_str(), row.origin),
        ("a date slips", "asks for a range of dates", Origin::Records)
    );
    let cited: Vec<&str> = row.records.iter().map(|s| s.record.as_str()).collect();
    assert_eq!(cited, ["ann-1", "ann-2", "ann-3"], "{row:#?}");
    assert!(
        row.records
            .iter()
            .all(|s| s.at < now && s.from.as_deref() == Some("ann") && s.text.is_some()),
        "{row:#?}"
    );
    assert_eq!(row.count as usize, cited.len());
    assert!(
        row.line.contains(&format!(
            "{} records for, {} against",
            row.count, row.against
        )),
        "{}",
        row.line
    );
    assert!(
        open.answer.starts_with("From your records about ann"),
        "{}",
        open.answer
    );
    // Her words that a used row already cites are not repeated.
    assert!(open.words.is_empty(), "{open:#?}");

    // Never a candidate row, a message dated after the question, or anything that reads
    // as a reaction: what the records show, in the app's own voice.
    let text = payload(&open).to_lowercase();
    assert!(!text.contains("escalates"), "{text}");
    assert!(!text.contains(LATER), "{text}");
    assert!(leaks(&payload(&open)).is_empty(), "{text}");
    for word in [
        "would", "will", "likely", "probably", "expect", "predict", "forecast", "simulat",
        "stance", "sample", "reply", "withheld",
    ] {
        assert!(!text.contains(word), "{word:?} in {text}");
    }

    // No model is asked, and the answer is the same whether the gate is open or closed,
    // or nothing is wired at all.
    assert_eq!(wired.replies.calls(), 0);
    wired.set(prompts("B"));
    assert!(!r.gate(&e("ann"), now).unwrap().open, "B is not tested");
    assert_eq!(r.ask(&e("ann"), slips, now).unwrap(), open);
    let bare = Rehearse::open(&db, &world, None).unwrap();
    assert_eq!(bare.ask(&e("ann"), slips, now).unwrap(), open);
    assert_eq!(wired.replies.calls(), 0);

    // A row you stated says so and cites no record; her own words that bear on the
    // question come with it, dated.
    let review = r
        .ask(&e("ann"), "What does ann want when a review is moved?", now)
        .unwrap();
    assert_eq!(review.rows.len(), 1, "{review:#?}");
    assert_eq!(review.rows[0].origin, Origin::Stated);
    assert!(review.rows[0].records.is_empty());
    assert!(
        review.rows[0].line.starts_with("You stated"),
        "{}",
        review.rows[0].line
    );
    let words: Vec<&str> = review.words.iter().map(|s| s.record.as_str()).collect();
    assert_eq!(words, ["ann-4"], "{review:#?}");

    // A question the card does not answer says so, and what the card has rows about.
    let lunch = r
        .ask(&e("ann"), "Does ann like long lunches?", now)
        .unwrap();
    assert!(
        lunch.rows.is_empty() && lunch.words.is_empty(),
        "{lunch:#?}"
    );
    assert!(
        lunch
            .answer
            .starts_with("Nothing on ann's card answers that"),
        "{}",
        lunch.answer
    );
    assert_eq!(lunch.covers, ["a date slips", "a review is moved"]);

    // Cal failed the test and has no card: the tab still answers, from nothing.
    let cal = r.ask(&e("cal"), slips, now).unwrap();
    assert!(cal.rows.is_empty() && cal.covers.is_empty(), "{cal:#?}");
    assert!(cal.answer.contains("no rows yet"), "{}", cal.answer);

    // A question is needed, about someone in the world.
    assert!(matches!(
        r.ask(&e("ann"), "  ", now),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        r.ask(&e("nobody"), slips, now),
        Err(Error::Invalid(_))
    ));
}

/// Issue 322: the answer and its basis name the person as their card does. Issue 326: when
/// they last wrote is the date of their newest message, which is cited, and an answer that
/// finds nothing names questions that find something.
#[test]
fn ask_about_names_the_person_and_says_when_they_last_wrote() {
    let db = folder("rehearse-ask-name");
    let mut world = world();
    let card = world.entities.get_mut(&e("ann")).unwrap();
    card.stated
        .insert("name".into(), Value::Text("Ann Field".into()));
    let now = at(5);
    remember_ann(&db, now);
    let r = Rehearse::open(&db, &world, None).unwrap();
    let ask = |question: &str| r.ask(&e("ann"), question, now).unwrap();
    let on = |a: &advisor::rehearse::Asked| -> Vec<String> {
        a.words.iter().map(|s| s.record.clone()).collect()
    };

    // The newest message before the question. One dated a day later is left out.
    let last = ask("When did Ann Field last reply?");
    let day = now.plus(Span(-11 * 86_400));
    assert_eq!(
        (last.last, on(&last)),
        (Some(day), vec!["ann-4".to_owned()])
    );
    assert!(
        last.answer.starts_with("Ann Field last wrote on "),
        "{last:#?}"
    );
    assert!(
        last.basis.starts_with("Ann Field's card as of "),
        "{last:#?}"
    );
    // About something, it is answered from what bears on it.
    let range = ask("When did Ann Field last write about a range?");
    assert!(range.last.is_none() && !range.rows.is_empty(), "{range:#?}");
    assert!(range.answer.contains("about Ann Field"), "{range:#?}");

    let none = ask("Does Ann Field like long lunches?");
    assert!(none.rows.is_empty() && none.words.is_empty(), "{none:#?}");
    let said = &none.answer;
    assert!(said.starts_with("Nothing on Ann Field's card"), "{said}");
    let can: Vec<&str> = said
        .split('“')
        .skip(1)
        .map(|s| s.split_once('”').unwrap().0)
        .collect();
    assert_eq!(can.len(), 2, "{said}");
    for question in can {
        let found = ask(question);
        assert!(
            !found.rows.is_empty() || !found.words.is_empty(),
            "{question}: {found:#?}"
        );
    }
}

/// A few runs drew another figure from the same estimate for every draft: 40% here and 60%
/// there, beside a Compare screen that said 49%.
#[test]
fn standalone_practice_gives_what_your_estimate_gives_and_predicts_no_reply() {
    let db = folder("practice-timing");
    let w = world();
    let r = Rehearse::open(&db, &w, None).unwrap();
    for draft in DRAFTS {
        let shown = r.start(&start("cal", draft), at(0)).unwrap();
        practice_only(&shown);
        let timing = &shown.turns[0].timing;
        assert_eq!(
            timing.summary.as_deref(),
            Some(
                "Reply within about 2 days in 49% of cases, your starting estimate · median \
                 among replies 59 minutes"
            ),
            "{timing:?}"
        );
        assert!(timing.basis.starts_with("Worked out as in Compare"));
    }
}

/// A draft to someone who has answered you starts where a comparison about them does. Cal
/// answered three of four messages, each after 20 minutes: (3 + 3 x 50%) / (4 + 3).
#[test]
fn practice_with_someone_who_has_answered_you_starts_from_their_own_answers() {
    let db = folder("practice-own-answers");
    let seen = |kind: &str, n: i64, when: Time| {
        let via = Value::Text(r#"[{"source":"mail","native_id":"x"}]"#.into());
        let fields = [("seen_via".to_owned(), via)].into_iter().collect();
        let mut event = Event::draft(kind, when, vec![e("cal")], fields);
        event.id = EventId::new(format!("{kind}-{n}"));
        event.recorded_at = at(0);
        Row::Event(event)
    };
    let sent = |n: i64| at(0).plus(Span(-86_400 * (10 - n)));
    let asks = (0..4).map(|n| seen("people/message", n, sent(n)));
    let answers = (0..3).map(|n| seen("people/replied", n, sent(n).plus(Span(1_200))));
    let read = Cursor {
        source: SourceId::new("mail"),
        position: "1".into(),
        watermark: at(0),
    };
    let rows: Vec<Row> = asks.chain(answers).collect();
    db.append(LogId::Observed, at(0), &rows, Some(&read))
        .unwrap();

    let w = world();
    let r = Rehearse::open(&db, &w, None).unwrap();
    let shown = r.start(&start("cal", DRAFTS[0]), at(0)).unwrap();
    practice_only(&shown);
    assert_eq!(
        shown.turns[0].timing.summary.as_deref(),
        Some(
            "Reply within about 2 days in 64.3% of cases, from the 4 messages you sent only to \
             them · median among replies 20 minutes"
        ),
        "{:?}",
        shown.turns[0].timing
    );
}

// ---------------------------------------------------------------------------
// Issue #270: Rehearse opened from an ask you owe answers that ask. It quotes the ask,
// keeps it with the rehearsal and its forks, and each persona call carries it as a
// record of its source, ahead of your draft.

/// Ann's address, as her ask names it.
const ANN: &str = "ann@example.invalid";

/// Only Ann's address is known: it is her.
struct OnlyAnn;

impl commitments::People for OnlyAnn {
    fn entity(&self, handle: &str) -> Option<kernel::nouns::EntityId> {
        (handle == ANN).then(|| e("ann"))
    }
}

/// An ask Ann made of you in a record from the fidelity fixture's personal source, as
/// Today lists it under "You owe". The item's id.
fn asked_by_ann(db: &Db, sentence: &str, when: Time) -> String {
    use kernel::nouns::Value;
    let event = situation_support::record(
        db,
        "ann-ask-1",
        "message",
        when,
        &["ann"],
        &[
            ("sender_id", Value::Text(ANN.into())),
            ("thread_id", Value::Text("ann-thread".into())),
            ("body_text", Value::Text(sentence.into())),
            (
                "seen_via",
                Value::Text(
                    serde_json::json!([{"source": fidelity_support::SOURCE, "native_id": "ann-ask-1"}])
                        .to_string(),
                ),
            ),
        ],
    );
    commitments::Commitments::open(db)
        .unwrap()
        .asked(
            &commitments::records::Record::of(1, event),
            sentence,
            "check the launch dates",
            None,
            0.9,
            "test/ask",
            &OnlyAnn,
            when,
        )
        .unwrap()
}

#[test]
fn issue_270_a_rehearsal_from_an_ask_quotes_it_keeps_it_and_tells_the_reply() {
    let fx = Arc::new(fixture("A"));
    let db = folder("rehearse-ask");
    let world = world();
    let wired = Wired::new(fx);
    let r = Rehearse::open(&db, &world, Some(&wired)).unwrap();
    let sentence = "Can you check the launch dates before Thursday?";
    let ask = asked_by_ann(&db, sentence, at(0));

    let first = r
        .start(
            &Start {
                ask: Some(ask.clone()),
                ..start("ann", DRAFTS[0])
            },
            at(1),
        )
        .unwrap();
    assert_eq!(first.mode, Mode::Simulated, "{}", payload(&first));
    let quoted = first.ask.as_ref().expect("the rehearsal quotes its ask");
    assert_eq!(quoted.item, ask);
    assert_eq!(quoted.sentence, sentence);
    assert_eq!(quoted.what, "check the launch dates");
    assert_eq!(quoted.source, fidelity_support::SOURCE);

    // Every persona call carries the ask as Ann's record, before your draft.
    let prompts = wired.replies.prompts.lock().unwrap().clone();
    assert_eq!(prompts.len(), SAMPLES);
    for prompt in &prompts {
        let record = prompt
            .find("record=\"ann-ask-1\"")
            .unwrap_or_else(|| panic!("the ask is not in the prompt: {prompt}"));
        let quote = prompt.find(sentence).expect("the ask's words");
        let draft = prompt.find(DRAFTS[0]).expect("your draft");
        assert!(record < quote && quote < draft, "{prompt}");
    }

    // A second turn, a re-read and a fork keep it.
    let id = first.rehearsal.clone();
    r.turn(&id, DRAFTS[1], None, at(2)).unwrap();
    for prompt in &wired.replies.prompts.lock().unwrap()[SAMPLES..] {
        assert!(prompt.contains(sentence), "{prompt}");
    }
    assert_eq!(r.show(&id, at(3)).unwrap().ask, first.ask);
    assert_eq!(r.fork(&id, 1, None, at(4)).unwrap().ask, first.ask);

    // A rehearsal with no ask quotes none, and its calls carry no record.
    let plain = r.start(&start("ann", DRAFTS[2]), at(5)).unwrap();
    assert_eq!(plain.ask, None);
    let last = wired
        .replies
        .prompts
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert!(!last.contains(sentence), "{last}");

    // An ask is answered to the person who made it, and only an ask you owe.
    assert!(matches!(
        r.start(
            &Start {
                ask: Some(ask.clone()),
                ..start("cal", DRAFTS[0])
            },
            at(6)
        ),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        r.start(
            &Start {
                ask: Some("no-such-ask".into()),
                ..start("ann", DRAFTS[0])
            },
            at(6)
        ),
        Err(Error::NotFound(_))
    ));
}
