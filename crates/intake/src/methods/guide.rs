//! One reading of the visible text for local extraction, agent citations and revisions.
//! The original document stays intact in Observed. No links or resources are loaded.
use ego_tree::iter::Edge;
use pulldown_cmark::{Event, Options, Parser, html};
use scraper::{Html, Node};
use std::collections::{BTreeMap, BTreeSet};

/// What a line of a section is to drafting without an agent. An agent may cite any line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Role {
    #[default]
    Text,
    /// An item of a list.
    Item,
    /// Words that point to or name guidance without giving any: a link such as a contents
    /// entry or "Next chapter", the summary of a disclosure, or a short label such as
    /// "Remember" or "Chapter 2".
    Label,
}

#[derive(Default)]
pub(super) struct Section {
    pub chapter: Option<String>,
    pub section: Option<String>,
    /// The headings above the text, the chapter first.
    pub path: Vec<String>,
    /// One block of the page on each line.
    pub text: String,
    /// The role of each line of `text`.
    pub roles: Vec<Role>,
    /// A page before the guide's chapters, such as its contents, a gallery or research
    /// notes.
    pub front: bool,
}

impl Section {
    pub fn quiz(&self) -> bool {
        self.chapter.iter().chain(&self.section).any(|title| {
            let lower = title.to_lowercase();
            [
                "quiz",
                "self-check",
                "self check",
                "knowledge check",
                "check yourself",
                "test yourself",
            ]
            .iter()
            .any(|tag| lower.contains(tag))
        })
    }

    /// A section that says how to do something, whose list items are its steps.
    pub fn procedure(&self) -> bool {
        self.section.as_ref().is_some_and(|title| {
            let lower = title.to_lowercase();
            ["how to", "steps", "what to do"]
                .iter()
                .any(|tag| lower.contains(tag))
        })
    }

    pub fn lines(&self) -> impl Iterator<Item = (Role, &str)> {
        self.roles.iter().copied().zip(self.text.lines())
    }
}

fn document(text: &str) -> Html {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim_start().starts_with('<') {
        return Html::parse_document(text);
    }
    let mut rendered = String::new();
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    // A plain-text guide often puts one point on each line.
    let events = Parser::new_ext(text, options).map(|event| match event {
        Event::SoftBreak => Event::HardBreak,
        other => other,
    });
    html::push_html(&mut rendered, events);
    Html::parse_document(&rendered)
}

/// A heading (level 1 to 6) or a block of text (level 0), its words joined by single spaces.
struct Block {
    level: u8,
    role: Role,
    words: String,
}

/// Reads the visible text into blocks, as a reader sees them on the page.
#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    line: String,
    level: u8,
    /// Open links and summaries, and open list items.
    links: usize,
    items: usize,
    /// The line so far has words outside links and summaries, and words in a list item.
    plain: bool,
    item: bool,
    /// An inline element opened or closed since the last words.
    edge: bool,
}

impl Reader {
    fn flush(&mut self, split: bool) {
        let words = self.line.split_whitespace().collect::<Vec<_>>().join(" ");
        self.line.clear();
        let (plain, item) = (
            std::mem::take(&mut self.plain),
            std::mem::take(&mut self.item),
        );
        if words.is_empty() {
            return;
        }
        let short = words.split(' ').count() <= 3;
        let sentence = words.ends_with(['.', '!', '?']);
        let role = if !plain || (short && (split || (!item && !sentence))) {
            Role::Label
        } else if item {
            Role::Item
        } else {
            Role::Text
        };
        let level = self.level;
        self.blocks.push(Block { level, role, words });
    }

    fn words(&mut self, text: &str) {
        let edge = std::mem::take(&mut self.edge);
        // A page can set a label apart by its style alone, as in
        // <span>Remember</span><b>Name an owner.</b>. Where words would run into the next
        // capitalised word, the label is a block of its own. A heading only gets a space.
        if edge
            && self.line.ends_with(|c: char| !c.is_whitespace())
            && text.starts_with(char::is_uppercase)
        {
            if self.level > 0 {
                self.line.push(' ');
            } else {
                self.flush(true);
            }
        }
        self.line.push_str(text);
        if !text.trim().is_empty() {
            self.plain |= self.links == 0;
            self.item |= self.items > 0;
        }
    }
}

fn blocks(text: &str) -> Vec<Block> {
    let mut r = Reader::default();
    let mut hidden = None;
    for edge in document(text).tree.root().traverse() {
        let (node, opening) = match edge {
            Edge::Open(node) => (node, true),
            Edge::Close(node) => (node, false),
        };
        if let Some(id) = hidden {
            if node.id() == id {
                hidden = None;
            }
            continue;
        }
        match node.value() {
            Node::Text(t) if opening => r.words(t),
            Node::Element(e) => match e.name() {
                "head" | "script" | "style" | "nav" | "noscript" | "template" | "svg" => {
                    hidden = Some(node.id());
                }
                _ if e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") => {
                    hidden = Some(node.id());
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    r.flush(false);
                    r.level = if opening {
                        e.name().as_bytes()[1] - b'0'
                    } else {
                        0
                    };
                }
                "p" | "div" | "br" | "hr" | "section" | "article" | "header" | "footer"
                | "main" | "aside" | "pre" | "blockquote" | "dt" | "dd" | "tr" | "td" | "th"
                | "figure" | "figcaption" | "details" | "ul" | "ol" | "dl" | "table" | "form" => {
                    r.flush(false)
                }
                "li" => {
                    r.flush(false);
                    r.items = if opening { r.items + 1 } else { r.items - 1 };
                }
                // Words that only a link holds are labels, and so is the summary that opens
                // a disclosure. A heading in a summary is still a heading.
                "a" | "summary" => {
                    if e.name() == "summary" {
                        r.flush(false);
                    }
                    r.edge = true;
                    r.links = if opening { r.links + 1 } else { r.links - 1 };
                }
                _ => r.edge = true,
            },
            _ => {}
        }
    }
    r.flush(false);
    r.blocks
}

/// The top heading that names the whole guide instead of a chapter: where it is, and the
/// level of the chapters under it. A page can have other headings beside its title, such
/// as a menu, so the title is the one over nearly every lower heading, two levels of them.
fn title(blocks: &[Block], top: u8) -> Option<(usize, u8)> {
    let headings: Vec<(usize, u8)> = blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.level > 0)
        .map(|(n, b)| (n, b.level))
        .collect();
    let lower = headings.iter().filter(|(_, level)| *level > top).count();
    headings
        .chunk_by(|_, (_, next)| *next > top)
        .filter(|under| under[0].1 == top && (under.len() - 1) * 10 >= lower * 9)
        .find_map(|under| {
            let chapters = under[1..].iter().map(|(_, level)| *level).min()?;
            let deeper = under[1..].iter().any(|(_, level)| *level > chapters);
            deeper.then_some((under[0].0, chapters))
        })
}

pub(super) fn sections(text: &str) -> Vec<Section> {
    let blocks = blocks(text);
    let levels = blocks.iter().map(|b| b.level);
    let top = levels.filter(|level| *level > 0).min().unwrap_or(1);
    let title = title(&blocks, top);
    let mut chapter_level = top as usize;
    let mut path: Vec<(usize, String)> = Vec::new();
    let mut sections = Vec::new();
    let mut current = Section::default();
    for (n, Block { level, role, words }) in blocks.into_iter().enumerate() {
        if level == 0 {
            if !current.text.is_empty() {
                current.text.push('\n');
            }
            current.text.push_str(&words);
            current.roles.push(role);
            continue;
        }
        if !current.text.is_empty() {
            sections.push(std::mem::take(&mut current));
        }
        if level == top {
            let of_title = title.filter(|(at, _)| *at == n);
            chapter_level = of_title.map_or(top, |(_, chapters)| chapters) as usize;
        }
        let level = level as usize;
        path.retain(|(l, _)| *l < level && level > chapter_level);
        path.push((level, words));
        current.path = path.iter().map(|(_, title)| title.clone()).collect();
        current.chapter = Some(current.path[0].clone());
        current.section = (path.len() > 1).then(|| current.path[1..].join(" / "));
    }
    if !current.text.is_empty() {
        sections.push(current);
    }
    front_matter(&mut sections);
    sections
}

/// A guide whose chapters repeat the same sections, such as "The idea" or "How to do it"
/// in three chapters or more, can open with pages of another shape: its contents, a
/// gallery, research notes. Those pages come before the first chapter with a repeated
/// section, and are not drafted without an agent.
fn front_matter(sections: &mut [Section]) {
    let mut chapters: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for s in sections.iter() {
        for heading in s.path.iter().skip(1) {
            chapters.entry(heading).or_default().insert(&s.path[0]);
        }
    }
    let repeated = |s: &Section| {
        s.path
            .iter()
            .skip(1)
            .any(|h| chapters[h.as_str()].len() >= 3)
    };
    let Some(at) = sections.iter().position(repeated) else {
        return;
    };
    let chapter = sections[at].chapter.clone();
    for s in &mut sections[..at] {
        s.front = s.chapter != chapter;
    }
}

/// The sections in `of`, in the order they take a turn: one from each chapter, then a
/// second from each, and the same for the headings inside a chapter. Wherever drafting
/// stops, it has been to as many headings as it could.
pub(super) fn turns(sections: &[&Section], of: &[usize], depth: usize) -> Vec<usize> {
    let heading = |n: &usize| sections[*n].path.get(depth);
    let mut groups: Vec<_> = of
        .chunk_by(|a, b| heading(a) == heading(b))
        .map(|group| match heading(&group[0]) {
            Some(_) => turns(sections, group, depth + 1),
            None => group.to_vec(),
        })
        .map(Vec::into_iter)
        .collect();
    let mut order = Vec::with_capacity(of.len());
    while order.len() < of.len() {
        order.extend(groups.iter_mut().filter_map(Iterator::next));
    }
    order
}
