//! One reading of the visible text for local extraction, agent citations and revisions.
//! The original document stays intact in Observed. No links or resources are loaded.
use ego_tree::iter::Edge;
use pulldown_cmark::{Event, Options, Parser, html};
use scraper::{Html, Node};

#[derive(Default)]
pub(super) struct Section {
    pub chapter: Option<String>,
    pub section: Option<String>,
    /// The headings above the text, the chapter first.
    pub path: Vec<String>,
    pub text: String,
}

impl Section {
    pub fn quiz(&self) -> bool {
        self.chapter.iter().chain(&self.section).any(|title| {
            let lower = title.to_lowercase();
            ["quiz", "self-check", "self check", "knowledge check"]
                .iter()
                .any(|tag| lower.contains(tag))
        })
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

fn blocks(text: &str) -> Vec<(u8, String)> {
    let mut blocks = Vec::new();
    let mut line = String::new();
    let mut level = 0;
    let mut hidden = None;
    let mut flush = |line: &mut String, level| {
        if !line.trim().is_empty() {
            blocks.push((level, line.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
        line.clear();
    };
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
            Node::Text(t) if opening => line.push_str(t),
            Node::Element(e) => match e.name() {
                "head" | "script" | "style" | "nav" | "noscript" | "template" | "svg" => {
                    hidden = Some(node.id());
                }
                _ if e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") => {
                    hidden = Some(node.id());
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    flush(&mut line, level);
                    level = if opening {
                        e.name().as_bytes()[1] - b'0'
                    } else {
                        0
                    };
                }
                "p" | "div" | "br" | "hr" | "section" | "article" | "header" | "footer"
                | "main" | "aside" | "li" | "pre" | "blockquote" | "dt" | "dd" | "tr" | "td"
                | "th" | "figcaption" => flush(&mut line, level),
                _ => {}
            },
            _ => {}
        }
    }
    flush(&mut line, level);
    blocks
}

/// The top heading that names the whole guide instead of a chapter: where it is, and the
/// level of the chapters under it. A page can have other headings beside its title, such
/// as a menu, so the title is the one over nearly every lower heading, two levels of them.
fn title(blocks: &[(u8, String)], top: u8) -> Option<(usize, u8)> {
    let headings: Vec<(usize, u8)> = blocks
        .iter()
        .enumerate()
        .filter(|(_, (level, _))| *level > 0)
        .map(|(n, (level, _))| (n, *level))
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
    let levels = blocks.iter().map(|(level, _)| *level);
    let top = levels.filter(|level| *level > 0).min().unwrap_or(1);
    let title = title(&blocks, top);
    let mut chapter_level = top as usize;
    let mut path: Vec<(usize, String)> = Vec::new();
    let mut sections = Vec::new();
    let mut current = Section::default();
    for (n, (level, words)) in blocks.into_iter().enumerate() {
        if level == 0 {
            if !current.text.is_empty() {
                current.text.push('\n');
            }
            current.text.push_str(&words);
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
    sections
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
