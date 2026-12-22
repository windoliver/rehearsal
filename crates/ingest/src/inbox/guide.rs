//! Whether a file reads like a guide (issue 337): it has headings, and its name, its title
//! or its headings say that it advises. Code reads only the shape, so the Methods route is
//! proposed with no model, and it waits for your yes like any other proposal.

/// Words a guide is called by, in its name, its title or its first heading.
const CALLED: &[&str] = &[
    "guide",
    "handbook",
    "playbook",
    "manual",
    "primer",
    "how to",
    "lessons",
    "principles",
];

/// Words the headings of a guide use.
const SAID: &[&str] = &[
    "chapter",
    "how to",
    "when to",
    "mistakes",
    "what works",
    "in practice",
    "principles",
];

/// The fewest headings a guide has. A page with fewer is a note.
const HEADINGS: usize = 3;

pub(super) fn reads_like_one(name: &str, text: &str, html: bool) -> bool {
    let headings = if html { of_page(text) } else { of_text(text) };
    let titled = headings.iter().filter(|(level, _)| *level > 0).count();
    if titled < HEADINGS {
        return false;
    }
    let has = |text: &str, words: &[&str]| {
        let text = format!(" {} ", plain(text));
        words.iter().any(|w| {
            // "guides" and "chapters" too.
            text.contains(&format!(" {w} ")) || text.contains(&format!(" {w}s "))
        })
    };
    has(name, CALLED)
        || headings.iter().take(2).any(|(_, h)| has(h, CALLED))
        || headings.iter().filter(|(_, h)| has(h, SAID)).count() >= 2
}

/// Lower-case words with one space between them.
fn plain(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The headings of a Markdown text, with their levels.
fn of_text(text: &str) -> Vec<(u8, String)> {
    let mut fenced = false;
    text.lines()
        .filter_map(|line| {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
            }
            let marks = line.bytes().take_while(|b| *b == b'#').count();
            let title = line.get(marks..)?;
            (!fenced && (1..=4).contains(&marks) && title.starts_with(' '))
                .then(|| (marks as u8, title.trim().to_owned()))
        })
        .collect()
}

/// The title of a web page, at level 0, and its headings.
fn of_page(html: &str) -> Vec<(u8, String)> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let tag: String = rest
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .take(8)
            .collect::<String>()
            .to_ascii_lowercase();
        let level = match tag.as_str() {
            "title" => 0,
            "h1" => 1,
            "h2" => 2,
            "h3" => 3,
            "h4" => 4,
            "script" | "style" => {
                rest = after(rest, &format!("</{tag}"));
                continue;
            }
            _ => continue,
        };
        // A drawing has titles of its own. Only the first is the page's.
        if level == 0 && out.iter().any(|(l, _)| *l == 0) {
            continue;
        }
        let end = find(rest, &format!("</{tag}")).unwrap_or(0);
        let inner = rest[..end].split_once('>').map_or("", |(_, inner)| inner);
        out.push((level, words(inner)));
        rest = &rest[end..];
    }
    out
}

/// The words of a piece of a page, with its tags left out.
fn words(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => {
                tag = false;
                out.push(' ');
            }
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where `tag`, in lower case, first stands in a page, in any case. The page is read once
/// and never copied, since its drawings can make it large.
pub(super) fn find(html: &str, tag: &str) -> Option<usize> {
    let tag = tag.as_bytes();
    html.as_bytes()
        .windows(tag.len())
        .position(|w| w[0] == tag[0] && w.eq_ignore_ascii_case(tag))
}

/// The rest of a page after `tag`, or nothing.
pub(super) fn after<'t>(html: &'t str, tag: &str) -> &'t str {
    find(html, tag).map_or("", |at| &html[at + tag.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guide_has_headings_and_says_it_advises() {
        let page = "<!doctype html><title>Asking well: a field guide</title>\
            <style>h1{}</style><h1>Asking well</h1><svg><title>A clock</title></svg>\
            <H2 id=a>Before you <em>ask</em></H2><p>x</p><h2>Mistakes to avoid</h2>";
        assert!(reads_like_one("saved.html", page, true));
        let chapters = "# Notes\n## Chapter 1. Asking\nx\n## Chapter 2. Waiting\nx\n";
        assert!(reads_like_one("notes.md", chapters, false));
        // A name alone is not enough, and neither are headings alone.
        assert!(!reads_like_one(
            "retro-guide.txt",
            "How we run retros.",
            false
        ));
        let notes = "# Atlas sync\n## Who came\n## What we decided\n## Next steps\n";
        assert!(!reads_like_one("sync.md", notes, false));
        let shop = "<!doctype html><title>Rate card</title><h1>Rates</h1><h2>Day</h2><h2>Week</h2>";
        assert!(!reads_like_one("rates.html", shop, true));
    }
}
