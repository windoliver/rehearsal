//! Scoring wired into the loop (package 2.4, sentence 2): the two forecast hooks of a
//! sync (package 2.1) call package 2.2, and settling runs as a scheduled job.
//!
//! - The world a forecast is made over is read from the data folder at each sync: every
//!   pack in `packs/`, loaded through the kernel's pack contract (design §03, "Your own
//!   packs live in ~/Rehearsal/packs/"), the entities the store holds of their kinds, and
//!   the relations it holds between them (issue 63). With no pack, nothing is modelled
//!   and nothing opens.
//! - A message you send opens each question template that a reply settles (observer
//!   `scoring/reply`), for each recipient of the template's kind (design §07, "Every
//!   message you send to a modelled person opens a forecast of the reply"). Its window
//!   is the template's horizon counted in working time: whole days as working days,
//!   whole hours as working hours (§08 "Reply window"). Working hours are yours, from
//!   `settings.toml`, in the machine's time zone.
//! - It opens the people pack's own reply questions too (issue #151). They settle on
//!   `people/replied`, which a later pass writes without saying what it answers, so a
//!   question opened by a message is settled by the reply message itself. The engine plays
//!   the message as the pack's `people/message`, as a choice to send one does.
//! - A dated event a pack declares opens a question too (§07 "every dated event another
//!   kind declares"; issue 63): an observed event of a type that one of the pack's choice
//!   templates injects opens each question that choice opens, for each entity of the
//!   choice's kind the event names. Its window is the template's horizon on the clock.
//! - An archived pack (§08 "Pack install"; the store's install record, which `pack
//!   remove` of #36 writes) opens nothing new: its question templates make no rule. It
//!   stays in the world, so its entities are read and what it opened before still
//!   settles and replays (issue 63).
//! - Who a handle is: the world's keys, with the identity links of package 2.1 laid
//!   over them, so a confirmed merge or its undoing moves a handle at the next read.
//! - A message read by a sync, from a mailbox or a hand-off page, is read through the
//!   mail layouts the packs ship in `sources/` (#131): each layout it matches adds an
//!   event beside it, such as a code host's notice read into `work/review_asked`. A name
//!   a layout reads for an entity is its id, or a key or handle of one the world holds.
//!   An archived pack's layouts read nothing new.
//! - A record a machine sent opens nothing (issue #128): the mark ingest put on it, with
//!   your word on its sender laid over it, read at each sync.
//! - A [`Model`] makes the forecast. The app's is [`Played`]: the kernel's engine plays
//!   the packs' behaviours forward with the shipped forms.
//! - [`jobs`]: the scheduled job `settle`, every 30 minutes, in the settle stage. A sync
//!   settles too, after each record.
//! - Memory (issue #56, through [`remember`](crate::remember)): the beliefs a model says a
//!   forecast used go through [`remember::cite`](crate::remember::cite) as it opens, and a
//!   settle that adds a resolution or a correction steps the beliefs cited.

mod settlement;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;
use std::path::Path;

use advisor::situations::asks;
use ingest::Hooks;
use ingest::job::{self, Wire};
use jiff::tz::TimeZone;
use kernel::api::{Cursor, Row, Source};
use kernel::engine::World;
use kernel::nouns::{
    Change, Entity, EntityId, Event, EventType, KindId, Relation, SourceId, Span, Time, Value,
};
use kernel::questions::{Predicate, QuestionTemplate};
use kernel::schema::records::is_record_type;
use kernel::schema::{ChoiceTemplate, Manifest, Pack, Schema, load_pack};
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};
use scoring::calendar::{Calendars, Window, WorkingHours};
use scoring::observe::{Automated, Handles, MESSAGE, REPLY};
use scoring::{OpenRule, Scoring};
use sources::files::envelope::Mapped;
use sources::files::{Notices, pack_mappings};
use store::Db;

use crate::folder::SETTINGS_FILE;
use crate::remember::{self, Cite};
use crate::settings::{self, Settings, Weekday};

/// The folder of the data folder that holds your packs.
pub const PACKS: &str = "packs";

/// Runs the engine plays for one forecast (design §06: 40 runs a choice by default).
pub const RUNS: u64 = 40;

/// What makes a forecast: given the loop over the world, commit what `record` opens, and
/// say which beliefs each forecast used.
pub trait Model: 'static {
    fn open(scoring: &Scoring<'_>, db: &Db, record: &Event, now: Time)
    -> Result<Vec<Cite>, String>;
}

/// The app's model: the kernel's engine plays the packs' behaviours forward with the
/// stimulus injected, [`RUNS`] times, and the question is asked of each run. It reads no
/// memory belief, so it cites none.
pub struct Played;

impl Model for Played {
    fn open(
        scoring: &Scoring<'_>,
        db: &Db,
        record: &Event,
        now: Time,
    ) -> Result<Vec<Cite>, String> {
        let forms = forms::all();
        let observers = scoring.observers();
        let engine = scoring::Engine {
            world: scoring.world(),
            forms: &forms,
            observers: &*observers,
            runs: RUNS,
            threads: 1,
        };
        scoring
            .open(db, record, now, &engine)
            .map(|_| Vec::new())
            .map_err(|e| e.to_string())
    }
}

/// What the app wires into a sync: no reader of its own yet (live connectors are
/// package 6.1), and the scoring hooks with model `M`.
pub struct Scored<M = Played>(PhantomData<M>);

impl<M: Model> Wire for Scored<M> {
    fn readers(_: &Db) -> Vec<(SourceId, Box<dyn Source>)> {
        Vec::new()
    }

    fn hooks(db: &Db) -> Box<dyn Hooks + '_> {
        hooks::<M>(db)
    }
}

/// The scoring hooks over the world the data folder holds now, with model `M`.
pub fn hooks<M: Model>(db: &Db) -> Box<dyn Hooks + '_> {
    match Loop::read(db) {
        Ok(found) => Box::new(ScoringHooks::<M> {
            found,
            last: RefCell::default(),
            model: PhantomData,
        }),
        Err(why) => Box::new(Broken(why)),
    }
}

/// The world, the rules that open questions in it, your working hours, who each handle
/// is, the mail layouts that read messages into events, and which records a machine sent.
pub struct Loop {
    pub world: World,
    pub rules: Vec<OpenRule>,
    pub calendars: Calendars,
    pub handles: Handles,
    pub notices: Notices,
    pub automated: Automated,
}

impl Loop {
    /// Read the loop from a data folder: its packs, its entities and relations, its
    /// identity links and its settings.
    pub fn read(db: &Db) -> Result<Loop, String> {
        let packs = packs(db.root())?;
        let world = world_of(db, &packs)?;
        let archived = db.archived_packs().map_err(|e| e.0)?;
        let opening = opening(&world.schema, &packs, &archived);
        let mut rules = reply_rules(&opening);
        rules.extend(dated_rules(&opening));
        let calendars = Calendars::only(yours(&read_settings(db.root())));
        let handles = handles(db, &world)?;
        let notices = notices(&packs, &archived);
        let automated = ingest::Senders::open(db)
            .and_then(|s| s.overrules())
            .map(Automated::new)
            .map_err(|e| e.to_string())?;
        Ok(Loop {
            world,
            rules,
            calendars,
            handles,
            notices,
            automated,
        })
    }

    /// The events the packs' mail layouts read out of a record, each with the entities
    /// it names as the world knows them: a name that is a key or handle of an entity is
    /// that entity. What the event is about, the first it names, gets the id it will have
    /// if you add it (#233), and the event keeps its name. Any other name stands as
    /// written. A sender you said is a machine, or a person, is read as one.
    pub fn derive(&self, record: &Event) -> Vec<(String, Mapped)> {
        if self.notices.is_empty() {
            return Vec::new();
        }
        let machine = self.automated.is(record);
        let marked = record.fields.get("automated") == Some(&Value::Bool(true));
        let read = if machine == marked {
            self.notices.read(record)
        } else {
            let mut record = record.clone();
            record
                .fields
                .insert("automated".into(), Value::Bool(machine));
            record
                .fields
                .entry("automated_by".into())
                .or_insert_with(|| Value::Text("you said so".into()));
            self.notices.read(&record)
        };
        read.into_iter()
            .map(|(layout, mut mapped)| {
                let kind = EventType::new(mapped.event_type.as_str());
                let one_key = intake::named::kind_of(&self.world.schema, &kind).is_some();
                for (n, e) in mapped.entities.iter_mut().enumerate() {
                    if self.world.entities.contains_key(e) {
                        continue;
                    }
                    if let Some(owner) = self.handles.owner(e.as_str()) {
                        *e = owner.clone();
                    } else if n == 0 && one_key {
                        let name = Value::Text(e.as_str().to_owned());
                        mapped.fields.insert(intake::named::NAMED.into(), name);
                        *e = EntityId::new(intake::named::id(e.as_str()));
                    }
                }
                (layout, mapped)
            })
            .collect()
    }

    pub fn scoring(&self) -> Scoring<'_> {
        Scoring::new(&self.world, self.rules.clone(), self.calendars.clone())
            .with_handles(self.handles.clone())
            .with_automated(self.automated.clone())
    }

    /// Whether `record` could open a question: a rule names its type and fields.
    fn could_open(&self, record: &Event) -> bool {
        self.rules.iter().any(|r| {
            r.on == record.kind && r.when.iter().all(|(k, v)| record.fields.get(k) == Some(v))
        })
    }
}

struct ScoringHooks<M> {
    found: Loop,
    last: RefCell<Option<settlement::Checkpoint>>,
    model: PhantomData<M>,
}

impl<M: Model> Hooks for ScoringHooks<M> {
    fn derive(&self, record: &Event) -> Vec<(String, Mapped)> {
        self.found.derive(record)
    }

    fn open(&self, db: &Db, record: &Event, now: Time) -> Result<(), String> {
        // Reading the whole log for a record no rule names would cost every import
        // dearly, and open nothing.
        if !self.found.could_open(record) {
            return Ok(());
        }
        let scoring = self.found.scoring();
        if !scoring.opens(record) {
            return Ok(());
        }
        let cites = {
            let mut last = self.last.borrow_mut();
            let kept =
                settlement::Checkpoint::after(&mut last, db, now, &self.found.handles, &[], None)?;
            let held = || kept.logs.borrow().ledger().forecasts().len();
            let before = held();
            let cites = M::open(&scoring.with_logs(&kept.logs), db, record, now)?;
            let opened = held() - before;
            kept.wrote(opened);
            cites
        };
        // A citation the door refuses is not recorded; the forecast stands without it.
        remember::cite(db, record, &cites, now).map(|_| ())
    }

    fn settle(&self, db: &Db, now: Time) -> Result<(), String> {
        self.last.take();
        // A read that is storing settles as it goes, and only it knows what it has yet to
        // store. Its last step leaves nothing for this one to settle.
        if !has_forecasts(db)? || job::reading(db).map_err(|e| e.to_string())? {
            return Ok(());
        }
        let settled = self
            .found
            .scoring()
            .settle(db, now)
            .map_err(|e| e.to_string())?;
        // Only a new resolution or correction can move a cited belief. The scheduled
        // `settle-beliefs` catches up after a crash between the two.
        if settled.resolved + settled.corrected > 0 {
            remember::settle(db, now)?;
        }
        Ok(())
    }

    fn settle_after(
        &self,
        db: &Db,
        now: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
        coming: Option<Time>,
    ) -> Result<(), String> {
        let mut last = self.last.borrow_mut();
        if last.is_none() && !has_forecasts(db)? {
            return Ok(());
        }
        let handles = &self.found.handles;
        let kept = settlement::Checkpoint::after(&mut last, db, now, handles, rows, cursor)?;
        let scoring = self.found.scoring();
        let settled = match scoring.settle_from(db, kept.logs.get_mut(), coming) {
            Ok(settled) => settled,
            Err(e) => {
                *last = None;
                return Err(e.to_string());
            }
        };
        let moved = settled.resolved + settled.corrected;
        kept.wrote(moved + settled.voided + settled.scored);
        // As in `settle`: a new resolution or correction steps the beliefs cited.
        if moved > 0 {
            remember::settle(db, now)?;
        }
        Ok(())
    }
}

/// The hooks when the world does not load: each says why, so a sync stops with the
/// reason instead of storing records no forecast was opened for.
struct Broken(String);

impl Hooks for Broken {
    fn open(&self, _: &Db, _: &Event, _: Time) -> Result<(), String> {
        Err(self.0.clone())
    }

    fn settle(&self, _: &Db, _: Time) -> Result<(), String> {
        Err(self.0.clone())
    }
}

fn has_forecasts(db: &Db) -> Result<bool, String> {
    db.read_sql(|c| c.query_row("SELECT EXISTS (SELECT 1 FROM forecasts)", [], |r| r.get(0)))
        .map_err(|e| e.0)
}

// ---------------------------------------------------------------------------
// The world

/// Every pack in `packs/`, each loaded after the packs it uses. A pack that does not
/// load, or uses one that is not there, is an error naming it.
pub fn packs(root: &Path) -> Result<Vec<Pack>, String> {
    let dir = root.join(PACKS);
    let mut waiting: Vec<(String, std::path::PathBuf, Vec<String>)> = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut folders: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("pack.yaml").is_file())
        .collect();
    folders.sort();
    for folder in folders {
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let uses = manifest_uses(&folder).map_err(|e| format!("pack {name}: {e}"))?;
        waiting.push((name, folder, uses));
    }
    let mut loaded: Vec<Pack> = Vec::new();
    while !waiting.is_empty() {
        let ready = waiting.iter().position(|(_, _, uses)| {
            uses.iter()
                .all(|u| loaded.iter().any(|p| p.manifest.pack == *u))
        });
        let Some(i) = ready else {
            let names: Vec<String> = waiting
                .iter()
                .map(|(n, _, uses)| format!("{n} (uses {})", uses.join(", ")))
                .collect();
            return Err(format!(
                "these packs use a pack that is not in {PACKS}/: {}",
                names.join("; ")
            ));
        };
        let (name, folder, uses) = waiting.remove(i);
        let used: Vec<&Pack> = loaded
            .iter()
            .filter(|p| uses.contains(&p.manifest.pack))
            .collect();
        let pack = load_pack(&folder, &used).map_err(|e| format!("pack {name}: {e}"))?;
        loaded.push(pack);
    }
    Ok(loaded)
}

/// The mail layouts of the packs not archived. A pack whose layouts do not check reads
/// no mail: `pack add` and the shipped packs' own checks name why.
fn notices(packs: &[Pack], archived: &BTreeSet<String>) -> Notices {
    let mappings: Vec<_> = packs
        .iter()
        .filter(|p| !archived.contains(&p.manifest.pack))
        .filter_map(|p| pack_mappings(p).ok())
        .flatten()
        .collect();
    Notices::of(&mappings).unwrap_or_default()
}

fn manifest_uses(folder: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(folder.join("pack.yaml")).map_err(|e| e.to_string())?;
    let manifest: Manifest =
        serde_saphyr::from_str(&text).map_err(|e| format!("pack.yaml: {e}"))?;
    Ok(manifest.uses)
}

/// The schema of every pack, merged. A name two packs define is an error.
pub fn schema(packs: &[Pack]) -> Result<Schema, String> {
    let mut schema = Schema::default();
    for pack in packs {
        let problems = schema.merge(&pack.schema);
        if !problems.is_empty() {
            return Err(format!(
                "pack {}: {}",
                pack.manifest.pack,
                problems.join("; ")
            ));
        }
    }
    Ok(schema)
}

/// The world the data folder holds: its packs' schema, the stored entities of the kinds
/// that schema has, and the stored relations between them of the types it has.
pub fn world(db: &Db) -> Result<World, String> {
    world_of(db, &packs(db.root())?)
}

fn world_of(db: &Db, packs: &[Pack]) -> Result<World, String> {
    let schema = schema(packs)?;
    let entities = entities(db, &schema)?;
    let relations = relations(db, &schema, &entities)?;
    Ok(World {
        schema,
        entities,
        relations,
    })
}

/// What new questions open from: the world's schema without the question templates an
/// archived pack defines, so neither a reply nor a dated event opens one. The world
/// keeps them, so what an archived pack opened before still settles and replays.
fn opening(schema: &Schema, packs: &[Pack], archived: &BTreeSet<String>) -> Schema {
    let mut opening = schema.clone();
    for pack in packs.iter().filter(|p| archived.contains(&p.manifest.pack)) {
        for q in pack.schema.questions.keys() {
            opening.questions.remove(q);
        }
    }
    opening
}

fn relations(
    db: &Db,
    schema: &Schema,
    entities: &BTreeMap<EntityId, Entity>,
) -> Result<Vec<Relation>, String> {
    Ok(db
        .relations()
        .map_err(|e| e.0)?
        .into_iter()
        .filter(|r| {
            schema.relation_types.contains_key(&r.kind)
                && entities.contains_key(&r.from)
                && entities.contains_key(&r.to)
        })
        .collect())
}

/// Who each handle is: the world's keys, then the identity links as they are now.
pub fn handles(db: &Db, world: &World) -> Result<Handles, String> {
    let mut handles = Handles::of_world(world);
    let links = ingest::Identities::open(db)
        .and_then(|ids| ids.links())
        .map_err(|e| e.to_string())?;
    for (handle, entity) in links {
        handles.link(&handle, entity);
    }
    Ok(handles)
}

fn entities(db: &Db, schema: &Schema) -> Result<BTreeMap<EntityId, Entity>, String> {
    let rows: Vec<(String, String, String, String)> = db
        .read_sql(|c| {
            let mut q = c.prepare(
                "SELECT id, kind, keys, stated FROM entities
                 WHERE erased = 0 AND id IS NOT NULL ORDER BY id",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect()
        })
        .map_err(|e| e.0)?;
    let mut out = BTreeMap::new();
    for (id, kind, keys, stated) in rows {
        let kind = KindId::new(kind);
        if !schema.kinds.contains_key(&kind) {
            continue;
        }
        let entity = Entity {
            id: EntityId::new(&id),
            kind,
            keys: serde_json::from_str(&keys).map_err(|e| format!("entity {id}: {e}"))?,
            stated: serde_json::from_str(&stated).map_err(|e| format!("entity {id}: {e}"))?,
        };
        out.insert(entity.id.clone(), entity);
    }
    Ok(out)
}

/// A message you send opens each template a reply settles, and each reply question a
/// choice to send a message opens: one its template settles on the pack's own
/// `people/replied`, such as whether they reply or how long until they do.
pub fn reply_rules(schema: &Schema) -> Vec<OpenRule> {
    let by_message =
        |t: &QuestionTemplate| t.settle.is_none() && t.observer.as_deref() == Some(REPLY);
    let by_event = |t: &QuestionTemplate| {
        let replied = match &t.settle {
            Some(Predicate::EventBy { event } | Predicate::TimeTo { event }) => event,
            _ => return false,
        };
        replied.as_str() == asks::REPLIED
            && schema.choices.values().any(|c| {
                c.for_kind == t.about && c.opens.contains(&t.question) && injects(c, asks::SENT)
            })
    };
    schema
        .questions
        .values()
        .filter(|t| by_message(t) || by_event(t))
        .map(|t| OpenRule {
            on: EventType::new(MESSAGE),
            when: BTreeMap::from([("is_from_self".to_owned(), Value::Bool(true))]),
            via: Vec::new(),
            opens: t.question.clone(),
            window: window(t.horizon),
            plays: by_event(t).then(|| EventType::new(asks::SENT)),
        })
        .collect()
}

fn injects(choice: &ChoiceTemplate, event: &str) -> bool {
    matches!(&choice.change, Change::Inject(injects)
        if injects.iter().any(|i| i.event.as_str() == event))
}

/// A dated event a pack declares opens each question a choice that injects it opens: the
/// observed event stands where the choice would have put it. Only the pack's own event
/// types: a record type (a message, say) is the kernel's, and opens only by its own rule.
/// A choice that puts a question's own answer on the clock, such as reviewing a change
/// now, opens nothing by it: an observed review answers whether it was reviewed, and
/// does not ask it again.
pub fn dated_rules(schema: &Schema) -> Vec<OpenRule> {
    let mut out: Vec<OpenRule> = Vec::new();
    for choice in schema.choices.values() {
        let Change::Inject(injects) = &choice.change else {
            continue;
        };
        for inject in injects.iter().filter(|i| !is_record_type(&i.event)) {
            for q in &choice.opens {
                let template = schema.questions.get(q);
                let about = template.map(|t| &t.about);
                let answers = template.is_some_and(|t| {
                    matches!(&t.settle, Some(Predicate::EventBy { event }) if *event == inject.event)
                });
                if about != Some(&choice.for_kind)
                    || answers
                    || out.iter().any(|r| r.on == inject.event && r.opens == *q)
                {
                    continue;
                }
                out.push(OpenRule {
                    on: inject.event.clone(),
                    when: BTreeMap::new(),
                    via: Vec::new(),
                    opens: q.clone(),
                    window: Window::Horizon,
                    plays: None,
                });
            }
        }
    }
    out
}

/// A template's horizon in working time: whole days as working days, whole hours as
/// working hours, anything else on the clock.
pub fn window(horizon: Span) -> Window {
    const HOUR: i64 = 3_600;
    const DAY: i64 = 86_400;
    let s = horizon.0;
    if s > 0 && s % DAY == 0 {
        Window::WorkingDays(u32::try_from(s / DAY).unwrap_or(u32::MAX))
    } else if s > 0 && s % HOUR == 0 {
        Window::WorkingHours(u32::try_from(s / HOUR).unwrap_or(u32::MAX))
    } else {
        Window::Horizon
    }
}

/// The settings in the data folder; the defaults when the file is missing or does not
/// read, as the server itself does.
pub fn read_settings(root: &Path) -> Settings {
    std::fs::read_to_string(root.join(SETTINGS_FILE))
        .ok()
        .and_then(|text| settings::parse(&text).ok())
        .unwrap_or_default()
}

/// Your working hours from the settings, in the machine's time zone.
pub fn yours(settings: &Settings) -> WorkingHours {
    let mut hours = WorkingHours::office(TimeZone::system());
    hours.days = [false; 7];
    for day in &settings.working_hours.days {
        let i = match day {
            Weekday::Mon => 0,
            Weekday::Tue => 1,
            Weekday::Wed => 2,
            Weekday::Thu => 3,
            Weekday::Fri => 4,
            Weekday::Sat => 5,
            Weekday::Sun => 6,
        };
        hours.days[i] = true;
    }
    hours.start = minutes(&settings.working_hours.start.to_string());
    hours.end = minutes(&settings.working_hours.end.to_string());
    hours
}

fn minutes(hm: &str) -> u32 {
    let (h, m) = hm.split_once(':').unwrap_or(("0", "0"));
    h.parse::<u32>().unwrap_or(0) * 60 + m.parse::<u32>().unwrap_or(0)
}

// ---------------------------------------------------------------------------
// The scheduled job

fn settle_job<W: Wire>(cx: &JobContext<'_>) -> Result<(), String> {
    W::hooks(cx.db).settle(cx.db, cx.now)
}

/// The scheduled job `settle`: every 30 minutes while the server runs, in the settle
/// stage, so silence settles and a forecast past its grace is voided with no new record.
pub fn jobs<W: Wire>() -> JobModule {
    JobModule {
        name: "scoring",
        jobs: vec![JobSpec {
            name: "settle",
            every: cadence::EVERY_30_MINUTES,
            stage: Stage::Settle,
            run: settle_job::<W>,
        }],
    }
}
