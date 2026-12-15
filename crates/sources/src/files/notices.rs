//! Mail layouts (issue #131): a pack's column mapping read over messages instead of a
//! file's rows, such as a code host's notice that a review was asked of you, read into
//! the work pack's `work/review_asked`.
//!
//! A layout with `mail:` names a pattern for some of a message's columns (`From`, `To`,
//! `Cc`, `Subject`, `Body`, `Automated`); a message that matches every one becomes the
//! layout's event, at the time it was sent, and the groups the patterns name are columns
//! the layout's entities, fields and key read, as are the columns it joins from them. A
//! message that does not match is left as it is. The
//! same message read by two routes, a mailbox and an agent's hand-off, reads the same
//! way, since only the message's own columns are read.
//!
//! Nothing here follows what a message says: a pattern either matches the text or it
//! does not.

use std::collections::BTreeMap;

use kernel::nouns::{Event, Value};
use regex::Regex;

use super::envelope::{Body, Mapped, Recipients};
use super::table::{Mapping, parts, row};
use super::{Context, Options};

/// The mail layouts of some packs, with their patterns ready to read.
#[derive(Clone, Debug, Default)]
pub struct Notices {
    layouts: Vec<Layout>,
}

#[derive(Clone, Debug)]
struct Layout {
    mapping: Mapping,
    patterns: Vec<(String, Regex)>,
}

impl Notices {
    /// The mail layouts among `mappings`; mappings for files are left out. A layout with
    /// a problem is refused with it.
    pub fn of(mappings: &[Mapping]) -> Result<Notices, Vec<String>> {
        let mut layouts = Vec::new();
        let mut problems = Vec::new();
        for m in mappings {
            let Some(patterns) = &m.mail else {
                continue;
            };
            let found = m.problems();
            if !found.is_empty() {
                problems.extend(found.into_iter().map(|p| format!("{}: {p}", m.source)));
                continue;
            }
            let patterns = patterns
                .iter()
                .map(|(column, pattern)| {
                    let re = Regex::new(pattern).expect("checked by Mapping::problems");
                    (column.clone(), re)
                })
                .collect();
            layouts.push(Layout {
                mapping: m.clone(),
                patterns,
            });
        }
        if problems.is_empty() {
            Ok(Notices { layouts })
        } else {
            Err(problems)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.layouts.is_empty()
    }

    /// The names of the layouts, in the order they read.
    pub fn names(&self) -> Vec<&str> {
        self.layouts
            .iter()
            .map(|l| l.mapping.source.as_str())
            .collect()
    }

    /// What one record reads into: for a message, the event of each layout it matches,
    /// with the layout's name. Nothing for any other record, a delete, or an erased one.
    pub fn read(&self, record: &Event) -> Vec<(String, Mapped)> {
        let Some(cells) = columns(record) else {
            return Vec::new();
        };
        let options = Options::default();
        let cx = Context {
            options: &options,
            sha256: "",
            fetched_at: record.at,
        };
        let mut out = Vec::new();
        for layout in &self.layouts {
            let mut row_cells = cells.clone();
            let matched = layout.patterns.iter().all(|(column, re)| {
                let text = cells.get(column).map(String::as_str).unwrap_or_default();
                let Some(found) = re.captures(text) else {
                    return false;
                };
                for name in re.capture_names().flatten() {
                    if let Some(m) = found.name(name) {
                        row_cells.insert(name.to_owned(), m.as_str().to_owned());
                    }
                }
                true
            });
            if !matched || !join(&layout.mapping, &mut row_cells) {
                continue;
            }
            let name = &layout.mapping.source;
            // A row that matches and still cannot be read, such as one whose group for
            // an entity is empty, is left out as a message that does not match.
            if let Ok(read) = row(name, 0, &row_cells, &layout.mapping, "UTC", &cx)
                && let Body::Mapped(mapped) = read.body
            {
                out.push((name.clone(), mapped));
            }
        }
        out
    }
}

/// Add the columns a layout joins from others, such as `storage/atlas!42` from a project
/// and a number. False when one of those is empty.
fn join(mapping: &Mapping, cells: &mut BTreeMap<String, String>) -> bool {
    for (name, form) in &mapping.join {
        let mut made = form.clone();
        for part in parts(form) {
            match cells.get(part).filter(|v| !v.is_empty()) {
                Some(value) => made = made.replace(&format!("{{{part}}}"), value),
                None => return false,
            }
        }
        cells.insert(name.clone(), made);
    }
    true
}

/// A message record's columns as a mail layout reads them; `None` for any other record.
/// `To` and `Cc` are the addresses, joined by `, `; `Date` is when it was sent;
/// `Automated` is why it is marked as a machine's, and empty for a person's.
pub fn columns(record: &Event) -> Option<BTreeMap<String, String>> {
    if record.kind.as_str() != "message" || record.deleted || record.erased {
        return None;
    }
    let text = |name: &str| {
        record
            .fields
            .get(name)
            .and_then(Value::as_text)
            .unwrap_or_default()
            .to_owned()
    };
    let recipients: Recipients = record
        .fields
        .get("recipients")
        .and_then(Value::as_text)
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    Some(BTreeMap::from([
        ("From".to_owned(), text("sender_id")),
        ("To".to_owned(), recipients.to.join(", ")),
        ("Cc".to_owned(), recipients.cc.join(", ")),
        ("Subject".to_owned(), text("subject")),
        ("Body".to_owned(), text("body_text")),
        ("Date".to_owned(), record.at.to_string()),
        (
            "Automated".to_owned(),
            match record.fields.get("automated") {
                Some(Value::Bool(true)) => text("automated_by"),
                _ => String::new(),
            },
        ),
    ]))
}
