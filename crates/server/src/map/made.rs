//! What somebody made, and what others made about a thing: pages, changes and tickets that a
//! source handed in with their author. Each comes with where it is kept and its own address,
//! so a card says what somebody does beyond their messages to you.

use kernel::nouns::{Event, Value};
use kernel::schema::records::DOCUMENT;
use serde::Serialize;

use super::detail::{excerpt, text};
use super::join::Part;
use super::{Model, took_place};
use crate::Shared;

/// How many a card lists.
const LISTED: usize = 6;
/// What a source calls a directory's entry for somebody. It is about them, and no work.
const PROFILE: &str = "profile";
const PROFILED: usize = 400;

#[derive(Debug, PartialEq, Serialize)]
pub struct Made {
    /// "Merge request", in the words of the source.
    pub what: String,
    pub title: String,
    /// The repository, the folder or the space it is in.
    pub container: String,
    pub state: String,
    /// Its own address, when that is one a browser opens.
    pub link: Option<String>,
    /// Who made it, on the card of a thing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub at: String,
    pub source: String,
    pub record: String,
}

/// The newest few of `total`.
#[derive(Debug, PartialEq, Serialize)]
pub struct Work {
    pub total: usize,
    pub items: Vec<Made>,
}

/// What a directory says of somebody.
#[derive(Debug, PartialEq, Serialize)]
pub struct Profile {
    pub text: String,
    pub at: String,
    pub source: String,
    pub record: String,
}

fn source(e: &Event) -> String {
    intake::sources(e).into_iter().next().unwrap_or_default()
}

impl<'a> Model<'a> {
    /// The documents with an author that have to do with `id`, newest first: those that are
    /// `theirs`, or those that name it.
    fn authored(&self, s: &Shared, id: &str, theirs: bool) -> Vec<&'a Event> {
        let rows = self.records.iter().zip(&self.parties);
        let mut found: Vec<&Event> = rows
            .filter(|(e, _)| e.kind.as_str() == DOCUMENT && e.at <= s.now())
            .filter(|(e, parties)| match parties.get(id) {
                Some(Part::Made) => true,
                Some(_) => !theirs && privacy::author(e).is_some(),
                None => false,
            })
            .map(|(e, _)| e)
            .collect();
        found.sort_by_key(|e| std::cmp::Reverse(took_place(e)));
        found
    }

    pub fn work(&self, s: &Shared, id: &str, theirs: bool) -> Work {
        let mut all = self.authored(s, id, theirs);
        all.retain(|e| !text(e, "what").eq_ignore_ascii_case(PROFILE));
        let items = all.iter().take(LISTED).map(|e| {
            let what = text(e, "what");
            let link = text(e, "link");
            Made {
                what: super::detail::sentence(if what.is_empty() { "document" } else { what }),
                title: excerpt(text(e, "title"), 160),
                container: excerpt(text(e, "container"), 100),
                state: excerpt(text(e, "status"), 40),
                link: ["https://", "http://"]
                    .iter()
                    .any(|scheme| link.starts_with(scheme))
                    .then(|| link.to_owned()),
                by: (!theirs).then(|| self.author_name(e)),
                at: e.at.to_string(),
                source: source(e),
                record: e.id.to_string(),
            }
        });
        Work {
            items: items.collect(),
            total: all.len(),
        }
    }

    /// The newest entry of a directory on them.
    pub fn profile(&self, s: &Shared, id: &str) -> Option<Profile> {
        let e = self
            .authored(s, id, true)
            .into_iter()
            .find(|e| text(e, "what").eq_ignore_ascii_case(PROFILE))?;
        Some(Profile {
            text: excerpt(text(e, "body_text"), PROFILED),
            at: e.at.to_string(),
            source: source(e),
            record: e.id.to_string(),
        })
    }

    fn made_by(&self, e: &Event) -> Option<&'a str> {
        let n = *self.ids.get(e.id.as_str())?;
        let mut parties = self.parties[n].iter();
        parties
            .find(|(_, part)| **part == Part::Made)
            .map(|(id, _)| *id)
    }

    /// The name on their card or, without one, the name the source gives.
    fn author_name(&self, e: &Event) -> String {
        let card = self.made_by(e);
        let node = card.and_then(|id| self.map.nodes.iter().find(|n| n.id == id));
        if let Some(node) = node {
            return node.name.clone();
        }
        let given = text(e, "sender_name");
        match given.is_empty() {
            _ if e.fields.get("is_from_self") == Some(&Value::Bool(true)) => "You".into(),
            true => privacy::author(e).unwrap_or_default(),
            false => given.to_owned(),
        }
    }
}
