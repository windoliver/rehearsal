//! Rehearsal: practise the conversation (package 4.3; design §02 mode 3, §09 mock-up
//! "Rehearse", §08 "From a situation to a scored choice": a rehearsed draft; §15 "What a
//! pass unlocks").
//!
//! You write a draft to one person, one turn at a time. Every turn, in either mode, gets
//! notes on your wording read from the draft alone ([`notes`]), the timing the timing
//! layer permits: reply or silence, and a delay ([`timing`]), variations of the draft
//! ([`vary`]), and after the last turn an if-then plan built from that timing.
//!
//! - **The gate** (Build 1). The fidelity gate of package 3.5 is asked before anything is
//!   sampled and again before anything is returned, under the set-up the [`Voice`] has
//!   in effect, so a change of model or prompt closes it at once. Only a current pass
//!   for this person adds a reply: twenty persona replies on twenty seeds recorded in
//!   the turn's frame, one shown and the spread by stance. Otherwise no persona call is
//!   made and the turn says why, with no reply, stance, sample count or spread in it.
//! - **Saved turns, links and forks** (Build 3). A turn keeps the cache keys of its
//!   replies and the activation they were sampled under. Whenever a turn is shown, by a
//!   direct link, a fork or a re-read, each reply is released only if the gate is open
//!   now under that same activation; otherwise it is withheld and its words are not even
//!   read. A fork copies the turns up to the one it starts from, with their frames,
//!   seeds and keys, so the prefix replays from the cache with no call and diverges only
//!   after it. A saved turn from another activation keeps your draft and nothing else.
//! - **Nothing is committed** (Build 4). Rehearsing writes only its own tables. Forecasts
//!   are committed by package 4.2 when you take the choice or your sent message is
//!   matched; if neither happens by the deadline they go void, "not taken". A rehearsal
//!   of a situation's choice shows where that choice's forecasts stand.
//! - **The plan and "I'm taking this"** (Builds 5, 6) are offered here and handed to 4.2,
//!   which takes the choice, commits its forecasts and keeps the plan record.
//! - **Re-run 20 samples** (Build 7) is allowed only through a current pass, on new seeds
//!   recorded with the draw.
//! - **Ask about** (Build 8) answers a question about the person from their card and the
//!   records behind it, with the rows it used, in the app's own voice ([`Asked`]). It
//!   asks no model and reads the same with the gate open or closed.
//!
//! A rehearsal opened from an ask you owe (issue #270) answers it: the ask is kept with the
//! rehearsal and its forks, quoted from its record wherever the rehearsal is shown, and
//! every persona call carries it as that record, ahead of your drafts.
//!
//! A situation's choice that sends them a message or asks them can also start from a
//! first draft ([`first`], issue #132): a suggestion that answers the ask in the record
//! the situation cites, with what it assumed. It is never a forecast and commits nothing.
//!
//! Nothing here sends anything. A draft is your words in a table; a reply is text in the
//! gateway's cache.

mod ask;
mod first;
mod notes;
mod persona;
mod tables;
mod timing;

use std::fmt;

use commitments::Commitments;
use gateway::{Content, Label, Outcome, Request};
use kernel::api::{KernelError, StoreError};
use kernel::engine::{Frame, Rng, World};
use kernel::ledger::{SetupKey, digest};
use kernel::nouns::{
    ChoiceTemplateId, EntityId, EventId, QuestionTemplateId, SourceId, Span, Time,
};
use learn::fidelity::{Behavioural, Fidelity, Gate, Pass};
use serde::{Deserialize, Serialize};
use store::Db;

use crate::situations::{Advisor, Cue, Fc, Situation, State};
use crate::triggers;

pub use ask::{Asked, Origin, Said, Used, bears_on};
pub use first::{Advice, FIRST, FirstDraft, GUIDED, Guided, SUGGESTION, WRITES, Written};
pub use notes::{DRAFT, LONG, Note, Reading, Variation, Varied, notes, reading, vary};
pub use persona::{Card, PROMPT, Reply, STANCES, Unwired, Voice, Wire, means, prompt, register};
pub use timing::{Expect, Timing, amount_words, range_words, span_words};

/// Persona replies sampled for one turn, or one re-run.
pub const SAMPLES: usize = 20;

/// The longest draft a turn takes, in bytes.
pub const MAX_DRAFT: usize = 16 << 10;

/// The stream of a turn's seed its persona seeds are drawn from; a re-run draws from the
/// next.
const SEED_STREAM: u64 = 1 << 32;

/// What a rehearsed draft commits, in words.
pub const COMMITS: &str = "nothing: rehearsing commits no forecast. The choice's forecasts \
are committed when you take it or when a message you send is matched to it; if neither \
happens by the deadline they go void, reason “not taken”.";

/// Why a rehearsal could not be started, played or shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// What was asked does not fit: nothing was written.
    Invalid(String),
    NotFound(String),
    /// The gate refuses it: nothing was sampled.
    Refused(String),
    Store(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(why) | Error::Refused(why) => f.write_str(why),
            Error::NotFound(what) => write!(f, "no {what}"),
            Error::Store(why) => write!(f, "the data folder: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<StoreError> for Error {
    fn from(e: StoreError) -> Error {
        Error::Store(e.0)
    }
}

impl From<KernelError> for Error {
    fn from(e: KernelError) -> Error {
        Error::Store(e.to_string())
    }
}

impl From<learn::LearnError> for Error {
    fn from(e: learn::LearnError) -> Error {
        Error::Store(format!("the fidelity gate: {e}"))
    }
}

impl From<crate::situations::Error> for Error {
    fn from(e: crate::situations::Error) -> Error {
        match e {
            crate::situations::Error::NotFound(id) => Error::NotFound(format!("decision {id}")),
            crate::situations::Error::Invalid(why) => Error::Invalid(why),
            crate::situations::Error::Refused(why) => Error::Refused(why),
            crate::situations::Error::Store(why) => Error::Store(why),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// How a draft would be sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    #[default]
    Message,
    Email,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Channel::Message => "message",
            Channel::Email => "email",
        }
    }

    pub fn parse(text: &str) -> Option<Channel> {
        match text {
            "message" => Some(Channel::Message),
            "email" => Some(Channel::Email),
            _ => None,
        }
    }
}

/// What a rehearsal is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub person: EntityId,
    /// The situation whose choice you rehearse, and the choice.
    #[serde(default)]
    pub situation: Option<String>,
    #[serde(default)]
    pub choice: Option<ChoiceTemplateId>,
    #[serde(default)]
    pub channel: Channel,
    /// The first turn's draft.
    #[serde(default)]
    pub draft: Option<String>,
    /// The ask you owe the person that the rehearsal answers: the id of the item Today
    /// lists under "You owe".
    #[serde(default)]
    pub ask: Option<String>,
}

/// A rehearsal as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Rehearsal {
    pub id: String,
    pub person: EntityId,
    pub situation: Option<String>,
    pub choice: Option<ChoiceTemplateId>,
    pub channel: Channel,
    pub seed: u64,
    /// The rehearsal it was forked from, and the last turn it kept.
    pub forked_from: Option<String>,
    pub forked_at: Option<u32>,
    pub made_at: Time,
    /// The ask it answers, by its item's id.
    pub ask: Option<String>,
}

/// The ask a rehearsal answers, quoted from the record it came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Answering {
    /// The item's id.
    pub item: String,
    pub what: String,
    /// The sentence it came from, as the record has it.
    pub sentence: String,
    pub source: String,
    pub record: EventId,
    /// When the record was made.
    pub at: Time,
}

/// One turn as stored: your draft and the turn's frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub n: u32,
    pub draft: String,
    pub channel: Channel,
    pub at: Time,
    pub frame: Frame,
}

/// One draw of persona replies for a turn, as stored: the seeds recorded for it, the
/// cache key of each reply (none where the call failed), the activation it was sampled
/// under, and the label of what the prompt carried.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    pub n: u32,
    pub draw: u32,
    pub person: EntityId,
    pub activation: i64,
    pub seeds: Vec<u64>,
    pub keys: Vec<Option<String>>,
    pub label: Label,
    pub at: Time,
}

/// Whether a rehearsal can answer as the person now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// A current pass: simulated replies are shown.
    Simulated,
    /// Draft practice and permitted timing only.
    Practice,
}

/// The reply shown, one of the twenty.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SampleShown {
    /// Its place among the samples, from 1.
    pub sample: usize,
    pub says: String,
    pub stance: u8,
    pub means: &'static str,
}

impl Reply {
    fn shown(&self, sample: usize) -> SampleShown {
        SampleShown {
            sample,
            says: self.says.clone(),
            stance: self.stance,
            means: means(self.stance),
        }
    }
}

/// How many of the samples took one stance.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StanceCount {
    pub stance: u8,
    pub means: &'static str,
    pub count: usize,
}

/// The simulated replies of a turn: what only a current pass releases.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Replies {
    /// Always "simulated": a prediction, never a record.
    pub basis: &'static str,
    /// Which draw: 0 first, then each re-run.
    pub draw: u32,
    pub samples: usize,
    /// The seeds recorded in the frame, one per sample.
    pub seeds: Vec<u64>,
    pub shown: Option<SampleShown>,
    pub spread: Vec<StanceCount>,
    /// Samples whose call failed: counted, never dropped.
    pub failed: usize,
}

/// One turn as shown.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TurnShown {
    pub n: u32,
    pub draft: String,
    pub channel: Channel,
    pub at: Time,
    pub notes: Vec<Note>,
    pub timing: Timing,
    pub reply: Behavioural<Replies>,
}

/// A variation the rehearsal offers.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offer {
    pub variation: Variation,
    pub label: String,
}

/// Whether "Re-run 20 samples" is open.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Resample {
    pub allowed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The if-then offered after the last turn, kept with the choice once you take it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offered {
    pub situation: String,
    pub choice: ChoiceTemplateId,
    /// In words: "If ann has not replied within about 2 hours, then check in."
    pub text: String,
    pub cue: Cue,
    pub ask: String,
    pub expires: Time,
    /// What it is built from: the timing layer, never a predicted reaction.
    pub basis: String,
}

/// "I'm taking this": the choice handed to 4.2.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Take {
    pub situation: String,
    pub choice: ChoiceTemplateId,
    pub open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// Where the rehearsed choice's forecasts stand, as 4.2 keeps them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Forecasts {
    pub state: Fc,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

/// A rehearsal as every door shows it: page, command and tool.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    pub rehearsal: String,
    pub person: EntityId,
    pub mode: Mode,
    /// Why the mode is what it is, naming no prediction.
    pub why: String,
    pub situation: Option<String>,
    pub choice: Option<ChoiceTemplateId>,
    pub forked_from: Option<String>,
    pub forked_at: Option<u32>,
    /// The ask it answers, when it was opened from one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<Answering>,
    pub turns: Vec<TurnShown>,
    pub variations: Vec<Offer>,
    pub resample: Resample,
    pub plan: Option<Offered>,
    pub take: Option<Take>,
    pub forecasts: Option<Forecasts>,
    pub commits: &'static str,
}

/// Rehearsals over one data folder and the world its packs make.
pub struct Rehearse<'a> {
    db: &'a Db,
    world: &'a World,
    voice: Option<&'a dyn Voice>,
    preview: Option<&'a dyn Fn(&SampleShown)>,
}

/// The seed of a turn: its own stream of the rehearsal's seed.
fn turn_seed(seed: u64, n: u32) -> u64 {
    Rng::new(seed, u64::from(n)).next_u64()
}

/// The seeds of one draw of a turn.
fn draw_seeds(turn_seed: u64, draw: u32) -> Vec<u64> {
    let mut rng = Rng::new(turn_seed, SEED_STREAM + u64::from(draw));
    (0..SAMPLES).map(|_| rng.next_u64()).collect()
}

/// Match the person kinds shown on Entity cards, across pack namespaces.
/// A project or account can be simulated but cannot take a conversation turn.
pub fn is_person(world: &World, id: &EntityId) -> bool {
    world
        .entities
        .get(id)
        .is_some_and(|e| e.kind.as_str().rsplit('/').next() == Some("person"))
}

impl<'a> Rehearse<'a> {
    /// Rehearsals over a data folder. `voice` is what persona replies are made with,
    /// when anything is wired. Makes its tables if the folder lacks them.
    pub fn open(
        db: &'a Db,
        world: &'a World,
        voice: Option<&'a dyn Voice>,
    ) -> Result<Rehearse<'a>> {
        tables::make(db)?;
        Fidelity::open(db)?;
        Ok(Rehearse {
            db,
            world,
            voice,
            preview: None,
        })
    }

    /// Release the same first valid sample as the completed turn, without
    /// committing a partial draw or reporting a distribution before it exists.
    pub fn with_preview(mut self, preview: &'a dyn Fn(&SampleShown)) -> Self {
        self.preview = Some(preview);
        self
    }

    pub fn rehearsal(&self, id: &str) -> Result<Rehearsal> {
        tables::one(self.db, id)?.ok_or_else(|| Error::NotFound(format!("rehearsal {id}")))
    }

    /// The gate on a person now, under the set-up the voice has in effect.
    pub fn gate(&self, person: &EntityId, now: Time) -> Result<Gate> {
        let setup = self.voice.and_then(|v| v.setup());
        Ok(Fidelity::open(self.db)?.decide(person, setup.as_ref(), now)?)
    }

    fn situation(&self, id: &str) -> Result<Situation> {
        Ok(Advisor::new(self.db, self.world, Vec::new())?.situation(id)?)
    }

    /// The ask you owe `person` that `item` names, quoted from its record. An ask is
    /// answered to the person who made it, and only one made of you.
    pub fn answering(&self, item: &str, person: &EntityId) -> Result<Answering> {
        let found = Commitments::open(self.db)
            .and_then(|c| c.item(item))
            .map_err(|e| Error::Store(format!("commitments: {e}")))?
            .ok_or_else(|| Error::NotFound(format!("ask {item}")))?;
        if !found.owner.is_you() || found.to.entity() != Some(person) {
            return Err(Error::Invalid(format!(
                "{item} is not an ask you owe {person}"
            )));
        }
        Ok(Answering {
            item: found.id,
            what: found.what,
            sentence: found.sentence,
            source: found.source,
            record: found.record,
            at: found.found_at,
        })
    }

    /// The ask a rehearsal answers, while it is still one: an ask forgotten since, or
    /// corrected to someone else, is quoted no more.
    fn asked(&self, r: &Rehearsal) -> Result<Option<Answering>> {
        let Some(item) = &r.ask else {
            return Ok(None);
        };
        match self.answering(item, &r.person) {
            Ok(a) => Ok(Some(a)),
            Err(Error::NotFound(_) | Error::Invalid(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Start a rehearsal, and play its first turn if a draft is given.
    pub fn start(&self, start: &Start, now: Time) -> Result<Shown> {
        if !is_person(self.world, &start.person) {
            return Err(Error::Invalid(format!(
                "Choose a person in World to rehearse with. {} is not a person in this world.",
                start.person
            )));
        }
        if let Some(id) = &start.situation {
            let s = self.situation(id)?;
            // A choice that asks one candidate is rehearsed with that candidate.
            let about = start
                .choice
                .as_ref()
                .and_then(|choice| s.choices.iter().find(|c| c.choice == *choice))
                .map_or(&s.subject, |c| c.subject(&s.subject));
            if *about != start.person {
                return Err(Error::Invalid(format!(
                    "{id} is about {about}: rehearse its choice with them"
                )));
            }
            let Some(choice) = &start.choice else {
                return Err(Error::Invalid(format!(
                    "name the choice of {id} to rehearse: {}",
                    names(&s)
                )));
            };
            if !s.choices.iter().any(|c| c.choice == *choice) {
                return Err(Error::Invalid(format!(
                    "{id} has no choice {choice}: its choices are {}",
                    names(&s)
                )));
            }
        } else if let Some(choice) = &start.choice
            && !self.world.schema.choices.contains_key(choice)
        {
            return Err(Error::Invalid(format!("no choice {choice}")));
        }
        if let Some(item) = &start.ask {
            self.answering(item, &start.person)?;
        }
        let mut n = 0u32;
        let id = loop {
            let id = format!(
                "reh-{}",
                &digest(&(&start.person, &start.situation, &start.choice, now, n))[..16]
            );
            if !tables::exists(self.db, &id)? {
                break id;
            }
            n += 1;
        };
        let seed = u64::from_str_radix(&digest(&(&id, now))[..16], 16).unwrap_or(0);
        tables::insert(
            self.db,
            &Rehearsal {
                id: id.clone(),
                person: start.person.clone(),
                situation: start.situation.clone(),
                choice: start.choice.clone(),
                channel: start.channel,
                seed,
                forked_from: None,
                forked_at: None,
                made_at: now,
                ask: start.ask.clone(),
            },
        )?;
        match start.draft.as_deref() {
            Some(draft) => self.turn(&id, draft, Some(start.channel), now),
            None => self.show(&id, now),
        }
    }

    /// Play the next turn: your draft. Through a current pass, twenty persona replies on
    /// seeds recorded in the turn's frame; otherwise none, and no persona call.
    pub fn turn(
        &self,
        id: &str,
        draft: &str,
        channel: Option<Channel>,
        now: Time,
    ) -> Result<Shown> {
        let r = self.rehearsal(id)?;
        let draft = draft.trim();
        if draft.is_empty() {
            return Err(Error::Invalid("a turn needs your draft".into()));
        }
        if draft.len() > MAX_DRAFT {
            return Err(Error::Invalid(format!(
                "a draft is at most {MAX_DRAFT} bytes"
            )));
        }
        let channel = channel.unwrap_or(r.channel);
        let message = timing::message(self.world, &r.person, r.choice.as_ref());
        let window = message
            .as_ref()
            .map_or(timing::WINDOW, |m| timing::window(self.world, m, now));
        let setup = self.voice.and_then(|v| v.setup());
        let turn = tables::add_turn(self.db, id, draft, channel, now, |n| Frame {
            as_of: now,
            recorded_at: now,
            horizon: now.plus(window),
            seed: turn_seed(r.seed, n),
            setup: SetupKey {
                template: QuestionTemplateId::new(PROMPT),
                observer: None,
                behaviours: Vec::new(),
                model: setup.as_ref().map(|s| s.model.clone()),
                prompts: setup.as_ref().map(|s| s.prompts.clone()),
            },
        })?;
        // The gate, before anything is sampled.
        let gate = self.gate(&r.person, now)?;
        if let (Some(pass), Some(voice)) = (gate.pass(), self.voice) {
            self.sample(&r, &turn, 0, &pass, voice, now)?;
        }
        self.show(id, now)
    }

    /// Twenty persona replies for a turn, under a pass, on the seeds of draw `draw`,
    /// recorded with their cache keys and the pass's activation.
    fn sample(
        &self,
        r: &Rehearsal,
        turn: &Turn,
        draw: u32,
        pass: &Pass,
        voice: &dyn Voice,
        now: Time,
    ) -> Result<()> {
        let Some(card) = voice
            .card(&r.person, turn.at)
            .map_err(|e| Error::Store(format!("the card of {}: {e}", r.person)))?
        else {
            return Ok(());
        };
        let gate = self.gate(&r.person, now)?;
        let mut content = vec![card.content()];
        // The ask you are answering opens the conversation: their message, carried as the
        // record it is, so the work-data rule of its source decides where it may go.
        if let Some(ask) = self.asked(r)? {
            content.push(Content::record(
                SourceId::new(ask.source),
                ask.record.as_str(),
                format!("{} wrote to you: {}", r.person, ask.sentence),
            ));
        }
        let turns = tables::turns(self.db, &r.id)?;
        let draws = tables::draws(self.db, &r.id)?;
        // The conversation so far: your drafts, and only the replies released now.
        for earlier in turns.iter().filter(|t| t.n < turn.n) {
            content.push(Content::own(format!(
                "You wrote, as a {}: {}",
                earlier.channel.name(),
                earlier.draft
            )));
            if let Some((d, replies)) = self.released_replies(earlier, &draws, &gate)?
                && let Some(shown) = replies.shown
            {
                content.push(Content::derived(
                    format!("{} replied: {}", r.person, shown.says),
                    &d.label,
                ));
            }
        }
        content.push(Content::own(format!(
            "You write now, as a {}: {}",
            turn.channel.name(),
            turn.draft
        )));
        let seeds = draw_seeds(turn.frame.seed, draw);
        let mut keys = Vec::with_capacity(seeds.len());
        let mut label = card.label.clone();
        let mut preview = self.preview;
        for seed in &seeds {
            let mut request = Request::new(PROMPT, *seed);
            request.content = content.clone();
            match voice.gateway().call::<Reply>(&request) {
                Ok(answer) => {
                    label = answer.label.clone();
                    keys.push(match answer.outcome {
                        Outcome::Value(reply) if (1..=5).contains(&reply.stance) => {
                            if let Some(show) = preview.take()
                                && let Behavioural::Shown { predictions, .. } =
                                    Fidelity::open(self.db)?.release(pass, &reply, None, now)?
                            {
                                show(&predictions.shown(keys.len() + 1));
                            }
                            Some(answer.key)
                        }
                        _ => None,
                    });
                }
                Err(_) => keys.push(None),
            }
        }
        tables::insert_draw(
            self.db,
            &r.id,
            &Draw {
                n: turn.n,
                draw,
                person: r.person.clone(),
                activation: pass.activation,
                seeds,
                keys,
                label,
                at: now,
            },
        )
    }

    /// The latest draw of a turn under the activation the gate is open under now, with
    /// its replies read from the cache. `None` when the gate is closed or no such draw
    /// exists: then nothing is read.
    fn released_replies<'d>(
        &self,
        turn: &Turn,
        draws: &'d [Draw],
        gate: &Gate,
    ) -> Result<Option<(&'d Draw, Replies)>> {
        if !gate.open {
            return Ok(None);
        }
        let Some(d) = draws
            .iter()
            .filter(|d| d.n == turn.n && Some(d.activation) == gate.activation)
            .max_by_key(|d| d.draw)
        else {
            return Ok(None);
        };
        let Some(voice) = self.voice else {
            return Ok(None);
        };
        let mut said: Vec<Option<Reply>> = Vec::with_capacity(d.keys.len());
        for key in &d.keys {
            said.push(match key {
                Some(k) => voice
                    .gateway()
                    .cached(k)?
                    .and_then(|text| serde_json::from_str::<Reply>(&text).ok()),
                None => None,
            });
        }
        let shown = said
            .iter()
            .enumerate()
            .find_map(|(i, s)| s.as_ref().map(|s| s.shown(i + 1)));
        let spread = STANCES
            .iter()
            .map(|(stance, m)| StanceCount {
                stance: *stance,
                means: m,
                count: said
                    .iter()
                    .flatten()
                    .filter(|s| s.stance == *stance)
                    .count(),
            })
            .collect();
        Ok(Some((
            d,
            Replies {
                basis: "simulated",
                draw: d.draw,
                samples: d.seeds.len(),
                seeds: d.seeds.clone(),
                shown,
                spread,
                failed: said.iter().filter(|s| s.is_none()).count(),
            },
        )))
    }

    /// A turn's reply as the gate allows it now: released only through a pass under the
    /// activation it was sampled under; otherwise withheld, with why and nothing else.
    fn reply(
        &self,
        person: &EntityId,
        turn: &Turn,
        draws: &[Draw],
        gate: &Gate,
        now: Time,
    ) -> Result<Behavioural<Replies>> {
        if !gate.open {
            return Ok(Behavioural::Withheld { why: gate.why() });
        }
        if self.voice.is_none() {
            return Ok(Behavioural::Withheld {
                why: "no model is wired for persona replies".into(),
            });
        }
        match self.released_replies(turn, draws, gate)? {
            Some((d, replies)) => {
                let pass = Pass {
                    person: person.clone(),
                    activation: d.activation,
                };
                // And the gate once more, as it stands at the moment of returning.
                Ok(Fidelity::open(self.db)?.release(&pass, replies, None, now)?)
            }
            None if draws.iter().any(|d| d.n == turn.n) => Ok(Behavioural::Withheld {
                why: "sampled under an earlier set-up".into(),
            }),
            None => Ok(Behavioural::Withheld {
                why: "no reply was sampled for this turn; re-run 20 samples to sample one".into(),
            }),
        }
    }

    /// A rehearsal as every door shows it, each turn checked against the gate now.
    pub fn show(&self, id: &str, now: Time) -> Result<Shown> {
        let r = self.rehearsal(id)?;
        let turns = tables::turns(self.db, id)?;
        let draws = tables::draws(self.db, id)?;
        let gate = self.gate(&r.person, now)?;
        let (mode, why) = match (gate.open, self.voice) {
            (true, Some(_)) => (Mode::Simulated, gate.why()),
            (true, None) => (
                Mode::Practice,
                "no model is wired for persona replies".to_owned(),
            ),
            (false, _) => (Mode::Practice, gate.why()),
        };
        let situation = match &r.situation {
            Some(sid) => Some(self.situation(sid)?),
            None => None,
        };
        let linked = match (situation.as_ref().and_then(|s| s.job.as_deref()), &r.choice) {
            (Some(job), Some(choice)) if !turns.is_empty() => {
                crate::runs::timing_inputs(self.db, job)
                    .map_err(|e| Error::Store(e.to_string()))?
                    .and_then(|(plan, shown)| timing::linked(&plan, &shown, &r.person, choice))
            }
            _ => None,
        };
        let message = timing::message(self.world, &r.person, r.choice.as_ref());
        let (history, marks) = if linked.is_none() && !turns.is_empty() {
            triggers::observed_with_marks(self.db, now)?
        } else {
            Default::default()
        };
        let mut shown = Vec::with_capacity(turns.len());
        for t in &turns {
            shown.push(TurnShown {
                n: t.n,
                draft: t.draft.clone(),
                channel: t.channel,
                at: t.at,
                notes: notes(&t.draft, r.ask.is_some()),
                timing: linked.clone().unwrap_or_else(|| {
                    let before: Vec<_> = history.iter().filter(|e| e.at < t.at).cloned().collect();
                    timing::timing(self.world, &before, &marks, message.as_ref(), &t.frame)
                }),
                reply: self.reply(&r.person, t, &draws, &gate, now)?,
            });
        }
        let ask = self.asked(&r)?;
        let someone = self.someone(&r.person);
        let variations = Variation::ALL
            .into_iter()
            .map(|v| Offer {
                variation: v,
                label: v.label(someone.as_ref().map(|s| s.as_str())),
            })
            .collect();
        let resample = match (mode, turns.is_empty()) {
            (Mode::Simulated, false) => Resample {
                allowed: true,
                why: None,
            },
            (Mode::Simulated, true) => Resample {
                allowed: false,
                why: Some("no turn yet".into()),
            },
            (Mode::Practice, _) => Resample {
                allowed: false,
                why: Some(format!("practice only: {why}")),
            },
        };
        let (plan, take, forecasts) = match (&situation, &r.choice) {
            (Some(s), Some(choice)) => {
                let last = shown.last();
                let name = crate::situations::display_name(self.db, self.world, &r.person)?;
                let state = s.forecasts.get(choice.as_str()).copied();
                (
                    last.and_then(|t| offer(&name, s, choice, &t.timing, now)),
                    Some(Take {
                        situation: s.id.clone(),
                        choice: choice.clone(),
                        open: s.state.pending() && now <= s.deadline,
                        why: (!s.state.pending() || now > s.deadline).then(|| {
                            format!("{} is {}: nothing is left to take", s.id, s.state.name())
                        }),
                    }),
                    state.map(|state| Forecasts {
                        state,
                        reason: (state == Fc::Void).then_some("not taken"),
                    }),
                )
            }
            _ => (None, None, None),
        };
        Ok(Shown {
            rehearsal: r.id,
            person: r.person,
            mode,
            why,
            situation: r.situation,
            choice: r.choice,
            forked_from: r.forked_from,
            forked_at: r.forked_at,
            ask,
            turns: shown,
            variations,
            resample,
            plan,
            take,
            forecasts,
            commits: COMMITS,
        })
    }

    /// One saved turn, checked against the gate now.
    pub fn saved_turn(&self, id: &str, n: u32, now: Time) -> Result<TurnShown> {
        self.show(id, now)?
            .turns
            .into_iter()
            .find(|t| t.n == n)
            .ok_or_else(|| Error::NotFound(format!("turn {n} of {id}")))
    }

    /// Fork a rehearsal from a turn: a new one holding its turns up to and including
    /// `from`, which replay from the cache, and then `draft` if given.
    pub fn fork(&self, id: &str, from: u32, draft: Option<&str>, now: Time) -> Result<Shown> {
        let r = self.rehearsal(id)?;
        let turns = tables::turns(self.db, id)?;
        if !turns.iter().any(|t| t.n == from) {
            return Err(Error::NotFound(format!("turn {from} of {id}")));
        }
        let mut n = 0u32;
        let fork = loop {
            let fork = format!("reh-{}", &digest(&(id, from, now, n))[..16]);
            if !tables::exists(self.db, &fork)? {
                break fork;
            }
            n += 1;
        };
        // The kept turns keep their frames and seeds; the turns after them draw from the
        // fork's own seed, so the fork diverges only after the turn it starts from.
        let seed = u64::from_str_radix(&digest(&(&fork, now))[..16], 16).unwrap_or(0);
        tables::insert(
            self.db,
            &Rehearsal {
                id: fork.clone(),
                seed,
                forked_from: Some(r.id.clone()),
                forked_at: Some(from),
                made_at: now,
                ..r
            },
        )?;
        tables::copy_prefix(self.db, id, &fork, from)?;
        match draft {
            Some(d) => self.turn(&fork, d, None, now),
            None => self.show(&fork, now),
        }
    }

    /// Re-run 20 samples for a turn, the last unless named, on new recorded seeds. Only
    /// through a current pass: otherwise it is refused and nothing is sampled.
    pub fn resample(&self, id: &str, turn: Option<u32>, now: Time) -> Result<Shown> {
        let r = self.rehearsal(id)?;
        let turns = tables::turns(self.db, id)?;
        let t = match turn {
            Some(n) => turns.iter().find(|t| t.n == n),
            None => turns.last(),
        }
        .ok_or_else(|| Error::NotFound(format!("a turn of {id} to re-run")))?;
        let gate = self.gate(&r.person, now)?;
        let (Some(pass), Some(voice)) = (gate.pass(), self.voice) else {
            return Err(Error::Refused(format!(
                "re-running samples needs a current pass: {}",
                if gate.open {
                    "no model is wired for persona replies".to_owned()
                } else {
                    gate.why()
                }
            )));
        };
        let next = tables::draws(self.db, id)?
            .iter()
            .filter(|d| d.n == t.n)
            .map(|d| d.draw + 1)
            .max()
            .unwrap_or(0);
        self.sample(&r, t, next, &pass, voice, now)?;
        self.show(id, now)
    }

    /// "Try a variation": a turn's draft, the last unless named, rewritten. Nothing is
    /// recorded until you send it as a turn.
    pub fn vary(&self, id: &str, variation: Variation, turn: Option<u32>) -> Result<Varied> {
        let r = self.rehearsal(id)?;
        let turns = tables::turns(self.db, id)?;
        let t = match turn {
            Some(n) => turns.iter().find(|t| t.n == n),
            None => turns.last(),
        }
        .ok_or_else(|| Error::NotFound(format!("a draft of {id} to vary")))?;
        let someone = self.someone(&r.person);
        Ok(vary(
            &t.draft,
            variation,
            r.person.as_str(),
            t.channel,
            someone.as_ref().map(|s| s.as_str()),
        ))
    }

    /// "Ask about" (Build 8): a question about a person, answered from their card as of
    /// `now` and the records behind it, with the rows it used. The same whether the gate
    /// is open or closed; no model is asked and nothing is written.
    pub fn ask(&self, person: &EntityId, question: &str, now: Time) -> Result<Asked> {
        if !self.world.entities.contains_key(person) {
            return Err(Error::Invalid(format!(
                "{person} is not in the world: ask about one of its people"
            )));
        }
        let name = crate::situations::display_name(self.db, self.world, person)?;
        ask::ask(self.db, person, &name, question, now)
    }

    /// Who to brief first: a person the world relates this one to, of the same kind.
    fn someone(&self, person: &EntityId) -> Option<EntityId> {
        let kind = &self.world.entities.get(person)?.kind;
        let same = |e: &EntityId| self.world.entities.get(e).is_some_and(|x| x.kind == *kind);
        self.world
            .relations
            .iter()
            .find(|r| r.from == *person && same(&r.to) && r.to != *person)
            .map(|r| r.to.clone())
            .or_else(|| {
                self.world
                    .relations
                    .iter()
                    .find(|r| r.to == *person && same(&r.from) && r.from != *person)
                    .map(|r| r.from.clone())
            })
    }
}

fn names(s: &Situation) -> String {
    s.choices
        .iter()
        .map(|c| c.choice.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The if-then offered after the last turn: built from the timing layer alone, so it
/// cannot imply a reaction the gate withholds. Offered while the choice may still be
/// taken, and once you took this choice, since 4.2 keeps a plan only with the choice you
/// took. `None` otherwise.
fn offer(
    person: &str,
    s: &Situation,
    choice: &ChoiceTemplateId,
    timing: &Timing,
    now: Time,
) -> Option<Offered> {
    let open = s.state.pending() && now <= s.deadline;
    let taken =
        s.state == State::Acted && s.taken.as_ref().and_then(|t| t.choice.as_ref()) == Some(choice);
    if !open && !taken {
        return None;
    }
    // The check-in is a suggested action at the end of the reply window.
    // A conditional median says nothing about when to send a reminder.
    let after = timing.window;
    let text = format!(
        "If {person} hasn’t replied, check in after {}.",
        span_words(after)
    );
    let ask = format!("Has {person} replied? If not, check in.");
    Some(Offered {
        situation: s.id.clone(),
        choice: choice.clone(),
        text,
        cue: Cue::After(after),
        ask,
        expires: now.plus(after).plus(Span(7 * 86_400)),
        basis: timing.summary.as_ref().map_or_else(
            || timing.basis.clone(),
            |summary| format!("{summary} · {}", timing.basis),
        ),
    })
}
