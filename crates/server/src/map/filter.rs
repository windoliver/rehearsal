//! Which links are asked for (issue 168): by how they are known, their strength, their
//! kind and one entity they touch. The screen, the CLI and the agent tools share this
//! rule. On the map it marks what is drawn. Every count, score and place stays as it is,
//! and nothing that runs a simulation reads it.

use anyhow::{Result, ensure};
use intake::Intake;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Known, Model, rank};

/// The least strength a link may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Weak,
    Medium,
    Strong,
}

/// One or more ways a link is known, written with commas between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Knowns(Vec<Known>);

impl TryFrom<String> for Knowns {
    type Error = String;

    fn try_from(text: String) -> Result<Knowns, String> {
        let one = |word: &str| serde_json::from_value(json!(word.trim())).ok();
        let all: Option<Vec<Known>> = text.split(',').map(one).collect();
        all.map(Knowns)
            .ok_or_else(|| "`known` is confirmed, observed or assumed, with commas between".into())
    }
}

impl From<Knowns> for String {
    fn from(k: Knowns) -> String {
        let word = |k: &Known| json!(k).as_str().unwrap_or_default().to_owned();
        k.0.iter().map(word).collect::<Vec<_>>().join(",")
    }
}

/// With nothing set, every link passes.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    pub known: Option<Knowns>,
    /// A confirmed or assumed link with no stated strength counts as strong, as it does in
    /// the score. One seen only in records has none, and does not pass.
    pub strength: Option<Strength>,
    /// A kind of link, in words.
    pub relation: Option<String>,
    /// The id of an entity at either end.
    pub touches: Option<String>,
}

/// The fields of an address, in order.
pub(crate) fn fields(query: Option<&str>) -> Result<Vec<(String, String)>> {
    let page = format!("http://127.0.0.1/?{}", query.unwrap_or_default());
    Ok(reqwest::Url::parse(&page)?
        .query_pairs()
        .into_owned()
        .collect())
}

pub(super) fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.to_lowercase()
}

impl Filter {
    /// The filter in an address.
    pub(crate) fn of(query: Option<&str>) -> Result<Filter> {
        Self::of_fields(fields(query)?)
    }

    /// The filter in the address of one page of a list, which also says the page.
    pub(crate) fn of_page(query: Option<&str>) -> Result<Filter> {
        let fields = fields(query)?
            .into_iter()
            .filter(|(name, _)| name != "page");
        Self::of_fields(fields.collect())
    }

    fn of_fields(fields: Vec<(String, String)>) -> Result<Filter> {
        let mut filter = serde_json::Map::new();
        for (name, value) in fields {
            ensure!(!value.trim().is_empty(), "Give `{name}` a value");
            ensure!(
                filter.insert(name.clone(), json!(value)).is_none(),
                "Give `{name}` once"
            );
        }
        Ok(serde_json::from_value(Value::Object(filter))?)
    }

    pub(super) fn keeps(
        &self,
        ends: [&str; 2],
        known: Known,
        relation: &str,
        strength: Option<&str>,
    ) -> bool {
        self.known.as_ref().is_none_or(|k| k.0.contains(&known))
            && self.relation.as_ref().is_none_or(|r| same(r, relation))
            && self.touches.as_ref().is_none_or(|t| ends.contains(&&**t))
            && self.strength.is_none_or(|least| {
                let least = match least {
                    Strength::Weak => "weak",
                    Strength::Medium => "medium",
                    Strength::Strong => "strong",
                };
                known != Known::Observed && rank::weight(strength) >= rank::weight(Some(least))
            })
    }
}

impl Model<'_> {
    /// Mark the links the filter keeps, and count the rest. Nothing else changes.
    pub(crate) fn draw(&mut self, i: &Intake<'_>, mut filter: Filter) {
        // An entity merged into another is that one on the map.
        if let Some(root) = filter.touches.as_ref().and_then(|id| i.merged.get(id)) {
            filter.touches = Some(root.clone());
        }
        let mut hidden = 0;
        for l in &mut self.map.links {
            let ends = [l.from.as_str(), l.to.as_str()];
            l.drawn = filter.keeps(ends, l.known, &l.kind, l.strength.as_deref());
            hidden += usize::from(!l.drawn);
        }
        for (a, b) in &self.unlisted {
            let (kind, _) = self.shown(a, b);
            hidden += usize::from(!filter.keeps([a, b], Known::Observed, kind, None));
        }
        self.map.hidden = hidden;
        self.filter = filter;
    }
}
