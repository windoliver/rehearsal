//! Triggers (package 4.2, Builds 1 and 2; design §02 "Proactive by default", §03
//! "Trigger", §08 "Trigger"): a pack's statement of what counts as an open decision, read
//! on every sync, and the state each trigger is in.
//!
//! A trigger template is data in a pack's `triggers/` folder. It names the event that
//! starts its clock (`after`), a window (`within`), the closed predicate that keeps it
//! from firing (`fires_unless`), what it raises, and the questions and choices it opens.
//! It fires for an entity of its kind once the window after the starting event has
//! passed and the predicate, read over that window, says "no". Triggers that raise a
//! check-in belong to package 4.6 and are not fired here.
//!
//! Two optional fields are the advisor's own: `weights`, the default weight of each
//! outcome in the ranking (keyed `template/outcome`; unset, the lead outcome alone at 1),
//! and `decide_within`, how long after it fires the decision is due (unset, the longest
//! horizon of the questions it opens). A decision you describe about its kind is due after
//! it too, unless your words name a day.
//!
//! A trigger's state follows its record: 3 dismissals in the last 10 situations rank it
//! down; 5 in 10, or nudge scores worse than chance over the last 20, switch it off with
//! a note. It comes back when you switch it on, or for one trial after 60 days. A trigger
//! is never deleted: its state is kept when its template goes.

use std::collections::BTreeMap;
use std::fs;

use kernel::api::{Cut, LogId, Observer, Row, Rows, Store, StoreError};
use kernel::engine::{World, history};
use kernel::nouns::{
    ChoiceTemplateId, EntityId, Event, EventId, EventType, KindId, QuestionTemplateId, SourceId,
    Span, Time, Value,
};
use kernel::questions::{AnswerShape, Controller, Log, Predicate, Question, Reading};
use kernel::schema::Pack;
use scoring::own::Marks;
use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::params;

/// The trigger of a situation you described in your own words. It has no template, is
/// always on, and is never ranked down: you asked.
pub const DESCRIBED: &str = "advisor/described";

/// Dismissals in the last [`LAST`] situations that rank a trigger down...
pub const RANK_DOWN_AT: usize = 3;
/// ...and that switch it off.
pub const OFF_AT: usize = 5;
/// The situations the dismissal counts are over.
pub const LAST: usize = 10;
/// Scored nudges the "worse than chance" test is over.
pub const NUDGES: usize = 20;
/// A Brier score of even odds: a trigger whose nudges score worse is no better than a
/// coin.
pub const CHANCE: f64 = 0.25;
/// How long a trigger stays off before one trial.
pub const TRIAL_AFTER: Span = Span(60 * 86_400);

/// What a trigger raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Raises {
    Situation,
    /// A check-in question: package 4.6's.
    CheckIn,
}

/// The questions and choices a trigger opens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opens {
    pub questions: Vec<QuestionTemplateId>,
    pub choices: Vec<ChoiceTemplateId>,
}

/// A trigger template as a pack declares it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub trigger: String,
    /// The kind of entity it watches.
    pub about: KindId,
    /// What it watches, in words: the title of what it raises. It stays up as long as the
    /// decision is open, so it starts with a capital and states no age.
    pub text: String,
    /// The event that starts its clock.
    pub after: EventType,
    /// How long after that event it looks.
    pub within: Span,
    /// The closed predicate that keeps it from firing, read over the window.
    pub fires_unless: Predicate,
    pub raises: Raises,
    pub opens: Opens,
    /// The weight of each outcome in the ranking, keyed `template/outcome`.
    #[serde(default)]
    pub weights: BTreeMap<String, f64>,
    /// How long after it fires the decision is due.
    #[serde(default)]
    pub decide_within: Option<Span>,
}

/// The trigger templates of these packs, and why any did not load. A file that does not
/// read, or names a kind, question or choice its pack does not hold, is left out with
/// the reason.
pub fn load(packs: &[Pack]) -> (Vec<Template>, Vec<String>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for pack in packs {
        let dir = pack.dir.join("triggers");
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
            .collect();
        files.sort();
        for path in files {
            let name = format!(
                "{}/triggers/{}",
                pack.manifest.pack,
                path.file_name().unwrap_or_default().to_string_lossy()
            );
            let parsed = fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    serde_saphyr::from_str::<Template>(&text).map_err(|e| e.to_string())
                });
            match parsed {
                Ok(t) => match check(&t, pack) {
                    Ok(()) => found.push(t),
                    Err(why) => problems.push(format!("{name}: {why}")),
                },
                Err(why) => problems.push(format!("{name}: {why}")),
            }
        }
    }
    found.sort_by(|a, b| a.trigger.cmp(&b.trigger));
    found.dedup_by(|a, b| a.trigger == b.trigger);
    (found, problems)
}

fn check(t: &Template, pack: &Pack) -> Result<(), String> {
    let schema = &pack.full;
    if !schema.kinds.contains_key(&t.about) {
        return Err(format!("{} is not a kind", t.about));
    }
    if t.within.0 <= 0 {
        return Err("its window is empty".into());
    }
    for c in &t.opens.choices {
        match schema.choices.get(c) {
            Some(ct) if ct.for_kind == t.about => {}
            _ => return Err(format!("{c} is not a choice for {}", t.about)),
        }
    }
    for q in &t.opens.questions {
        match schema.questions.get(q) {
            Some(qt) if qt.about == t.about => {}
            _ => return Err(format!("{q} is not a question about {}", t.about)),
        }
    }
    Ok(())
}

/// One firing: the trigger, the entity it fired for, and the event that started its
/// clock.
#[derive(Clone, Debug, PartialEq)]
pub struct Fired {
    pub trigger: String,
    pub subject: EntityId,
    pub raised_by: Event,
    /// When the window closed.
    pub at: Time,
}

/// The observed log as of `now`, each item at its latest version, and how far every
/// source has been read.
pub fn observed(
    store: &dyn Store,
    now: Time,
) -> Result<(Vec<Event>, Time), kernel::api::StoreError> {
    let (events, marks) = observed_with_marks(store, now)?;
    let read_to = marks.values().min().copied().unwrap_or(Time::EARLIEST);
    Ok((events, read_to))
}

/// The same, with how far each source has been read.
pub fn observed_with_marks(
    store: &dyn Store,
    now: Time,
) -> Result<(Vec<Event>, Marks), kernel::api::StoreError> {
    let Rows { rows, watermarks } = store.read(LogId::Observed, &Cut { recorded_at: now })?;
    let events = rows.iter().filter_map(|r| match r {
        Row::Event(e) => Some(e),
        _ => None,
    });
    Ok((history(events, now.plus(Span(1)), now), watermarks))
}

/// How far each source has been read, now.
pub fn marks(db: &Db) -> Result<Marks, StoreError> {
    db.read_sql(|c| {
        c.prepare("SELECT source, watermark FROM watermarks")?
            .query_map([], |r| {
                Ok((SourceId::new(r.get::<_, String>(0)?), Time(r.get(1)?)))
            })?
            .collect()
    })
}

/// Whether the log got this row after `now`. Passes overlap, and one of that time cannot
/// see the row: that it is not there says nothing.
pub(crate) fn came_after(db: &Db, id: &EventId, now: Time) -> Result<bool, StoreError> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT EXISTS (SELECT 1 FROM observed WHERE id = ?1 AND recorded_at > ?2)",
            params![id.as_str(), now.0],
            |r| r.get(0),
        )
    })
}

/// What the predicate says over `(from, to]` for `subject`, read at `now`.
pub fn read(
    predicate: &Predicate,
    subject: &EntityId,
    from: Time,
    to: Time,
    events: &[Event],
    read_to: Time,
    now: Time,
) -> Reading {
    let q = Question {
        template: QuestionTemplateId::new("advisor/fires_unless"),
        subject: subject.clone(),
        opened: from,
        due: to,
        answer: AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        settle: Some(predicate.clone()),
        observer: None,
        void_if: Vec::new(),
        controlled_by: Controller::Both,
        grace: Span(i64::MAX / 4),
        carriers: Vec::new(),
        stimulus: None,
        conversation: Vec::new(),
    };
    let Some(observer) = q.predicate_observer() else {
        return Reading::NotYet;
    };
    observer.read(&Log {
        events: events.to_vec(),
        read_to,
        now,
    })
}

/// Whether a reading says the loop is still open: "no", or a count of 0.
pub fn open(reading: &Reading) -> Option<bool> {
    match reading {
        Reading::Value { value, .. } => Some(match value {
            Value::Text(t) => t == "no",
            Value::Number(n) => *n == 0.0,
            Value::Bool(b) => !b,
            _ => false,
        }),
        Reading::NotYet => None,
        Reading::Void(_) => Some(false),
    }
}

/// Every firing of `t` in the observed log as of `now`: each event of its starting type
/// that names an entity of its kind, whose window has closed with the predicate saying
/// "no". Oldest first.
pub fn fire(t: &Template, world: &World, events: &[Event], read_to: Time, now: Time) -> Vec<Fired> {
    if t.raises != Raises::Situation {
        return Vec::new();
    }
    let mut out = Vec::new();
    for e in events
        .iter()
        .filter(|e| e.kind == t.after && !e.deleted && !e.erased)
    {
        let closes = e.at.plus(t.within);
        if closes > now {
            continue;
        }
        for subject in &e.entities {
            let Some(entity) = world.entities.get(subject) else {
                continue;
            };
            if entity.kind != t.about {
                continue;
            }
            let reading = read(&t.fires_unless, subject, e.at, closes, events, read_to, now);
            if open(&reading) == Some(true) {
                out.push(Fired {
                    trigger: t.trigger.clone(),
                    subject: subject.clone(),
                    raised_by: e.clone(),
                    at: closes,
                });
            }
        }
    }
    out.sort_by(|a, b| (a.raised_by.at, &a.raised_by.id).cmp(&(b.raised_by.at, &b.raised_by.id)));
    out
}

// ---------------------------------------------------------------------------
// Trigger states

/// Where a trigger stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Active,
    /// Shown after the others.
    RankedDown,
    /// Raises nothing until you switch it on, or its trial.
    Off,
    /// Back after 60 days off, for one situation.
    Trial,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Active => "active",
            Mode::RankedDown => "ranked_down",
            Mode::Off => "off",
            Mode::Trial => "trial",
        }
    }

    pub fn parse(text: &str) -> Option<Mode> {
        [Mode::Active, Mode::RankedDown, Mode::Off, Mode::Trial]
            .into_iter()
            .find(|m| m.name() == text)
    }
}

/// One situation of a trigger, as its state reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub raised_at: Time,
    /// You dismissed it, whatever came after.
    pub dismissed: bool,
    /// It has ended.
    pub ended: bool,
    /// Its nudge's Brier score, once scored.
    pub nudge: Option<f64>,
}

/// A trigger's state as stored: its mode, since when, the note, and the time its counts
/// start from (a switch-on or a trial starts them again).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub mode: Mode,
    pub since: Time,
    pub note: Option<String>,
    pub counts_from: Time,
}

/// A trigger's state, with the counts it was decided on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct State {
    pub trigger: String,
    pub mode: Mode,
    pub since: Time,
    pub note: Option<String>,
    /// Situations it has raised, ever.
    pub firings: usize,
    /// Dismissals among its last 10 situations since its counts started, and how many
    /// that is out of.
    pub dismissed: usize,
    pub of: usize,
    /// The mean Brier score of its last 20 scored nudges, and how many were scored.
    pub nudge_score: Option<f64>,
    pub nudges: usize,
    /// It has no template now. Kept, never deleted.
    pub no_template: bool,
}

impl State {
    /// It may raise a situation now.
    pub fn fires(&self, raised_since_trial: bool) -> bool {
        match self.mode {
            Mode::Active | Mode::RankedDown => true,
            Mode::Trial => !raised_since_trial,
            Mode::Off => false,
        }
    }
}

/// The next state of a trigger, from its stored state, its situations (oldest first),
/// the time you last switched it on, and now.
pub fn next(
    trigger: &str,
    stored: Option<&Stored>,
    past: &[Past],
    switched_on: Option<Time>,
    now: Time,
) -> Stored {
    let mut s = stored.cloned().unwrap_or(Stored {
        mode: Mode::Active,
        since: past.first().map_or(now, |p| p.raised_at),
        note: None,
        counts_from: Time::EARLIEST,
    });
    if trigger == DESCRIBED {
        return s;
    }
    match s.mode {
        Mode::Off => {
            if switched_on.is_some_and(|t| t > s.since) {
                let at = switched_on.unwrap_or(now);
                return Stored {
                    mode: Mode::Active,
                    since: at,
                    note: Some("switched on by you".into()),
                    counts_from: at,
                };
            }
            if now >= s.since.plus(TRIAL_AFTER) {
                return Stored {
                    mode: Mode::Trial,
                    since: now,
                    note: Some("back for one trial after 60 days off".into()),
                    counts_from: now,
                };
            }
            s
        }
        Mode::Trial => {
            let Some(trial) = past.iter().find(|p| p.raised_at >= s.counts_from) else {
                return s;
            };
            if !trial.ended {
                return s;
            }
            if trial.dismissed {
                Stored {
                    mode: Mode::Off,
                    since: now,
                    note: Some("dismissed again on its trial, switched off".into()),
                    counts_from: s.counts_from,
                }
            } else {
                Stored {
                    mode: Mode::Active,
                    since: now,
                    note: Some("its trial was acted on: active again".into()),
                    counts_from: s.counts_from,
                }
            }
        }
        Mode::Active | Mode::RankedDown => {
            let (dismissed, _) = dismissals(past, s.counts_from);
            let (score, nudges) = nudge_score(past, s.counts_from);
            let worse = nudges >= NUDGES && score.is_some_and(|b| b > CHANCE);
            if dismissed >= OFF_AT || worse {
                let note = if dismissed >= OFF_AT {
                    format!("dismissed {dismissed} of the last {LAST}: switched off, kept")
                } else {
                    format!(
                        "its nudges scored worse than chance over the last {NUDGES} \
                         (Brier {:.2} against {CHANCE:.2}): switched off, kept",
                        score.unwrap_or_default()
                    )
                };
                return Stored {
                    mode: Mode::Off,
                    since: now,
                    note: Some(note),
                    counts_from: s.counts_from,
                };
            }
            let mode = if dismissed >= RANK_DOWN_AT {
                Mode::RankedDown
            } else {
                Mode::Active
            };
            if mode != s.mode {
                s.since = now;
                s.note = (mode == Mode::RankedDown).then(|| {
                    format!("dismissed {dismissed} of the last {LAST}: shown after the others")
                });
                s.mode = mode;
            }
            s
        }
    }
}

/// The app's note that you dismissed the record that started a trigger's clock before
/// the trigger raised anything from it, such as an ask that was not one (issue #127). It
/// names the event type it was (`after`) and the event (`event`).
pub const START_DISMISSED: &str = "advisor/start_dismissed";

/// The starting events of `t` you dismissed before it raised anything, as entries of its
/// record: each a dismissal, at the time you dismissed it.
pub fn dismissed_starts(t: &Template, events: &[Event]) -> Vec<Past> {
    events
        .iter()
        .filter(|e| {
            e.kind.as_str() == START_DISMISSED
                && e.fields.get("after").and_then(Value::as_text) == Some(t.after.as_str())
        })
        .map(|e| Past {
            raised_at: e.at,
            dismissed: true,
            ended: true,
            nudge: None,
        })
        .collect()
}

/// Dismissals among the last 10 situations raised since `from`, and how many there are.
pub fn dismissals(past: &[Past], from: Time) -> (usize, usize) {
    let counted: Vec<&Past> = past.iter().filter(|p| p.raised_at >= from).collect();
    let last = &counted[counted.len().saturating_sub(LAST)..];
    (last.iter().filter(|p| p.dismissed).count(), last.len())
}

/// The mean Brier score of the last 20 scored nudges since `from`, and how many there
/// are.
pub fn nudge_score(past: &[Past], from: Time) -> (Option<f64>, usize) {
    let scored: Vec<f64> = past
        .iter()
        .filter(|p| p.raised_at >= from)
        .filter_map(|p| p.nudge)
        .collect();
    let last = &scored[scored.len().saturating_sub(NUDGES)..];
    if last.is_empty() {
        return (None, 0);
    }
    (
        Some(last.iter().sum::<f64>() / last.len() as f64),
        last.len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(n: usize, dismissed: &[usize]) -> Vec<Past> {
        (0..n)
            .map(|i| Past {
                raised_at: Time(1_000 + i as i64),
                dismissed: dismissed.contains(&i),
                ended: true,
                nudge: None,
            })
            .collect()
    }

    #[test]
    fn three_dismissals_in_ten_rank_down_and_five_switch_off_with_a_note() {
        let now = Time(10_000);
        let s = next("t", None, &past(10, &[1, 4]), None, now);
        assert_eq!(s.mode, Mode::Active);
        let s = next("t", Some(&s), &past(10, &[1, 4, 9]), None, now);
        assert_eq!(s.mode, Mode::RankedDown);
        let s = next("t", Some(&s), &past(10, &[1, 4, 6, 8, 9]), None, now);
        assert_eq!(s.mode, Mode::Off);
        assert!(
            s.note
                .as_deref()
                .unwrap()
                .contains("dismissed 5 of the last 10")
        );
        // Only the last 10 count: three old dismissals and seven new situations.
        let s = next("t", None, &past(13, &[0, 1, 2]), None, now);
        assert_eq!(s.mode, Mode::Active);
    }

    #[test]
    fn nudges_worse_than_chance_over_twenty_switch_it_off_and_nineteen_do_not() {
        let now = Time(10_000);
        let bad = |n: usize| -> Vec<Past> {
            (0..n)
                .map(|i| Past {
                    raised_at: Time(i as i64),
                    dismissed: false,
                    ended: true,
                    nudge: Some(0.36),
                })
                .collect()
        };
        assert_eq!(next("t", None, &bad(19), None, now).mode, Mode::Active);
        let off = next("t", None, &bad(20), None, now);
        assert_eq!(off.mode, Mode::Off);
        assert!(off.note.unwrap().contains("worse than chance"));
    }

    #[test]
    fn off_comes_back_when_switched_on_or_for_one_trial_after_sixty_days() {
        let off = Stored {
            mode: Mode::Off,
            since: Time(0),
            note: Some("dismissed 5 of the last 10".into()),
            counts_from: Time::EARLIEST,
        };
        let history = past(10, &[0, 1, 2, 3, 4]);
        // Still off a day before the trial, and on when you switch it on.
        let day = 86_400;
        let s = next("t", Some(&off), &history, None, Time(59 * day));
        assert_eq!(s.mode, Mode::Off);
        let s = next("t", Some(&off), &history, Some(Time(day)), Time(2 * day));
        assert_eq!(s.mode, Mode::Active);
        assert_eq!(s.counts_from, Time(day), "its counts start again");
        // The old dismissals no longer count after it is switched on.
        let s = next("t", Some(&s), &history, Some(Time(day)), Time(3 * day));
        assert_eq!(s.mode, Mode::Active);
        // After 60 days off: one trial.
        let trial = next("t", Some(&off), &history, None, Time(60 * day));
        assert_eq!(trial.mode, Mode::Trial);
        let state = |mode| State {
            trigger: "t".into(),
            mode,
            since: Time(0),
            note: None,
            firings: 0,
            dismissed: 0,
            of: 0,
            nudge_score: None,
            nudges: 0,
            no_template: false,
        };
        assert!(state(Mode::Trial).fires(false));
        assert!(!state(Mode::Trial).fires(true));
        assert!(!state(Mode::Off).fires(false));
        // The trial dismissed: off again. Acted on: active.
        let mut tried = history.clone();
        tried.push(Past {
            raised_at: Time(61 * day),
            dismissed: true,
            ended: true,
            nudge: None,
        });
        assert_eq!(
            next("t", Some(&trial), &tried, None, Time(62 * day)).mode,
            Mode::Off
        );
        tried.last_mut().unwrap().dismissed = false;
        assert_eq!(
            next("t", Some(&trial), &tried, None, Time(62 * day)).mode,
            Mode::Active
        );
    }

    #[test]
    fn a_situation_you_described_is_never_ranked_down() {
        let s = next(
            DESCRIBED,
            None,
            &past(10, &[0, 1, 2, 3, 4, 5]),
            None,
            Time(5),
        );
        assert_eq!(s.mode, Mode::Active);
    }
}
