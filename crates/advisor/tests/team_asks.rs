//! Issue #197: an ask can be put to a team. Each test names the acceptance sentence it
//! checks. Real components throughout: the people pack, a data folder, the advisor's
//! pass, the run sets and the gate. No model is called, and every name, address, channel
//! and text here is invented.
//!
//! In the fixtures' fortnight Maya answered both asks you sent her inside two days, and
//! the storage team one of two.

mod situation_support;
mod support;

use std::cell::RefCell;
use std::path::Path;

use advisor::runs::{Runner, Runs, Shown, Variant};
use advisor::situations::{Advisor, Drafted, Error, Fc, Record, Situation, State, Verdict, gate};
use advisor::triggers;
use kernel::api::{Cursor, LogId, Row, Source, Store};
use kernel::engine::World;
use kernel::nouns::{EntityId, Event, EventId, QuestionTemplateId, SourceId, Span, Time, Value};
use scoring::ledger::Ledger;
use serde_json::json;
use situation_support::*;
use store::Db;
use support::{scratch, t};

const MAYA: &str = "people/person_ask_them@maya";
const STORAGE: &str = "people/team_ask_them@storage";
const DESIGN: &str = "people/team_ask_them@design";
const REPLY: &str = "people/replies_within-v1";
const TEAM_REPLY: &str = "people/team_replies_within-v1";
const TEAM_REPLIES: &str = "people/team_replies-v1";
const ASKED: &str = "people/team_asked";
const REPLIED: &str = "people/team_replied";
const WORDS: &str = "Who should check the shelf plan?";

const YOU: &str = "sam@example.invalid";
const MAYA_MAIL: &str = "maya@example.invalid";
const NOOR: &str = "noor@example.invalid";
const LIST: &str = "storage-team@example.invalid";
const CHANNEL: &str = "C0STORE";
const HOUR: Span = Span(3_600);

fn id(name: &str) -> EntityId {
    EntityId::new(name)
}

fn later(hours: i64) -> Time {
    raised().plus(Span(hours * 3_600))
}

/// The people world, with the storage team's list address and more invented teams, each
/// known by its handle.
fn world_with(teams: &[&str]) -> World {
    let mut world = world();
    let storage = world.entities.get_mut(&id("storage")).unwrap();
    storage.keys.insert("email".into(), LIST.into());
    for name in teams {
        let mut team = world.entities[&id("storage")].clone();
        team.id = id(name);
        team.keys = [("handle".to_owned(), format!("{name}-all"))].into();
        world.entities.insert(team.id.clone(), team);
    }
    world
}

/// The channel that a confirmed identifier says is the storage team's (#183).
fn in_channel(e: &Event) -> Vec<EntityId> {
    match e.fields.get("channel_id").and_then(Value::as_text) {
        Some(CHANNEL) => vec![id("storage")],
        _ => Vec::new(),
    }
}

fn advisor<'a>(db: &'a Db, world: &'a World, runs: Runs) -> Advisor<'a> {
    Advisor::new(db, world, templates())
        .unwrap()
        .with_runs(runs)
        .with_identifiers(in_channel)
}

/// Asks put to a team three days before the situation and earlier, each answered or not.
fn asked_before(db: &Db, team: &str, answered: &[bool]) {
    for (i, yes) in answered.iter().enumerate() {
        let at = raised().plus(Span(-(3 + i as i64) * 86_400));
        record(db, &format!("ask-{team}-{i}"), ASKED, at, &[team], &[]);
        if *yes {
            let back = at.plus(HOUR);
            record(db, &format!("back-{team}-{i}"), REPLIED, back, &[team], &[]);
        }
    }
}

/// Describe the ask, play its run set and show it.
fn described(advisor: &Advisor<'_>, who: &[&str]) -> Situation {
    let who: Vec<EntityId> = who.iter().map(|w| id(w)).collect();
    let s = advisor.describe_candidates(WORDS, &who, raised()).unwrap();
    advisor.simulate(raised()).unwrap();
    advisor.pass(raised()).unwrap();
    advisor.situation(&s.id).unwrap()
}

fn choice<'s>(s: &'s Situation, key: &str) -> &'s Drafted {
    s.choices
        .iter()
        .find(|c| c.choice.as_str() == key)
        .unwrap_or_else(|| panic!("no choice {key}: {:?}", s.choices))
}

/// A candidate's own record: the asks put to it, and how many it answered.
fn own(s: &Situation, key: &str) -> (u32, u32) {
    let c = choice(s, key).candidate.as_ref().unwrap();
    (c.asks, c.replied)
}

fn raw(shown: &Shown, key: &str) -> f64 {
    shown
        .choices
        .iter()
        .find(|c| c.choice.as_str() == key)
        .unwrap_or_else(|| panic!("{key} was not played: {shown:?}"))
        .lead
        .raw
}

// ---------------------------------------------------------------------------
// 1. The pack states an ask to a team, its reply, the question and the behaviour.

#[test]
fn the_pack_states_an_ask_to_a_team_and_its_reply_as_an_assumption() {
    use kernel::schema::Grounding;
    let schema = world().schema;
    let team = &schema.kinds[&kernel::nouns::KindId::new("people/team")];
    for event in [ASKED, REPLIED] {
        assert!(
            team.events
                .contains_key(&kernel::nouns::EventType::new(event)),
            "{event}"
        );
    }
    let q = &schema.questions[&QuestionTemplateId::new(TEAM_REPLY)];
    assert_eq!(q.about.as_str(), "people/team");
    assert_eq!(q.text, "does anyone on the team reply within two days?");
    let one = &schema.questions[&QuestionTemplateId::new(REPLY)];
    assert_eq!((q.horizon, &q.answer), (one.horizon, &one.answer));
    let b = &schema.behaviours[&kernel::nouns::BehaviourId::new(TEAM_REPLIES)];
    assert!(b.active && b.grounding == Grounding::Assumed, "{b:?}");
    assert!(
        b.on.contains(&kernel::nouns::EventType::new(ASKED)),
        "{b:?}"
    );
    let odd = std::fs::read_to_string(pack_dir().join("ODD.md")).unwrap();
    let says = odd
        .split("\n\n")
        .find(|p| p.contains(TEAM_REPLIES))
        .expect("ODD.md describes the behaviour");
    assert!(says.contains("This is an assumption."), "{says}");
}

// ---------------------------------------------------------------------------
// 2. An ask names people and teams, each shown at the rate of its own record.

#[test]
fn a_person_and_teams_in_one_ask_each_play_at_their_own_record() {
    let db = fresh("team-mixed");
    let world = world_with(&["design"]);
    asked_before(&db, "design", &[false, false, false]);
    let advisor = advisor(&db, &world, runs());
    // Whoever is named first, the shares are each one's own.
    for who in [["maya", "storage", "design"], ["design", "storage", "maya"]] {
        let s = described(&advisor, &who);
        assert_eq!(s.state, State::Shown, "{s:?}");
        assert_eq!(own(&s, MAYA), (2, 2));
        assert_eq!(own(&s, STORAGE), (2, 1));
        assert_eq!(own(&s, DESIGN), (3, 0));
        assert!(choice(&s, DESIGN).why.contains("0 of 3"), "{:?}", s.choices);
        assert!(s.choices.iter().all(|c| c.not_forecast.is_empty()), "{s:?}");

        let runner = Runner::new(&db, &world).unwrap();
        let job = s.job.clone().expect("the candidates are played");
        let plan = runner.plan(&job).unwrap();
        let chance = |name: &str, behaviour: &str| {
            let i = plan.choices.iter().position(|c| c.subject == id(name));
            let played = plan.world_for(&world, Variant::Base, i.unwrap());
            played.schema.behaviours[&kernel::nouns::BehaviourId::new(behaviour)].params["chance"]
                .clone()
        };
        assert_eq!(
            chance("maya", "people/reply_assumed-v1"),
            Value::Number(1.0)
        );
        assert_eq!(chance("storage", TEAM_REPLIES), Value::Number(0.5));
        assert_eq!(chance("design", TEAM_REPLIES), Value::Number(0.0));

        let shown = runner.shown(&job, raised()).unwrap();
        // Not the pack's starting chance, a half: this team answered none.
        assert_eq!(raw(&shown, DESIGN), 0.0);
        assert!(raw(&shown, MAYA) >= 0.75, "{}", raw(&shown, MAYA));
        let order = |k: &str| shown.choices.iter().find(|c| c.choice.as_str() == k);
        assert!(order(MAYA).unwrap().score > order(DESIGN).unwrap().score);
        assert_eq!(shown.leader.as_ref().map(|c| c.as_str()), Some(MAYA));

        // Each choice shows the share of its own question, and only questions about it.
        let card = advisor.card(&s.id, later(1)).unwrap();
        for c in &card.choices {
            assert!(c.lead.is_some(), "{} shows its share: {card:?}", c.choice);
            let mine = if c.choice.as_str() == MAYA {
                REPLY
            } else {
                TEAM_REPLY
            };
            assert!(c.questions.contains_key(mine), "{c:?}");
        }
        advisor.dismiss(&s.id, raised()).unwrap();
    }
}

#[test]
fn teams_alone_can_be_the_candidates_and_the_ask_ends_with_its_window() {
    let db = fresh("team-only");
    let world = world_with(&["design"]);
    asked_before(&db, "design", &[true, true]);
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["storage", "design"]);
    // The question about a proposal, two weeks long, is no part of an ask.
    assert_eq!(s.deadline, raised().plus(Span(2 * 86_400)));
    for c in &s.choices {
        let opened: Vec<&str> = c.opens.iter().map(|o| o.template.as_str()).collect();
        assert_eq!(opened, [TEAM_REPLY], "{c:?}");
    }
    let runner = Runner::new(&db, &world).unwrap();
    let shown = runner.shown(s.job.as_ref().unwrap(), raised()).unwrap();
    assert_eq!(shown.lead.question.as_str(), TEAM_REPLY);
    assert!(raw(&shown, DESIGN) >= 0.75, "{}", raw(&shown, DESIGN));
}

// ---------------------------------------------------------------------------
// 4. A team with no past ask is held back, with the reason, and is not ranked.

#[test]
fn a_team_never_asked_is_held_back_with_the_reason_and_not_ranked() {
    let db = fresh("team-held-back");
    let world = world_with(&["design"]);
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["design", "maya"]);
    let design = choice(&s, DESIGN);
    let held = design.candidate.as_ref().unwrap();
    assert_eq!((held.asks, held.replied), (0, 0));
    let why = held.held_back.clone().expect("the team is held back");
    assert!(why.contains("no record of their own"), "{why}");
    assert!(design.why.contains(&why), "{design:?}");

    let runner = Runner::new(&db, &world).unwrap();
    let job = s.job.clone().unwrap();
    let shown = runner.shown(&job, raised()).unwrap();
    let played: Vec<&str> = shown.choices.iter().map(|c| c.choice.as_str()).collect();
    assert_eq!(played, [MAYA], "only the candidate with a record is played");
    let card = advisor.card(&s.id, later(1)).unwrap();
    let row = card.choices.iter().find(|c| c.choice.as_str() == DESIGN);
    assert_eq!(row.unwrap().lead, None);
}

// ---------------------------------------------------------------------------
// 5. Candidates whose questions have different windows or outcomes are refused with the
//    reason. Nothing is stored.

#[test]
fn candidates_asked_over_different_windows_or_outcomes_are_refused_and_nothing_is_stored() {
    use kernel::questions::AnswerShape;
    let question = QuestionTemplateId::new(TEAM_REPLY);
    let mut slower = world();
    slower.schema.questions.get_mut(&question).unwrap().horizon = Span(5 * 86_400);
    let mut wider = world();
    wider.schema.questions.get_mut(&question).unwrap().answer =
        AnswerShape::Outcomes(vec!["yes".into(), "no".into(), "later".into()]);

    for (name, world, why) in [
        ("window", &slower, ["2d", "5d"]),
        ("outcomes", &wider, ["yes, no", "later"]),
    ] {
        let db = fresh(&format!("team-refused-{name}"));
        let advisor = advisor(&db, world, runs());
        let rows = || {
            let cut = kernel::api::Cut {
                recorded_at: Time(i64::MAX / 4),
            };
            [LogId::Observed, LogId::Ledger].map(|log| db.read(log, &cut).unwrap().rows.len())
        };
        let before = rows();
        for who in [["maya", "storage"], ["storage", "maya"]] {
            match advisor.describe_candidates(WORDS, &who.map(id), raised()) {
                Err(Error::Invalid(said)) => {
                    for part in why.iter().chain(&["maya", "storage"]) {
                        assert!(said.contains(part), "{name}: {said}");
                    }
                }
                other => panic!("{name}: {other:?}"),
            }
        }
        assert_eq!(rows(), before, "{name}: nothing is stored");
        assert!(advisor.situations().unwrap().is_empty(), "{name}");
    }
}

// ---------------------------------------------------------------------------
// 7. Taking a team commits the team's forecasts only. The others go void. A pick appears
//    only under the existing gate.

#[test]
fn taking_a_team_commits_its_forecasts_only_and_the_others_go_void() {
    let db = fresh("team-take");
    let world = world_with(&[]);
    let advisor = advisor(&db, &world, runs());
    let s = described(&advisor, &["maya", "storage"]);
    let taken = advisor.take(&s.id, STORAGE, later(1)).unwrap();
    assert_eq!(taken.state, State::Acted);
    assert_eq!(taken.forecasts[STORAGE], Fc::Committed, "{:?}", taken.note);
    assert_eq!(taken.forecasts[MAYA], Fc::Void);

    let ledger = Ledger::read(&db, Time(i64::MAX / 4)).unwrap();
    let made: Vec<_> = ledger
        .forecasts()
        .iter()
        .filter(|f| f.question.opened == later(1))
        .collect();
    assert_eq!(made.len(), 1, "{made:?}");
    let f = made[0];
    assert_eq!(taken.committed, std::slice::from_ref(&f.id));
    assert_eq!(f.question.subject, id("storage"));
    assert_eq!(f.question.template.as_str(), TEAM_REPLY);
    // Scored under the team's own set-up, so its record is not Maya's.
    let behaviours: Vec<&str> = f
        .frame
        .setup
        .behaviours
        .iter()
        .map(|b| b.behaviour.as_str())
        .collect();
    assert_eq!(behaviours, [TEAM_REPLIES]);
}

#[test]
fn a_pick_needs_the_record_of_every_question_the_candidates_are_ranked_on() {
    let db = fresh("team-gate");
    let world = world_with(&["design"]);
    // Enough asks on each side for a clear lead: Maya's fortnight holds two.
    asked_before(&db, "design", &[false; 20]);
    for i in 0..18 {
        let at = raised().plus(Span(-(20 + i) * 86_400));
        record(
            &db,
            &format!("ask-{i}"),
            "people/message",
            at,
            &["maya"],
            &[],
        );
        record(
            &db,
            &format!("back-{i}"),
            "people/replied",
            at.plus(HOUR),
            &["maya"],
            &[],
        );
    }
    let advisor = advisor(&db, &world, Runs { first: 40, max: 40 });
    let s = described(&advisor, &["maya", "design"]);
    assert_eq!((own(&s, MAYA), own(&s, DESIGN)), ((20, 20), (20, 0)));
    let verdict = s.verdict.clone().unwrap();
    assert!(matches!(verdict, Verdict::HeldBack { .. }), "{verdict:?}");
    assert!(verdict.why().contains("no scored record"), "{verdict:?}");

    let runner = Runner::new(&db, &world).unwrap();
    let job = s.job.clone().unwrap();
    let shown = runner.shown(&job, raised()).unwrap();
    let plan = runner.plan(&job).unwrap();
    let setups: Vec<_> = plan.setups().cloned().collect();
    let templates: Vec<&str> = setups.iter().map(|k| k.template.as_str()).collect();
    assert_eq!(templates, [REPLY, TEAM_REPLY]);

    // Maya's question has earned a pick. The team's has to as well.
    let record = |scored, beats_baselines| Record {
        setup: "set-up".into(),
        scored,
        compared: scored,
        beats_baselines,
    };
    let with = |team| {
        let least = Record::least([record(40, true), team]);
        gate::verdict(&shown, &least, None)
    };
    let none = with(record(0, false));
    assert!(matches!(none, Verdict::HeldBack { .. }), "{none:?}");
    for short in [record(29, true), record(30, false)] {
        let v = with(short);
        assert!(matches!(v, Verdict::NoPick { .. }), "{v:?}");
    }
    let earned = with(record(30, true));
    assert_eq!(earned.pick().map(|c| c.as_str()), Some(MAYA), "{earned:?}");
}

/// The same rule through the pass and the card: Maya's question has a scored forecast,
/// the team's has none.
#[test]
fn a_scored_record_about_people_alone_does_not_open_the_gate_for_a_mixed_ask() {
    let db = fresh("team-gate-ledger");
    let world = world_with(&["design"]);
    asked_before(&db, "design", &[false, false]);
    let advisor = advisor(&db, &world, runs());
    let first = described(&advisor, &["maya", "tomas"]);
    advisor.take(&first.id, MAYA, later(1)).unwrap();
    let now = later(24 * 4);
    read_to(&db, now, now);
    settle(&db, &world, now);

    let who = |names: [&str; 2]| {
        let who = names.map(id);
        let s = advisor.describe_candidates(WORDS, &who, now).unwrap();
        advisor.simulate(now).unwrap();
        advisor.pass(now).unwrap();
        let card = advisor.card(&s.id, now).unwrap();
        advisor.dismiss(&s.id, now).unwrap();
        (card.record.unwrap().scored, card.situation.verdict.unwrap())
    };
    let (scored, verdict) = who(["maya", "tomas"]);
    assert_eq!(scored, 1, "{verdict:?}");
    assert!(!verdict.why().contains("no scored record"), "{verdict:?}");
    for names in [["maya", "design"], ["design", "maya"]] {
        let (scored, verdict) = who(names);
        assert_eq!(scored, 0, "{verdict:?}");
        assert!(verdict.why().contains("no scored record"), "{verdict:?}");
    }
}

// ---------------------------------------------------------------------------
// 8. A described situation about a team, with no candidates, offers the same choices and
//    shows the same shares as before. The figures are those of ff8d612, the commit before
//    this one, except the one #267 works out from the stated chance.

#[test]
fn a_described_team_situation_offers_the_same_choices_and_shares_as_before() {
    let db = fresh("team-described");
    let world = world();
    let advisor = Advisor::new(&db, &world, templates()).unwrap();
    let s = advisor
        .describe(
            "Cut the storage scope for March?",
            Some(&id("storage")),
            raised(),
        )
        .unwrap();
    advisor.simulate(raised()).unwrap();
    advisor.pass(raised()).unwrap();
    let card = advisor.card(&s.id, raised()).unwrap();
    assert_eq!(card.situation.deadline, raised().plus(Span(14 * 86_400)));
    let shares: Vec<_> = card
        .choices
        .iter()
        .map(|c| {
            let lead = c.lead.as_ref().unwrap();
            (c.choice.as_str(), lead.raw, lead.low, lead.high)
        })
        .collect();
    let none = 0.06099325767038976;
    assert_eq!(
        shares,
        [
            ("people/team_ask_them", 0.0, 0.0, none),
            ("people/team_do_nothing", 0.0, 0.0, none),
            // #267: one assumed chance decides the team, so its figure is worked out from
            // it, not 19 of 40 runs; the range is where a share of 40 runs falls.
            ("people/team_propose", 0.5, 0.4, 0.6),
        ]
    );
    for c in &card.choices {
        let questions: Vec<&String> = c.questions.keys().collect();
        assert_eq!(questions, ["people/team_decision-v1"], "{c:?}");
    }
}

// ---------------------------------------------------------------------------
// 3 and 6. Asks to a team and its replies, read off messages.

/// A Monday morning, two weeks after the fixtures' fortnight.
fn start() -> Time {
    t("2026-03-30T09:00:00Z")
}

fn empty(name: &str) -> Db {
    Db::create(&scratch(name)).expect("a new data folder")
}

/// A message as a reader stores it, read for the account `YOU`. `more` adds fields, such
/// as a channel, or replaces them.
struct Post<'a> {
    id: &'a str,
    at: Time,
    from: &'a str,
    to: &'a [&'a str],
    thread: &'a str,
    more: &'a [(&'a str, &'a str)],
}

fn post(db: &Db, p: Post<'_>) -> Event {
    let seen = json!([{"source": "mail", "account_id": YOU, "native_id": p.id}]);
    let mut fields = vec![
        ("sender_id", Value::Text(p.from.into())),
        (
            "recipients",
            Value::Text(json!({"to": p.to, "cc": []}).to_string()),
        ),
        ("thread_id", Value::Text(p.thread.into())),
        ("body_text", Value::Text("The shelf plan.".into())),
        ("is_from_self", Value::Bool(p.from == YOU)),
        ("seen_via", Value::Text(seen.to_string())),
    ];
    for (k, v) in p.more {
        if *k == "automated_by" {
            fields.push(("automated", Value::Bool(true)));
        }
        fields.push((*k, Value::Text((*v).into())));
    }
    record(db, p.id, "message", p.at, &[], &fields)
}

/// The events of `kind` the app read off the records: the record each cites, and whom it
/// is about.
fn read_off(db: &Db, kind: &str) -> Vec<(String, Vec<String>)> {
    let (events, _) = triggers::observed(db, Time(i64::MAX / 4)).unwrap();
    let mut out: Vec<_> = events
        .iter()
        .filter(|e| e.kind.as_str() == kind)
        .map(|e| {
            let cites = e.fields.get("record").and_then(Value::as_text).unwrap();
            let who = e.entities.iter().map(|x| x.to_string()).collect();
            (cites.to_owned(), who)
        })
        .collect();
    out.sort();
    out
}

fn of(record: &str, who: &str) -> Vec<(String, Vec<String>)> {
    vec![(record.to_owned(), vec![who.to_owned()])]
}

fn none() -> Vec<(String, Vec<String>)> {
    Vec::new()
}

const IN_CHANNEL: &[(&str, &str)] = &[("channel_id", CHANNEL)];

#[test]
fn a_post_in_the_teams_channel_asks_the_team_and_not_the_member_it_mentions() {
    let db = empty("team-channel");
    let world = world_with(&[]);
    let a = advisor(&db, &world, runs());
    let p = |id, hours: i64, from, thread| Post {
        id,
        at: start().plus(Span(hours * 3_600)),
        from,
        to: &[],
        thread,
        more: IN_CHANNEL,
    };
    post(
        &db,
        Post {
            to: &[MAYA_MAIL],
            ..p("ask", 0, YOU, "plan")
        },
    );
    // Maya speaks in the channel, but not in the ask's thread. Then your own follow-up
    // there. Then Noor, whom you do not model, inside the thread; then Maya after her.
    post(&db, p("lunch", 1, MAYA_MAIL, "lunch"));
    post(&db, p("answer", 3, NOOR, "plan"));
    post(&db, p("second", 4, MAYA_MAIL, "plan"));
    let now = start().plus(Span(3 * 86_400));
    read_to(&db, now, now);
    a.pass(now).unwrap();
    assert_eq!(read_off(&db, ASKED), of("ask", "storage"));
    assert_eq!(
        read_off(&db, REPLIED),
        of("answer", "storage"),
        "the first in its thread"
    );
    for kind in ["people/message", "people/replied"] {
        assert_eq!(read_off(&db, kind), none(), "{kind}");
    }
    // Reading again adds nothing and takes nothing back.
    a.pass(now.plus(HOUR)).unwrap();
    assert_eq!(read_off(&db, ASKED), of("ask", "storage"));
    assert_eq!(read_off(&db, REPLIED), of("answer", "storage"));

    let s = a
        .describe_candidates(WORDS, &[id("storage"), id("maya")], now.plus(HOUR))
        .unwrap();
    assert_eq!(own(&s, STORAGE), (1, 1));
    assert_eq!(own(&s, MAYA), (0, 0), "Maya was never asked");
}

#[test]
fn a_members_direct_reply_to_you_does_not_count_for_the_team_nor_her_post_for_her() {
    // With threads, and as a hand-off that names none.
    for (name, plan, direct) in [("threads", "plan", "direct"), ("no-threads", "", "")] {
        let db = empty(&format!("team-direct-{name}"));
        let world = world_with(&[]);
        let a = advisor(&db, &world, runs());
        let p = |id, hours: i64, from, to, thread, more| Post {
            id,
            at: start().plus(Span(hours * 3_600)),
            from,
            to,
            thread,
            more,
        };
        post(&db, p("ask-team", 0, YOU, &[], plan, IN_CHANNEL));
        post(&db, p("to-you", 2, MAYA_MAIL, &[YOU], direct, &[]));
        let now = start().plus(Span(3 * 86_400));
        read_to(&db, now, now);
        a.pass(now).unwrap();
        assert_eq!(read_off(&db, ASKED), of("ask-team", "storage"), "{name}");
        assert_eq!(read_off(&db, REPLIED), none(), "{name}: she wrote to you");

        // The other way round: an ask to Maya is not answered by her post to the team.
        post(&db, p("ask-maya", 73, YOU, &[MAYA_MAIL], direct, &[]));
        post(&db, p("in-channel", 74, MAYA_MAIL, &[], plan, IN_CHANNEL));
        let now = now.plus(Span(3 * 86_400));
        read_to(&db, now, now);
        a.pass(now).unwrap();
        assert_eq!(
            read_off(&db, "people/message"),
            of("ask-maya", "maya"),
            "{name}"
        );
        assert_eq!(read_off(&db, "people/replied"), none(), "{name}");
        assert_eq!(read_off(&db, REPLIED), of("in-channel", "storage"));
    }
}

#[test]
fn a_message_to_the_list_address_asks_the_team_and_a_person_answering_on_it_replies() {
    let db = empty("team-list");
    let world = world_with(&[]);
    let a = advisor(&db, &world, runs());
    let p = |id, hours: i64, from, to, more| Post {
        id,
        at: start().plus(Span(hours * 3_600)),
        from,
        to,
        thread: "plan",
        more,
    };
    post(
        &db,
        p("ask", 0, YOU, &["Storage-Team@example.invalid"], &[]),
    );
    // The team's name is no address.
    post(&db, p("named", 0, YOU, &["storage"], &[]));
    // Machines answer first: a vacation note, and a desk whose address takes no reply,
    // through the list. A list puts its own header on each message, so a person's has it
    // too.
    let away = [("automated_by", "Auto-Submitted: auto-replied")];
    let listed = [("automated_by", "List-Id")];
    post(&db, p("away", 1, MAYA_MAIL, &[YOU], &away));
    post(&db, p("desk", 2, "noreply@desk.invalid", &[LIST], &listed));
    // An older list says only how to leave it (issue #330).
    let leave = [("automated_by", "List-Unsubscribe")];
    post(&db, p("answer", 3, NOOR, &[LIST], &leave));
    // Maya owes you a reply too. A message marked automatic is none of hers (#234), even
    // where only the list marked it.
    post(&db, p("ask-maya", 0, YOU, &[MAYA_MAIL], &[]));
    post(&db, p("listed", 4, MAYA_MAIL, &[LIST], &listed));
    let now = start().plus(Span(3 * 86_400));
    read_to(&db, now, now);
    a.pass(now).unwrap();
    assert_eq!(read_off(&db, ASKED), of("ask", "storage"));
    assert_eq!(read_off(&db, REPLIED), of("answer", "storage"));
    assert_eq!(read_off(&db, "people/message"), of("ask-maya", "maya"));
    assert_eq!(read_off(&db, "people/replied"), none());

    // Until you say that sender is a machine. Then Maya's is the first.
    ingest::Senders::open(&db)
        .unwrap()
        .overrule(NOOR, Some(true), now)
        .unwrap();
    a.pass(now.plus(HOUR)).unwrap();
    assert_eq!(read_off(&db, REPLIED), of("listed", "storage"));
}

#[test]
fn deleting_either_message_takes_its_event_back() {
    let world = world_with(&[]);
    for (gone, asked, replied) in [
        ("answer", of("ask", "storage"), of("second", "storage")),
        ("ask", none(), none()),
    ] {
        let db = empty(&format!("team-deleted-{gone}"));
        let a = advisor(&db, &world, runs());
        let mut posts = Vec::new();
        for (i, (id, from)) in [("ask", YOU), ("answer", NOOR), ("second", MAYA_MAIL)]
            .into_iter()
            .enumerate()
        {
            posts.push(post(
                &db,
                Post {
                    id,
                    at: start().plus(Span(i as i64 * 3_600)),
                    from,
                    to: &[],
                    thread: "plan",
                    more: IN_CHANNEL,
                },
            ));
        }
        let now = start().plus(Span(86_400));
        read_to(&db, now, now);
        a.pass(now).unwrap();
        assert_eq!(read_off(&db, ASKED), of("ask", "storage"));
        assert_eq!(read_off(&db, REPLIED), of("answer", "storage"));

        let was = posts.into_iter().find(|e| e.id.as_str() == gone).unwrap();
        let tombstone = Event {
            id: EventId::new(format!("{gone}-deleted")),
            supersedes: Some(was.id.clone()),
            deleted: true,
            recorded_at: now,
            ..was
        };
        db.append(LogId::Observed, now, &[Row::Event(tombstone)], None)
            .unwrap();
        a.pass(now.plus(HOUR)).unwrap();
        assert_eq!(read_off(&db, ASKED), asked, "{gone} deleted");
        assert_eq!(read_off(&db, REPLIED), replied, "{gone} deleted");
    }
}

/// An advisor that cannot say which records name a team leaves what was read alone.
#[test]
fn a_pass_that_cannot_tell_a_teams_channel_takes_no_team_event_back() {
    let db = empty("team-no-identifiers");
    let world = world_with(&[]);
    for (i, (id, from)) in [("ask", YOU), ("answer", NOOR)].into_iter().enumerate() {
        post(
            &db,
            Post {
                id,
                at: start().plus(Span(i as i64 * 3_600)),
                from,
                to: &[],
                thread: "plan",
                more: IN_CHANNEL,
            },
        );
    }
    let now = start().plus(Span(86_400));
    read_to(&db, now, now);
    advisor(&db, &world, runs()).pass(now).unwrap();
    Advisor::new(&db, &world, templates())
        .unwrap()
        .pass(now.plus(HOUR))
        .unwrap();
    assert_eq!(read_off(&db, ASKED), of("ask", "storage"));
    assert_eq!(read_off(&db, REPLIED), of("answer", "storage"));
}

/// Its channel taken off the team's card and put back: the ask and its reply go and come
/// back, and the reply still answers that ask.
#[test]
fn an_ask_read_again_after_it_was_taken_back_is_still_answered() {
    let db = empty("team-again");
    let world = world_with(&[]);
    for (i, (id, from)) in [("ask", YOU), ("answer", NOOR)].into_iter().enumerate() {
        post(
            &db,
            Post {
                id,
                at: start().plus(Span(i as i64 * 3_600)),
                from,
                to: &[],
                thread: "plan",
                more: IN_CHANNEL,
            },
        );
    }
    let now = start().plus(Span(4 * 86_400));
    read_to(&db, now, now);
    let a = advisor(&db, &world, runs());
    a.pass(now).unwrap();
    Advisor::new(&db, &world, templates())
        .unwrap()
        .with_identifiers(|_| Vec::new())
        .pass(now.plus(Span(60)))
        .unwrap();
    assert_eq!(read_off(&db, ASKED), none());
    assert_eq!(read_off(&db, REPLIED), none());

    a.pass(now.plus(Span(120))).unwrap();
    assert_eq!(read_off(&db, ASKED), of("ask", "storage"));
    assert_eq!(read_off(&db, REPLIED), of("answer", "storage"));
    let who = [id("storage"), id("maya")];
    let s = a
        .describe_candidates(WORDS, &who, now.plus(Span(180)))
        .unwrap();
    let team = s.choices.iter().find_map(|c| {
        c.candidate
            .as_ref()
            .filter(|_| c.choice.as_str().ends_with("@storage"))
    });
    let team = team.unwrap_or_else(|| panic!("{:?}", s.choices));
    assert_eq!((team.asks, team.replied), (1, 1));
}

/// The recorded pages of an invented channel, replayed in order.
struct Recorded(RefCell<Vec<(String, serde_json::Value)>>);

impl sources::live::Transport for Recorded {
    fn send(&self, r: sources::live::Request) -> Result<sources::live::Response, String> {
        let (part, body) = self.0.borrow_mut().remove(0);
        assert!(r.url.contains(&part), "expected {part} in {}", r.url);
        Ok(sources::live::Response {
            status: 200,
            bytes: body.to_string().into_bytes(),
            ..Default::default()
        })
    }
}

#[test]
fn a_replayed_channel_gives_the_team_one_ask_answered_and_one_not() {
    use sources::live::{Config, Kind, Reader};
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures/chat/slack-storage.json");
    let tape: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let pages = tape["pages"].as_array().unwrap().iter();
    let tape = Recorded(RefCell::new(
        pages
            .map(|p| (p[0].as_str().unwrap().to_owned(), p[1].clone()))
            .collect(),
    ));
    let config = Config {
        kind: Kind::Slack,
        account: "U0SAM".into(),
        container: CHANNEL.into(),
        token: "invented".into(),
        ..Default::default()
    };
    let from = Cursor {
        source: SourceId::new("chat"),
        position: String::new(),
        watermark: Time::EARLIEST,
    };
    let noon = t("2026-03-02T12:00:00Z");
    let mut events = Reader::new(config, &tape, noon).read(&from).unwrap().events;
    events.sort_by_key(|e| e.at);
    for e in &mut events {
        e.recorded_at = noon;
    }
    let rows: Vec<Row> = events.iter().cloned().map(Row::Event).collect();

    let db = empty("team-replayed");
    db.append(LogId::Observed, noon, &rows, None).unwrap();
    let mut world = world_with(&[]);
    let maya = world.entities.get_mut(&id("maya")).unwrap();
    maya.keys.insert("slack".into(), "U0MAYA".into());
    let a = advisor(&db, &world, runs());
    let now = noon.plus(Span(3 * 86_400));
    read_to(&db, now, now);
    a.pass(now).unwrap();

    let said = |text: &str| {
        let e = events.iter().find(|e| {
            let body = e.fields.get("body_text").and_then(Value::as_text);
            body.is_some_and(|b| b.contains(text))
        });
        (e.unwrap().id.to_string(), vec!["storage".to_owned()])
    };
    let mut asks = vec![said("shelf plan"), said("east store")];
    asks.sort();
    assert_eq!(read_off(&db, ASKED), asks);
    assert_eq!(
        read_off(&db, REPLIED),
        [said("third shelf")],
        "the bot spoke first in the thread"
    );
    assert_eq!(read_off(&db, "people/message"), none());
    let s = a
        .describe_candidates(WORDS, &[id("maya"), id("storage")], now)
        .unwrap();
    assert_eq!(own(&s, STORAGE), (2, 1));
    assert_eq!(own(&s, MAYA), (0, 0));
}
