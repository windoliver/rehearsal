//! The persona a rehearsal speaks through when a pass allows it (Build 1): one pinned
//! prompt, the person's card as text derived from records, the conversation so far, and
//! your draft. The model says what they reply and the stance it takes toward what you
//! asked, 1 to 5, the people pack's stance scale. Nothing else: no time, no action, no
//! field. Timing is the timing layer's, in code.
//!
//! What a rehearsal is wired to comes through a [`Wire`]: the set-up persona replies are
//! made with (the same one the fidelity gate of package 3.5 checks), the gateway with
//! [`PROMPT`] registered, and each person's card. [`Unwired`] wires nothing: every
//! rehearsal is practice, and no persona call is made.

use gateway::{Content, Gateway, Kind, Label, Prompt, Registry, RegistryError, Tier};
use kernel::nouns::{EntityId, Time};
use learn::fidelity::Setup;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use store::Db;

/// The persona prompt of a rehearsal turn.
pub const PROMPT: &str = "rehearse/reply";

/// Output tokens a reply may use.
const MAX_TOKENS: u32 = 400;

const INSTRUCTIONS: &str = "You voice one person in a rehearsal of a conversation. Nothing \
you write is sent to anyone. The first item describes situations they were in and what \
they did then, drawn from their own records. Then come the messages of this conversation \
so far, and last the message they have just received. Write the reply they would send, in \
their own words, and the stance it takes toward what was asked: 1 refuses or argues \
against it, 2 doubts it or sets a condition that blocks it, 3 neither: asks something back \
or only acknowledges, 4 leans toward it with a small condition, 5 agrees or does what was \
asked. Do not describe their character, feelings or sincerity. `says` is their reply. \
`stance` is one whole number from 1 to 5.";

/// The prompt, for a gateway's registry.
pub fn prompt() -> Prompt {
    Prompt {
        name: PROMPT.into(),
        version: 1,
        kind: Kind::Persona,
        tier: Tier::Small,
        max_tokens: MAX_TOKENS,
        instructions: INSTRUCTIONS.into(),
    }
}

/// Register rehearsal's prompts and pin them: the persona reply and the first draft, with
/// and without guidance to follow.
pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    for p in [
        prompt(),
        super::first::prompt(),
        super::first::guided_prompt(),
    ] {
        let (name, version) = (p.name.clone(), p.version);
        registry.add(p)?;
        registry.pin(&name, version)?;
    }
    Ok(())
}

/// What a persona reply must be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    /// Their reply, in their own words.
    pub says: String,
    /// From 1, against what was asked, to 5, for it.
    #[schemars(range(min = 1, max = 5))]
    pub stance: u8,
}

/// The stances a reply may take, with what each means: the people pack's stance scale.
pub const STANCES: [(u8, &str); 5] = [
    (1, "refuses, or argues against it"),
    (2, "doubts it, or sets a condition that blocks it"),
    (3, "neither: asks something back, or only acknowledges"),
    (4, "leans toward it, with a small condition"),
    (5, "agrees, or does what was asked"),
];

/// What a stance means.
pub fn means(stance: u8) -> &'static str {
    STANCES
        .iter()
        .find(|(s, _)| *s == stance)
        .map_or("not on the scale", |(_, m)| m)
}

/// A person's card as the persona reads it: text derived from their records, and the
/// label of those records, so it goes only where they may.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub text: String,
    pub label: Label,
}

impl Card {
    pub fn content(&self) -> Content {
        Content::derived(self.text.clone(), &self.label)
    }
}

/// What persona replies are made with.
pub trait Voice {
    /// The set-up persona replies are made with now: the model and the prompt set. The
    /// fidelity gate is asked under it, so a change closes every gate at once. `None`
    /// when none is wired.
    fn setup(&self) -> Option<Setup>;
    /// The gateway, with [`PROMPT`] registered.
    fn gateway(&self) -> &Gateway;
    /// The person's card as it stood before `frame`. `None` if none can be had. An
    /// error says what could not be read and carries no text from your records.
    fn card(&self, person: &EntityId, frame: Time) -> Result<Option<Card>, String>;
}

/// What a data folder's rehearsals are wired to.
pub trait Wire {
    /// The voice, or `None` while nothing is wired.
    fn voice(db: &Db) -> Option<Box<dyn Voice + '_>>;
    /// The gateway a first draft is written through: one allowed to read your records,
    /// with the rehearsal prompts [registered](register). `None` while none is set up:
    /// then no first draft is written.
    fn writer(_db: &Db) -> Option<Gateway> {
        None
    }
}

/// No set-up, no model: every rehearsal is practice.
pub struct Unwired;

impl Wire for Unwired {
    fn voice(_: &Db) -> Option<Box<dyn Voice + '_>> {
        None
    }
}
