//! The checkout skill's section on what a decision is missing (issue 301), read from
//! `integrations/skills/rehearsal/SKILL.md`: its numbered steps, in order.
#![allow(dead_code)]

use std::fs;
use std::path::Path;

pub const HEADING: &str = "## Look up what a decision is missing";

/// The section's text, from its heading to the next one.
pub fn section() -> String {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../integrations/skills/rehearsal/SKILL.md");
    let text = fs::read_to_string(&path).unwrap();
    let at = text
        .find(&format!("\n{HEADING}\n"))
        .unwrap_or_else(|| panic!("the skill has no section {HEADING:?}"));
    let body = &text[at + HEADING.len() + 2..];
    let end = body.find("\n## ").unwrap_or(body.len());
    body[..end].to_owned()
}

/// The numbered steps, in order. Step `n` starts with `n. ` at the start of a line.
pub fn steps() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in section().lines() {
        let next = format!("{}. ", out.len() + 1);
        if let Some(rest) = line.strip_prefix(&next) {
            out.push(rest.to_owned());
        } else if let Some(last) = out.last_mut().filter(|_| !line.is_empty()) {
            last.push(' ');
            last.push_str(line.trim());
        }
    }
    out
}

/// The words a step puts in backticks, in order.
pub fn named(step: &str) -> Vec<String> {
    step.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}
