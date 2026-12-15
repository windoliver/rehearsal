//! Open items shared by the Entity card and `context` (design §11, §15, #67).
//! 3.4 supplies the base card and the access decision. 4.4 registers the reader
//! in the binary's module list. Neither package depends on the other's code.

use axum::http::Uri;
use kernel::api::StoreError;
use kernel::nouns::EntityId;
use store::Db;

use crate::views::Figure;

/// One promise between you and the named entity, in the reader's display order.
/// The reader maps its lifecycle to these display states and never confirms items.
pub struct Item {
    pub entity: EntityId,
    pub owner: Owner,
    pub state: State,
    pub sentence: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    You,
    Them,
    Unnamed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Maybe,
    Closed,
}

/// The server resolves this from the entity's sources before loading any text.
/// For restricted sources use the server's own Entity page URL.
pub enum Access {
    Text,
    LocalOnly(Uri),
}

/// A single slot, so two packages cannot each contribute the same section.
#[derive(Clone, Copy)]
pub enum ContextItems {
    Absent,
    Registered(fn(&Db, &EntityId) -> Result<Vec<Item>, StoreError>),
}

impl ContextItems {
    /// Append these figures to the Entity card's existing “Between you” panel.
    /// Each direction has one label, even when it covers several promises.
    pub fn between(self, db: &Db, entity: &EntityId) -> Result<Vec<Figure>, StoreError> {
        let figure = |(label, said): (&str, String)| Figure {
            label: label.into(),
            value: said.into(),
        };
        Ok(self.owed(db, entity)?.into_iter().map(figure).collect())
    }

    fn owed(self, db: &Db, entity: &EntityId) -> Result<Vec<(&'static str, String)>, StoreError> {
        let Self::Registered(read) = self else {
            return Ok(Vec::new());
        };
        let mut outgoing = Vec::new();
        let mut incoming = Vec::new();
        for item in read(db, entity)? {
            if item.entity != *entity || item.state != State::Open {
                continue;
            }
            match item.owner {
                Owner::You => outgoing.push(item.sentence),
                Owner::Them => incoming.push(item.sentence),
                Owner::Unnamed => continue,
            }
        }
        Ok([("You owe", outgoing), ("Owed to you", incoming)]
            .into_iter()
            .filter(|(_, sentences)| !sentences.is_empty())
            .map(|(label, sentences)| (label, sentences.join(" · ")))
            .collect())
    }

    /// Render the whole reply on the server. The base card is lazy so a local-only
    /// request cannot disclose either part, even through a reader's error message.
    pub fn context(
        self,
        db: &Db,
        entity: &EntityId,
        access: Access,
        base_card: impl FnOnce() -> Result<String, StoreError>,
    ) -> Result<String, StoreError> {
        if let Access::LocalOnly(link) = access {
            return Ok(link.to_string());
        }
        let mut text = base_card()?;
        for (label, said) in self.owed(db, entity)? {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(label);
            text.push_str("  ");
            text.push_str(&said);
        }
        Ok(text)
    }
}
