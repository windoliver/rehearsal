//! Shared by the scoring tests: real data folders, an invented world of three people,
//! messages shaped as the envelope of §10, a stub predictor that records what it was
//! shown, and the toy pack with its two forms. Every name, address and text here is
//! invented.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::api::{Behaviour, Cursor, Cut, LogId, Row, Settled, Store};
use kernel::engine::{Declared, Forms, Frame, Rng, View, World};
use kernel::ledger::Forecast;
use kernel::nouns::{
    Entity, EntityId, Event, EventId, EventType, Input, KindId, QuestionTemplateId, SourceId, Span,
    Time, Value,
};
use kernel::questions::{AnswerShape, Controller, Distribution, Question, QuestionTemplate};
use kernel::schema::{BehaviourDef, Grounding, KindDef, Pack, Schema, Target, load_pack};
use scoring::calendar::{CHAT, Calendars, EMAIL, Window, WorkingHours};
use scoring::observe::REPLY;
use scoring::{OpenRule, Opened, Predictor, Scoring, Seen};
use store::Db;

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

/// A time on Monday 2 March 2026, in UTC: `mon("10:00")`.
pub fn mon(hm: &str) -> Time {
    t(&format!("2026-03-02T{hm}:00Z"))
}

/// A time on Tuesday 3 March 2026, in UTC.
pub fn tue(hm: &str) -> Time {
    t(&format!("2026-03-03T{hm}:00Z"))
}

pub fn hours(n: i64) -> Span {
    Span(n * 3_600)
}

pub fn days(n: i64) -> Span {
    Span(n * 86_400)
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("scoring")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder made for one test, removed when dropped.
pub struct Folder {
    pub db: Db,
    root: PathBuf,
}

impl Folder {
    pub fn new(name: &str) -> Folder {
        let root = scratch(name);
        Folder {
            db: Db::create(&root).expect("a new data folder"),
            root,
        }
    }

    /// The same folder opened again, as after a restart.
    pub fn reopen(&self) -> Db {
        Db::open(&self.root).expect("the data folder opens again")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl std::ops::Deref for Folder {
    type Target = Db;
    fn deref(&self) -> &Db {
        &self.db
    }
}

// ---------------------------------------------------------------------------
// The world: you, and three people you write to.

pub const PERSON: &str = "test/person";
pub const CHAT_REPLY: &str = "test/reply_chat-v1";
pub const EMAIL_REPLY: &str = "test/reply_email-v1";
/// Due a set number of hours after it opens, on the clock.
pub const CLOCK_REPLY: &str = "test/reply_clock-v1";

pub const YOU: &str = "you";
pub const MAYA: &str = "maya";
pub const DAN: &str = "dan";
pub const PRIYA: &str = "priya";

pub fn address(who: &str) -> String {
    format!("{who}@example.org")
}

pub fn reply_template(id: &str, horizon: Span, grace: Span) -> QuestionTemplate {
    QuestionTemplate {
        question: QuestionTemplateId::new(id),
        about: KindId::new(PERSON),
        text: "does a reply come inside the window?".into(),
        answer: AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        horizon,
        settle: None,
        observer: Some(REPLY.into()),
        void_if: Vec::new(),
        controlled_by: Controller::Others,
        grace,
    }
}

pub fn person_kind() -> KindDef {
    KindDef {
        kind: KindId::new(PERSON),
        version: 1,
        about: "someone you write to".into(),
        keys: vec!["email".into()],
        attributes: BTreeMap::new(),
        events: BTreeMap::new(),
        relations: BTreeMap::new(),
    }
}

pub fn person(id: &str) -> Entity {
    Entity {
        id: EntityId::new(id),
        kind: KindId::new(PERSON),
        keys: BTreeMap::from([("email".to_owned(), address(id))]),
        stated: BTreeMap::new(),
    }
}

/// You and three people; a chat and an email reply template, and one due on the clock
/// after `clock` with a grace of `grace`.
pub fn people_world(clock: Span, grace: Span) -> World {
    let mut schema = Schema::default();
    schema.kinds.insert(KindId::new(PERSON), person_kind());
    for template in [
        reply_template(CHAT_REPLY, hours(4), days(7)),
        reply_template(EMAIL_REPLY, days(2), days(7)),
        reply_template(CLOCK_REPLY, clock, grace),
    ] {
        schema.questions.insert(template.question.clone(), template);
    }
    World {
        schema,
        entities: [YOU, MAYA, DAN, PRIYA]
            .iter()
            .map(|id| (EntityId::new(*id), person(id)))
            .collect(),
        relations: Vec::new(),
    }
}

pub fn world() -> World {
    people_world(hours(2), days(7))
}

pub fn rule(source: &str, opens: &str, window: Window) -> OpenRule {
    OpenRule {
        on: EventType::new("message"),
        when: BTreeMap::from([("is_from_self".to_owned(), Value::Bool(true))]),
        via: vec![source.to_owned()],
        opens: QuestionTemplateId::new(opens),
        window,
        plays: None,
    }
}

/// Chat opens the chat template, mail the email template, and `clock` the one on the
/// clock. Working hours are office hours in UTC, so the tests do not depend on the
/// machine they run on.
pub fn scoring(world: &World) -> Scoring<'_> {
    let mut s = Scoring::new(
        world,
        vec![
            rule("chat", CHAT_REPLY, CHAT),
            rule("mail", EMAIL_REPLY, EMAIL),
            rule("clock", CLOCK_REPLY, Window::Horizon),
        ],
        Calendars::only(WorkingHours::office(jiff::tz::TimeZone::UTC)),
    );
    s.you = Some(EntityId::new(YOU));
    s
}

// ---------------------------------------------------------------------------
// Records, shaped as the envelope of §10.

/// The one conversation every message here is in, unless a test puts it in another.
pub const THREAD: &str = "th-1";

pub fn seen_via(source: &str, id: &str) -> Value {
    Value::Text(
        serde_json::json!([{"source": source, "account_id": "acct-1", "native_id": id}])
            .to_string(),
    )
}

fn message(id: &str, at: Time, source: &str, from: &str, to: &[&str], from_self: bool) -> Event {
    let to: Vec<String> = to.iter().map(|w| address(w)).collect();
    let fields = BTreeMap::from([
        ("is_from_self".to_owned(), Value::Bool(from_self)),
        ("sender_id".to_owned(), Value::Text(address(from))),
        (
            "recipients".to_owned(),
            Value::Text(serde_json::json!({"to": to, "cc": []}).to_string()),
        ),
        ("seen_via".to_owned(), seen_via(source, id)),
        ("thread_id".to_owned(), Value::Text(THREAD.into())),
        (
            "body_text".to_owned(),
            Value::Text(format!("an invented note, {id}")),
        ),
    ]);
    Event {
        id: EventId::new(id),
        kind: EventType::new("message"),
        at,
        recorded_at: at,
        entities: Vec::new(),
        fields,
        content_key: Some(format!("key:{id}")),
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

/// A message you sent to `to` through `source`.
pub fn sent(id: &str, at: Time, source: &str, to: &str) -> Event {
    message(id, at, source, YOU, &[to], true)
}

/// One message you sent to everyone in `to` through `source`.
pub fn sent_to(id: &str, at: Time, source: &str, to: &[&str]) -> Event {
    message(id, at, source, YOU, to, true)
}

/// A message `from` sent you through `source`.
pub fn received(id: &str, at: Time, source: &str, from: &str) -> Event {
    message(id, at, source, from, &[YOU], false)
}

/// One record through the order of a sync: commit the forecasts it opens, store it with
/// its source's cursor read to `now`, settle what it answers.
pub fn deliver(
    db: &Db,
    scoring: &Scoring,
    predictor: &dyn Predictor,
    record: &Event,
    now: Time,
) -> (Vec<Opened>, Settled) {
    let opened = scoring
        .open(db, record, now, predictor)
        .expect("the hook opens");
    let mut e = record.clone();
    e.recorded_at = now;
    let source = scoring::observe::sources_of(record)
        .into_iter()
        .next()
        .expect("a record names its source");
    db.append(
        LogId::Observed,
        now,
        &[Row::Event(e)],
        Some(&cursor(&source, now)),
    )
    .expect("the record is stored");
    let settled = scoring.settle(db, now).expect("the hook settles");
    (opened, settled)
}

pub fn cursor(source: &str, watermark: Time) -> Cursor {
    Cursor {
        source: SourceId::new(source),
        position: watermark.to_string(),
        watermark,
    }
}

/// A source read to `watermark` at `now`, with nothing new in it.
pub fn read_to(db: &Db, source: &str, watermark: Time, now: Time) {
    db.append(LogId::Observed, now, &[], Some(&cursor(source, watermark)))
        .expect("the cursor is stored");
}

pub fn ledger_rows(db: &Db) -> Vec<Row> {
    db.read(
        LogId::Ledger,
        &Cut {
            recorded_at: Time::LATEST,
        },
    )
    .unwrap()
    .rows
}

pub fn forecasts(db: &Db) -> Vec<Forecast> {
    ledger_rows(db)
        .into_iter()
        .filter_map(|r| match r {
            Row::Forecast(f) => Some(f),
            _ => None,
        })
        .collect()
}

pub fn yes_no(yes: f64) -> Distribution {
    Distribution::Outcomes(BTreeMap::from([
        ("yes".into(), yes),
        ("no".into(), 1.0 - yes),
    ]))
}

pub fn p_yes(d: &Distribution) -> f64 {
    match d {
        Distribution::Outcomes(p) => p["yes"],
        Distribution::Quantiles { .. } | Distribution::Decimal { .. } => panic!("not a yes or no"),
    }
}

// ---------------------------------------------------------------------------
// A predictor that says the same thing every time and keeps what it was shown.

#[derive(Default)]
pub struct Stub {
    pub yes: f64,
    /// For each question it was asked, by subject and opening: the ids of the records
    /// it was shown, and the estimates of the beliefs in the view.
    pub shown: RefCell<Vec<Shown>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub subject: EntityId,
    pub opened: Time,
    pub frame: Frame,
    pub records: Vec<EventId>,
    pub beliefs: Vec<Value>,
}

impl Stub {
    pub fn saying(yes: f64) -> Stub {
        Stub {
            yes,
            shown: RefCell::default(),
        }
    }
}

impl Predictor for Stub {
    fn predict(
        &self,
        question: &Question,
        frame: &Frame,
        seen: &Seen,
    ) -> Result<Option<Distribution>, String> {
        self.shown.borrow_mut().push(Shown {
            subject: question.subject.clone(),
            opened: question.opened,
            frame: frame.clone(),
            records: seen.history.iter().map(|e| e.id.clone()).collect(),
            beliefs: seen
                .view
                .beliefs
                .iter()
                .map(|b| b.estimate.clone())
                .collect(),
        });
        Ok(Some(yes_no(self.yes)))
    }
}

/// A predictor that says what `0` gives for the question.
pub struct By<F: Fn(&Question) -> f64>(pub F);

impl<F: Fn(&Question) -> f64> Predictor for By<F> {
    fn predict(
        &self,
        question: &Question,
        _: &Frame,
        _: &Seen,
    ) -> Result<Option<Distribution>, String> {
        Ok(Some(yes_no((self.0)(question))))
    }
}

/// A belief version about `about`, its estimate a piece of text, written at `recorded`.
pub fn belief(
    db: &Db,
    version: u32,
    about: &str,
    estimate: &str,
    valid_from: Time,
    recorded: Time,
) {
    let b = kernel::nouns::Belief {
        id: kernel::nouns::BeliefId::new(format!("test/{about}-replies")),
        version,
        about: EntityId::new(about),
        of: "reply_rate".into(),
        estimate: Value::Text(estimate.into()),
        spread: None,
        confidence: 0.5,
        grounding: Grounding::Assumed,
        state: kernel::nouns::BeliefState::Active,
        evidence: Vec::new(),
        valid_from,
        valid_until: None,
        recorded_at: recorded,
        rolls_back: None,
    };
    db.append(LogId::Beliefs, recorded, &[Row::Belief(b)], None)
        .expect("the belief is stored");
}

// ---------------------------------------------------------------------------
// The toy pack: a pump that is asked to run, and its two forms.

pub fn toy() -> (Pack, World) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/_toy");
    let pack = load_pack(&dir, &[]).expect("the toy pack loads");
    let fixtures = kernel::schema::fixtures::load_fixtures(&pack).expect("the toy fixtures load");
    (pack, fixtures.world)
}

pub fn toy_forms() -> Forms {
    let mut forms = Forms::new();
    forms.add("toy_fill", build_fill);
    forms.add("toy_level", build_level);
    forms
}

fn param(params: &BTreeMap<String, Value>, key: &str) -> Result<f64, String> {
    params
        .get(key)
        .and_then(Value::as_number)
        .ok_or_else(|| format!("parameter `{key}` is missing or not a number"))
}

struct Fill {
    declared: Declared,
    p_start: f64,
    rate: f64,
    min_hours: f64,
    max_hours: f64,
}

fn build_fill(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    Ok(Box::new(Fill {
        declared: Declared::from_def(def),
        p_start: param(params, "p_start")?,
        rate: param(params, "rate")?,
        min_hours: param(params, "min_hours")?,
        max_hours: param(params, "max_hours")?,
    }))
}

impl Behaviour for Fill {
    fn governs(&self) -> &Target {
        &self.declared.governs
    }
    fn grounding(&self) -> Grounding {
        self.declared.grounding
    }
    fn settable(&self) -> &[Input] {
        &self.declared.settable
    }
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        if !rng.chance(self.p_start) {
            return Vec::new();
        }
        let hours = rng.between(self.min_hours, self.max_hours);
        let litres = (self.rate * hours * 10.0).round() / 10.0;
        let at = trigger.at.plus(Span((hours * 3600.0).round() as i64));
        let fields = BTreeMap::from([("litres".to_owned(), Value::Number(litres))]);
        vec![Event::draft(
            "_toy/filled",
            at,
            vec![view.entity.clone()],
            fields,
        )]
    }
}

struct Level {
    declared: Declared,
}

fn build_level(
    def: &BehaviourDef,
    _params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    Ok(Box::new(Level {
        declared: Declared::from_def(def),
    }))
}

impl Behaviour for Level {
    fn governs(&self) -> &Target {
        &self.declared.governs
    }
    fn grounding(&self) -> Grounding {
        self.declared.grounding
    }
    fn settable(&self) -> &[Input] {
        &self.declared.settable
    }
    fn react(&self, view: &View, trigger: &Event, _rng: &mut Rng) -> Vec<Event> {
        let level = view.number("level").unwrap_or(0.0);
        let capacity = view.number("capacity").unwrap_or(f64::INFINITY);
        let added = trigger.number("litres").unwrap_or(0.0);
        let fields = BTreeMap::from([(
            "litres".to_owned(),
            Value::Number((level + added).min(capacity)),
        )]);
        vec![Event::draft(
            "_toy/level",
            trigger.at,
            vec![view.entity.clone()],
            fields,
        )]
    }
}
