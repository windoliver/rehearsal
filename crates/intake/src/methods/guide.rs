//! One reading of the visible text for local extraction, agent citations and revisions.
//! A web page is kept as this reading, without its drawings, styles and scripts. The
//! addresses it links to are kept as text. No link or resource is loaded.
use super::Cited;
use ego_tree::iter::Edge;
use pulldown_cmark::{Event, Options, Parser, html};
use scraper::{ElementRef, Html, Node, node::Element};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

/// What a line of a section is to drafting without an agent. An agent may cite any line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Role {
    #[default]
    Text,
    /// An item of a list.
    Item,
    /// Words that point to or name guidance without giving any: a link such as a contents
    /// entry or "Next chapter", the summary of a disclosure, an entry of the list of
    /// sources, who a quotation is from, a cell of a table, or a short label such as
    /// "Remember" or "Chapter 2".
    Label,
}

/// Where a section cites a source: the bytes of its text the link covers. A mark such as
/// a raised 8 covers none, because it is left out of the text.
struct Cite {
    start: usize,
    end: usize,
    source: Cited,
}

#[derive(Default)]
pub(super) struct Section {
    pub chapter: Option<String>,
    pub section: Option<String>,
    /// The headings above the text, the chapter first.
    pub path: Vec<String>,
    /// One block of the page on each line.
    pub text: String,
    /// The same with the marks that point to a source, as guides were read before their
    /// sources were kept.
    marked: String,
    cites: Vec<Cite>,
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

    /// Whether a short heading under the chapter has one of these words. A long one tells a
    /// situation, such as "The harbour office says the survey came too late".
    fn headed(&self, words: &[&str]) -> bool {
        self.path.iter().skip(1).any(|title| {
            let lower = title.to_lowercase();
            let mut all = lower
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty());
            all.clone().count() <= 6 && all.any(|w| words.contains(&w))
        })
    }

    /// Examples, evidence, practice and sources stand behind the guidance. They are drafted
    /// once the rest is.
    pub fn background(&self) -> bool {
        self.headed(&[
            "example", "examples", "evidence", "practise", "practice", "research", "reading",
        ])
    }

    /// A list of what is wrongly believed. Its words are there to be refused.
    pub fn refuted(&self) -> bool {
        self.headed(&["myths", "misconceptions"])
            || self.path.iter().skip(1).any(|title| {
                let lower = title.to_lowercase();
                lower.contains("often claimed") || lower.contains("not supported")
            })
    }

    /// A move the guide calls foul. Only how to answer it is guidance.
    pub fn foul(&self) -> bool {
        self.path.iter().skip(1).any(|title| is_foul(title))
    }

    pub fn lines(&self) -> impl Iterator<Item = (Role, &str)> {
        self.roles.iter().copied().zip(self.text.lines())
    }

    /// Whether these are its words, with or without the marks that point to a source.
    pub fn holds(&self, passage: &str) -> bool {
        self.text.contains(passage) || self.marked.contains(passage)
    }

    /// Where these words start in its text.
    pub fn at(&self, passage: &str) -> Option<usize> {
        self.text
            .find(passage)
            .or_else(|| self.marked.find(passage))
    }

    /// Whether these words of its text only name where something comes from, such as
    /// "Source: Smith 2019", with the name linked.
    pub fn attribution(&self, part: &str) -> bool {
        let start = part.as_ptr() as usize - self.text.as_ptr() as usize;
        let end = start + part.len();
        let mut from = start;
        let mut linked = false;
        for c in &self.cites {
            if c.start >= end || c.end <= from || c.start == c.end {
                continue;
            }
            if c.start > from && !names_a_source(&self.text[from..c.start]) {
                return false;
            }
            (from, linked) = (c.end, true);
        }
        linked && (from >= end || names_a_source(&self.text[from..end]))
    }

    /// The sources a passage cites, in its words, right after them, or on the line below
    /// that says who it is from.
    pub fn sources(&self, passage: &str) -> Vec<Cited> {
        let Some(start) = self.text.find(passage) else {
            return Vec::new();
        };
        let mut end = start + passage.len();
        // A link after the words belongs to them if only its label stands between.
        for c in &self.cites {
            if c.start > end && !self.text[end..c.start].contains('\n') {
                if !names_a_source(&self.text[end..c.start]) {
                    break;
                }
                end = c.end;
            }
        }
        let next = self.text[end..].find('\n').map(|n| end + n + 1);
        let below = next.and_then(|from| {
            let line = self.text[from..].lines().next()?;
            let role = self.roles.get(self.text[..from].matches('\n').count())?;
            (*role == Role::Label || self.attribution(line)).then_some(from..=from + line.len())
        });
        let mut found: Vec<Cited> = Vec::new();
        for c in &self.cites {
            let inside = if c.start == c.end {
                (start..=end).contains(&c.start)
            } else {
                c.start < end && c.end > start
            };
            let under = below.as_ref().is_some_and(|b| b.contains(&c.start));
            if (inside || under) && !found.contains(&c.source) && found.len() < SOURCES {
                found.push(c.source.clone());
            }
        }
        found
    }
}

/// The most sources kept for one point.
const SOURCES: usize = 5;

/// Words that lead to a source and say nothing else, such as "(Source:".
fn names_a_source(words: &str) -> bool {
    words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .all(|w| {
            matches!(
                w.to_ascii_lowercase().as_str(),
                "source" | "sources" | "see" | "from" | "and" | "also" | "study" | "evidence"
            )
        })
}

/// Whether this is a web page. Anything else is read as Markdown.
fn is_page(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}');
    text.trim_start().starts_with('<')
}

fn document(text: &str) -> Html {
    let text = text.trim_start_matches('\u{feff}');
    if is_page(text) {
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
    marked: String,
    cites: Vec<Cite>,
}

/// Reads the visible text into blocks, as a reader sees them on the page.
#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    line: String,
    /// The line with the marks that point to a source.
    marked: String,
    /// The sources the line cites, by where they are in it.
    cites: Vec<Cite>,
    /// The open link to a source, and where its words start once it has some.
    source: Option<(Cited, Option<usize>)>,
    level: u8,
    /// Open links, summaries and other words that only name guidance, and open list items.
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
        self.cited();
        let words = spaced(&self.line);
        let marked = spaced(&self.marked);
        let mut cites = std::mem::take(&mut self.cites);
        for c in &mut cites {
            let marks = c.start == c.end;
            c.start = placed(&self.line, c.start).min(words.len());
            c.end = if marks {
                c.start
            } else {
                placed(&self.line, c.end).min(words.len())
            };
        }
        self.line.clear();
        self.marked.clear();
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
        self.blocks.push(Block {
            level,
            role,
            words,
            marked,
            cites,
        });
    }

    /// Keep the open link as far as the line has its words. It stays open for the next line.
    fn cited(&mut self) {
        let end = self.line.len();
        if let Some((source, from)) = &mut self.source
            && let Some(start) = from.take()
            && start < end
        {
            self.cites.push(Cite {
                start,
                end,
                source: source.clone(),
            });
        }
    }

    /// A mark such as a raised 8: keep the source it points to, and leave it out of the words.
    fn mark(&mut self, source: &Cited, mark: &str) {
        let at = self.line.trim_end().len();
        self.cites.push(Cite {
            start: at,
            end: at,
            source: source.clone(),
        });
        self.marked.push_str(mark);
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
                self.marked.push(' ');
            } else {
                self.flush(true);
            }
        }
        if let Some((_, start @ None)) = &mut self.source {
            *start = Some(self.line.len());
        }
        self.line.push_str(text);
        self.marked.push_str(text);
        if !text.trim().is_empty() {
            self.plain |= self.links == 0;
            self.item |= self.items > 0;
        }
    }
}

fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where a place in a line is once its words are joined by single spaces.
fn placed(line: &str, at: usize) -> usize {
    let head = &line[..at];
    let words = spaced(head).len();
    words + usize::from(words > 0 && head.ends_with(char::is_whitespace))
}

/// What the reader does with an element.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Hidden,
    Heading(u8),
    /// A block of its own.
    Block,
    Item,
    Link,
    Summary,
    /// A table with headings. A cell says nothing without its row and its heading: "Hide a
    /// delay" and "Foul" are two cells of one row.
    Table,
    /// Who a quotation is from, or the foot of the page.
    Foot,
    Cite,
    /// The page itself, which changes nothing.
    Page,
    Inline,
}

fn part(e: &Element) -> Part {
    match e.name() {
        "head" | "script" | "style" | "nav" | "noscript" | "template" | "svg" => Part::Hidden,
        _ if e.attr("hidden").is_some() || e.attr("aria-hidden") == Some("true") => Part::Hidden,
        "html" | "body" => Part::Page,
        "h1" => Part::Heading(1),
        "h2" => Part::Heading(2),
        "h3" => Part::Heading(3),
        "h4" => Part::Heading(4),
        "h5" => Part::Heading(5),
        "h6" => Part::Heading(6),
        "p" | "div" | "br" | "hr" | "section" | "article" | "header" | "main" | "aside" | "pre"
        | "blockquote" | "dt" | "dd" | "tr" | "td" | "th" | "figure" | "figcaption" | "details"
        | "ul" | "ol" | "dl" | "table" | "form" => Part::Block,
        "footer" => Part::Foot,
        "li" => Part::Item,
        "a" => Part::Link,
        "summary" => Part::Summary,
        "cite" => Part::Cite,
        _ => Part::Inline,
    }
}

/// What a page shows, in the order it shows it.
enum Shown<'a> {
    Words(&'a str),
    Open(ElementRef<'a>, Part),
    Close(ElementRef<'a>, Part),
}

/// Whether an element is somewhere in another of this name.
fn within(e: ElementRef, name: &str) -> bool {
    e.ancestors()
        .filter_map(ElementRef::wrap)
        .any(|a| a.value().name() == name)
}

/// Whether a heading names a move that the guide calls foul.
pub(super) fn is_foul(title: &str) -> bool {
    title
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("foul:"))
}

/// What a page calls a small label beside other words.
const BADGES: &[&str] = &["badge", "chip", "label", "level", "lvl", "pill", "tag"];

/// Whether an element is a label after the words of a heading, as in "I must say no
/// <span class="tag">Peer</span>". Read on without a mark it would end the sentence.
fn is_badge(e: ElementRef) -> bool {
    let of = |e: ElementRef| part(e.value());
    let heading = e.parent().and_then(ElementRef::wrap).map(of);
    of(e) == Part::Inline
        && e.value().classes().any(|c| BADGES.contains(&c))
        && matches!(heading, Some(Part::Heading(_)))
        && e.prev_siblings().any(|n| match n.value() {
            Node::Text(t) => !t.trim().is_empty(),
            other => other.is_element(),
        })
}

fn shown<'a>(page: &'a Html, mut see: impl FnMut(Shown<'a>)) {
    // A page that is nothing but a table is read cell by cell, as there is nothing else.
    let named = |name: &'static str| {
        page.root_element()
            .descendent_elements()
            .filter(move |e| e.value().name() == name)
    };
    let prose = named("p").chain(named("li")).any(|e| !within(e, "table"));
    let tabled = |e: ElementRef| {
        prose
            && e.value().name() == "table"
            && e.descendent_elements().any(|d| d.value().name() == "th")
    };
    let mut hidden = None;
    for edge in page.tree.root().traverse() {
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
            Node::Text(t) if opening => see(Shown::Words(t)),
            Node::Element(e) => {
                let Some(element) = ElementRef::wrap(node) else {
                    continue;
                };
                match part(e) {
                    Part::Hidden => hidden = Some(node.id()),
                    Part::Block if tabled(element) && opening => {
                        see(Shown::Open(element, Part::Table));
                    }
                    Part::Block if tabled(element) => see(Shown::Close(element, Part::Table)),
                    part if opening => {
                        if is_badge(element) {
                            see(Shown::Words(" · "));
                        }
                        see(Shown::Open(element, part));
                    }
                    part => see(Shown::Close(element, part)),
                }
            }
            _ => {}
        }
    }
}

/// A web address as the page gives it. Anything else a link can hold is not a source.
fn web<'a>(e: ElementRef<'a>) -> Option<&'a str> {
    let href = e.value().attr("href")?.trim();
    let scheme = href.split_once("://")?.0.to_ascii_lowercase();
    (matches!(scheme.as_str(), "http" | "https") && href.len() <= 2_000).then_some(href)
}

/// The words of an element, or none if it has more than a note would.
fn few_words(e: ElementRef) -> Option<String> {
    let mut words = String::new();
    for text in e.text() {
        words.push_str(text);
        if words.len() > 4_000 {
            return None;
        }
    }
    Some(spaced(&words)).filter(|w| !w.is_empty())
}

/// A mark that points to a note, such as 8, [8] or an asterisk.
fn is_mark(words: &str) -> bool {
    let bare = words.trim_matches(['[', ']', '(', ')']);
    !bare.is_empty()
        && bare.len() <= 6
        && bare
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '*' | '†' | '‡' | '§' | '¶' | ',' | ' '))
}

fn short(words: &str) -> String {
    let mut cut: String = words.chars().take(300).collect();
    if cut.len() < words.len() {
        cut.push('…');
    }
    cut
}

/// The notes and sources the page's own marks point to, by their id. A number can also
/// point to a chapter, so the target has to be a note: a short element, not a heading.
fn notes(page: &Html) -> HashMap<String, Cited> {
    let mut wanted = BTreeSet::new();
    shown(page, |s| {
        if let Shown::Open(e, Part::Link) = s
            && let Some(id) = e.value().attr("href").and_then(|h| h.strip_prefix('#'))
            && few_words(e).is_some_and(|w| is_mark(&w))
        {
            wanted.insert(id.to_owned());
        }
    });
    let mut notes = HashMap::new();
    if wanted.is_empty() {
        return notes;
    }
    shown(page, |s| {
        let Shown::Open(e, part) = s else { return };
        let Some(id) = e.value().attr("id").filter(|id| wanted.contains(*id)) else {
            return;
        };
        if matches!(part, Part::Heading(_) | Part::Page)
            || matches!(e.value().name(), "section" | "article" | "main" | "details")
        {
            return;
        }
        let headed = e
            .descendent_elements()
            .any(|d| matches!(self::part(d.value()), Part::Heading(_)));
        let Some(words) = few_words(e).filter(|_| !headed) else {
            return;
        };
        let link = e
            .descendent_elements()
            .filter(|d| d.value().name() == "a")
            .find_map(|a| Some((web(a)?.to_owned(), few_words(a).unwrap_or_default())));
        let (address, linked) = match link {
            Some((address, words)) => (Some(address), words),
            None => (None, String::new()),
        };
        // A link that only shows its address does not name the source.
        let named = !linked.is_empty() && !linked.contains("://") && !is_mark(&linked);
        notes.entry(id.to_owned()).or_insert(Cited {
            title: short(if named { &linked } else { &words }),
            address,
        });
    });
    notes
}

/// What a link cites, and whether it is only a mark. A link to another page of the site
/// or to a chapter cites nothing.
fn cites(e: ElementRef, notes: &HashMap<String, Cited>) -> Option<(Cited, bool)> {
    let words = few_words(e).unwrap_or_default();
    if let Some(note) = e.value().attr("href").and_then(|h| h.strip_prefix('#')) {
        return notes.get(note).map(|c| (c.clone(), is_mark(&words)));
    }
    let address = web(e)?;
    let title = if words.is_empty() || is_mark(&words) {
        address
    } else {
        &words
    };
    let cited = Cited {
        title: short(title),
        address: Some(address.to_owned()),
    };
    Some((cited, is_mark(&words)))
}

fn blocks(text: &str) -> Vec<Block> {
    let page = document(text);
    let notes = notes(&page);
    let listed = |e: ElementRef| {
        e.value()
            .attr("id")
            .is_some_and(|id| notes.contains_key(id))
    };
    let mut r = Reader::default();
    // The mark being read, whose words are left out.
    let mut mark: Option<Cited> = None;
    shown(&page, |s| match s {
        Shown::Words(t) => match &mark {
            Some(source) => {
                let source = source.clone();
                r.mark(&source, t);
            }
            None => r.words(t),
        },
        Shown::Open(e, part) | Shown::Close(e, part) => {
            let opening = matches!(s, Shown::Open(..));
            let step = |n: usize| if opening { n + 1 } else { n - 1 };
            match part {
                Part::Heading(level) => {
                    r.flush(false);
                    r.level = if opening { level } else { 0 };
                }
                Part::Block => r.flush(false),
                Part::Item => {
                    r.flush(false);
                    r.items = step(r.items);
                }
                // Words that only a link holds are labels, and so is the summary that opens
                // a disclosure. A heading in a summary is still a heading.
                Part::Link => {
                    r.edge = true;
                    r.links = step(r.links);
                    if !opening {
                        r.cited();
                        r.source = None;
                        mark = None;
                    } else if let Some((source, is_mark)) = cites(e, &notes) {
                        if is_mark {
                            mark = Some(source);
                        } else {
                            r.source = Some((source, None));
                        }
                    }
                }
                Part::Summary | Part::Table | Part::Foot => {
                    r.flush(false);
                    r.edge = true;
                    r.links = step(r.links);
                }
                Part::Cite => {
                    r.edge = true;
                    r.links = step(r.links);
                }
                Part::Page | Part::Hidden | Part::Inline => r.edge = true,
            }
            // An entry of the list of sources names a source. It is not a point.
            if listed(e) {
                r.links = step(r.links);
            }
        }
    });
    r.flush(false);
    r.blocks
}

/// The page as it is kept: its words, headings, lists and the addresses it links to, in
/// the same order. Reading this gives the same sections as reading the page. Text and
/// Markdown are kept as they are.
pub(super) fn kept(text: String) -> String {
    if !is_page(&text) {
        return text;
    }
    let page = document(&text);
    drop(text);
    let notes = notes(&page);
    let tag = |e: ElementRef, part: Part| match part {
        Part::Heading(level) => ["h1", "h2", "h3", "h4", "h5", "h6"][level as usize - 1],
        Part::Block => match e.value().name() {
            "ul" | "ol" => "ul",
            _ => "div",
        },
        Part::Item => "li",
        Part::Link => "a",
        // The words of both only name guidance, and a table would need its rows.
        Part::Summary | Part::Table => "summary",
        Part::Foot => "footer",
        Part::Cite => "cite",
        Part::Page | Part::Hidden | Part::Inline => "span",
    };
    let mut out = String::from("<main>");
    shown(&page, |s| match s {
        Shown::Words(t) => {
            if t.starts_with(char::is_whitespace) {
                out.push(' ');
            }
            let words = spaced(t);
            escape(&mut out, &words);
            if !words.is_empty() && t.ends_with(char::is_whitespace) {
                out.push(' ');
            }
        }
        Shown::Open(_, Part::Page) | Shown::Close(_, Part::Page) => {}
        Shown::Open(e, part) => {
            out.push('<');
            out.push_str(tag(e, part));
            if let Some(id) = e.value().attr("id").filter(|id| notes.contains_key(*id)) {
                out.push_str(" id=\"");
                escape(&mut out, id);
                out.push('"');
            }
            let note = |h: &&str| h.strip_prefix('#').is_some_and(|id| notes.contains_key(id));
            if part == Part::Link
                && let Some(href) = web(e).or_else(|| e.value().attr("href").filter(note))
            {
                out.push_str(" href=\"");
                escape(&mut out, href);
                out.push('"');
            }
            out.push('>');
        }
        Shown::Close(e, part) => {
            let _ = write!(out, "</{}>", tag(e, part));
        }
    });
    out.push_str("</main>");
    out
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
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
    for (n, block) in blocks.into_iter().enumerate() {
        let Block {
            level,
            role,
            words,
            marked,
            cites,
        } = block;
        if level == 0 {
            if !current.text.is_empty() {
                current.text.push('\n');
                current.marked.push('\n');
            }
            let from = current.text.len();
            current.text.push_str(&words);
            current.marked.push_str(&marked);
            current.roles.push(role);
            current.cites.extend(cites.into_iter().map(|c| Cite {
                start: from + c.start,
                end: from + c.end,
                ..c
            }));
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
