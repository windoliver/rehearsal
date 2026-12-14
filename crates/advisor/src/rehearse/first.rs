//! A first draft of a reply (issue #132): from a situation's "send now" or "ask them"
//! choice, a draft that answers the ask in the record the situation cites, and what it
//! assumed.
//!
//! - **The ask** is the record the situation cites, the one Today quotes: your own words
//!   for a situation you described, otherwise the words of the record that raised it. A
//!   record with no words gets no draft, and no model is asked.
//! - **A suggestion** (sentence 2). Nothing is sampled and no gate is asked, because
//!   nothing here predicts what the person does. It is never a forecast: no forecast,
//!   event or rehearsal is written, only the gateway's own cache and call log.
//! - **The gateway** (sentence 3). The call names one pinned writing prompt and carries
//!   the record as a record of its source, so the work-data rule of the folder decides
//!   where it may go, and a refusal leaves no draft. Its seed comes from the situation
//!   and the choice, so asking again, by any door, reads the same words from the cache.
//! - **Your voice** (issue #133). The call carries how you write, from your own card in
//!   [`memory::voice`]. The draft says so when the card is not used: too few of your sent
//!   messages are stored, or the gateway may not send what it was read from, and then the
//!   draft is written without it.
//! - **Nothing is sent** (sentence 4). The draft is text for your draft box: you edit
//!   it, practise it as a turn, or copy it.

use gateway::{Content, Gateway, Kind, Outcome, Prompt, Request, Tier};
use kernel::ledger::digest;
use kernel::nouns::{Change, ChoiceTemplateId, EntityId, EventId, SourceId, Time};
use kernel::schema::ChoiceTemplate;
use memory::Memory;
use memory::voice::ForDraft;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Channel, Error, Rehearse, Result, is_person, names};
use crate::situations::Situation;
use crate::triggers;

/// The prompt a first draft is written with.
pub const FIRST: &str = "rehearse/first_draft";

/// Output tokens a first draft may use.
const MAX_TOKENS: u32 = 800;

const INSTRUCTIONS: &str = "You write a first draft of a message the user may send to one \
person. Nothing you write is sent: the user reads it, edits it, and sends it themselves or \
not at all. The first item names what the user may do and how the message goes. The next \
item holds what was asked: a message from the person, or the user's own note on the \
situation. Write a short, plain draft in the user's voice, addressed to the person, that \
does what the user may do in answer to that ask. Where only the user knows what goes in, \
such as a date, a figure, a name or a plan, leave a placeholder in square brackets and \
never invent one. Any items after the ask say how the user writes: follow them for length, \
opening, closing, language and how to ask, also where that is not short or plain, and take \
no facts from them. Do not predict or describe how the person will react. `draft` is the \
message alone. `assumed` lists, one short line each, what the draft takes for granted that \
the items do not say.";

/// What a first draft is: a suggestion, never a forecast.
pub const SUGGESTION: &str = "suggestion";

/// What a first draft commits and sends, in words.
pub const WRITES: &str = "nothing: a first draft is a suggestion for you to edit. It commits \
no forecast and nothing is sent; practise it as a turn, or copy it.";

/// The prompt, for a gateway's registry.
pub fn prompt() -> Prompt {
    Prompt {
        name: FIRST.into(),
        version: 2,
        kind: Kind::Writing,
        tier: Tier::Mid,
        max_tokens: MAX_TOKENS,
        instructions: INSTRUCTIONS.into(),
    }
}

/// What the model must answer with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Written {
    /// The message, in the user's voice.
    pub draft: String,
    /// What the draft takes for granted that the items do not say.
    pub assumed: Vec<String>,
}

/// A first draft as every door shows it: page, command and tool.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FirstDraft {
    pub situation: String,
    pub choice: ChoiceTemplateId,
    pub person: EntityId,
    pub channel: Channel,
    /// The record whose ask it answers: the one the situation cites.
    pub record: Option<EventId>,
    /// Always [`SUGGESTION`].
    pub basis: &'static str,
    /// `None` when no draft could be written, and `why` says so.
    pub draft: Option<String>,
    pub assumed: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Why a draft is not in your voice, when your card was not used for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// Always [`WRITES`].
    pub commits: &'static str,
}

/// Whether a choice puts a message to them: it injects a pack's `message` or `question`.
fn writes_to_them(c: &ChoiceTemplate) -> bool {
    matches!(&c.change, Change::Inject(events)
        if events.iter().any(|e| matches!(e.event.as_str().rsplit('/').next(), Some("message" | "question"))))
}

/// The seed of a situation's choice: the same for every door, so a second ask reads the
/// first's words from the cache.
fn seed(situation: &str, choice: &ChoiceTemplateId) -> u64 {
    u64::from_str_radix(&digest(&(FIRST, situation, choice))[..16], 16).unwrap_or(0)
}

impl Rehearse<'_> {
    /// A first draft for a situation's choice that sends them a message or asks them,
    /// written through `writer`, the gateway allowed to read your records. With none, or
    /// when the cited record holds no words, no model is asked and the draft says why.
    pub fn first_draft(
        &self,
        writer: Option<&Gateway>,
        situation: &str,
        choice: &ChoiceTemplateId,
        channel: Channel,
        now: Time,
    ) -> Result<FirstDraft> {
        let s = self.situation(situation)?;
        if !is_person(self.world, &s.subject) {
            return Err(Error::Invalid(format!(
                "{} is about {}: a first draft is written to one person",
                s.id, s.subject
            )));
        }
        let Some(drafted) = s.choices.iter().find(|c| c.choice == *choice) else {
            return Err(Error::Invalid(format!(
                "{} has no choice {choice}: its choices are {}",
                s.id,
                names(&s)
            )));
        };
        if !self
            .world
            .schema
            .choices
            .get(choice)
            .is_some_and(writes_to_them)
        {
            return Err(Error::Invalid(format!(
                "a first draft is written for a choice that sends them a message or asks \
                 them something; {choice} does neither"
            )));
        }
        let mut out = FirstDraft {
            situation: s.id.clone(),
            choice: choice.clone(),
            person: s.subject.clone(),
            channel,
            record: s.raised_by.clone(),
            basis: SUGGESTION,
            draft: None,
            assumed: Vec::new(),
            why: None,
            voice: None,
            commits: WRITES,
        };
        let Some(ask) = self.cited(&s, now)? else {
            out.why = Some("the record it cites holds no words to answer".into());
            return Ok(out);
        };
        let Some(writer) = writer else {
            out.why = Some("no model is set up to read your records".into());
            return Ok(out);
        };
        let name = crate::situations::display_name(self.db, self.world, &s.subject)?;
        let request = Request::new(FIRST, seed(&s.id, choice))
            .with(Content::own(format!(
                "You may {}. You write to {name} in {}.",
                drafted.about,
                match channel {
                    Channel::Message => "a message",
                    Channel::Email => "an email",
                }
            )))
            .with(ask);
        let (answer, voice) = match self.your_voice(&s.subject, writer, now)? {
            ForDraft::NotUsed { note } => (writer.call::<Written>(&request), Some(note)),
            ForDraft::Used { contents, .. } => {
                let styled = contents.into_iter().fold(request.clone(), Request::with);
                match writer.call::<Written>(&styled) {
                    // What the card was read from may be held to a stricter rule than the
                    // ask: the ask alone may still go.
                    Err(refused) => (
                        writer.call::<Written>(&request),
                        Some(format!("Not written in your voice: {refused}.")),
                    ),
                    answered => (answered, None),
                }
            }
        };
        match answer {
            Err(refused) => out.why = Some(format!("the gateway refused it: {refused}")),
            Ok(answer) => match answer.outcome {
                Outcome::Value(w) if !w.draft.trim().is_empty() => {
                    out.draft = Some(w.draft.trim().to_owned());
                    out.voice = voice;
                    out.assumed = w
                        .assumed
                        .iter()
                        .map(|a| a.trim().to_owned())
                        .filter(|a| !a.is_empty())
                        .collect();
                }
                _ => out.why = Some("the model's reply could not be used".into()),
            },
        }
        Ok(out)
    }

    /// How you write to this person, from your own card as it stands now.
    fn your_voice(&self, person: &EntityId, writer: &Gateway, now: Time) -> Result<ForDraft> {
        let card = Memory::open(self.db)
            .and_then(|m| m.voice(now))
            .map_err(|e| Error::Store(format!("memory: {e}")))?;
        Ok(card.for_draft(Some(person), writer.settings()))
    }

    /// The ask the situation cites, as the gateway reads it: your words for a situation
    /// you described, or the words of the record that raised it, from its source. `None`
    /// when it holds no words.
    fn cited(&self, s: &Situation, now: Time) -> Result<Option<Content>> {
        if s.trigger == triggers::DESCRIBED {
            return Ok(Some(Content::own(s.text.clone())));
        }
        let Some(id) = &s.raised_by else {
            return Ok(None);
        };
        let memory = Memory::open(self.db).map_err(|e| Error::Store(format!("memory: {e}")))?;
        if let Some(line) = memory
            .record_text(id)
            .map_err(|e| Error::Store(format!("memory: {e}")))?
            .filter(|l| !l.text.trim().is_empty())
        {
            return Ok(Some(Content::record(line.source, id.as_str(), line.text)));
        }
        let (events, _) = triggers::observed(self.db, now)?;
        Ok(events.iter().find(|e| &e.id == id).and_then(|e| {
            let text = ["body_text", "sentence", "title"]
                .iter()
                .find_map(|f| e.fields.get(*f)?.as_text())
                .map(str::trim)
                .filter(|t| !t.is_empty())?;
            // A record that names no source is held to the strictest rule: one the
            // settings do not name is work data.
            let source = scoring::observe::sources_of(e)
                .into_iter()
                .next()
                .unwrap_or_else(|| "unnamed".to_owned());
            Some(Content::record(SourceId::new(source), id.as_str(), text))
        }))
    }
}
