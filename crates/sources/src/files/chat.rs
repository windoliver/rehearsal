//! Chat exports: WhatsApp's text export and Telegram Desktop's JSON export.

use std::collections::BTreeSet;

use kernel::nouns::Time;
use serde_json::Value as Json;

use super::envelope::{Body, Message, Recipients, Record};
use super::time;
use super::{Context, Parse, Parsed, Problem, is_me, zone_of};

// ---------------------------------------------------------------------------
// WhatsApp

/// The start of one entry of a WhatsApp export: its date and time as written, and what
/// follows them.
struct Head {
    line: usize,
    first: u32,
    second: u32,
    year: i32,
    hour: u32,
    minute: u32,
    secs: u32,
    pm: Option<bool>,
    rest: String,
}

/// A WhatsApp export, from iOS (`[08/12/2026, 10:43:12] Ada: …`) or Android
/// (`12/8/26, 10:43 AM - Ada: …`). Lines that do not start an entry belong to the entry
/// above. Times carry no zone, so the zone must be given; dates may be day first or
/// month first, which the file settles when a day passes 12, or the options say.
pub(crate) fn whatsapp(bytes: &[u8], cx: &Context) -> Parse {
    let text = std::str::from_utf8(bytes).map_err(|e| {
        vec![Problem::new(
            format!("byte {}", e.valid_up_to()),
            "the file is not UTF-8 text",
        )]
    })?;
    let mut entries: Vec<(Head, String)> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line_no = i + 1;
        if let Some(head) = head(line, line_no) {
            entries.push((head, String::new()));
        } else if let Some((_, body)) = entries.last_mut() {
            body.push('\n');
            body.push_str(line);
        } else if !line
            .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .is_empty()
        {
            return Err(vec![Problem::new(
                format!("line {line_no}"),
                "this is not a WhatsApp export: an entry starts with its date and time",
            )]);
        }
    }
    if entries.is_empty() {
        return Err(vec![Problem::new("the whole file", "it holds no entries")]);
    }
    let day_first = match cx.options.day_first {
        Some(d) => d,
        None => {
            let day_then_month = entries.iter().find(|(h, _)| h.first > 12);
            let month_then_day = entries.iter().find(|(h, _)| h.second > 12);
            match (day_then_month, month_then_day) {
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some((a, _)), Some((b, _))) => {
                    return Err(vec![Problem::new(
                        format!("lines {} and {}", a.line, b.line),
                        "one date has the day first and another the month first",
                    )]);
                }
                (None, None) => {
                    return Err(vec![Problem::new(
                        "the whole file",
                        "no date shows whether the day or the month comes first, and the options do not say",
                    )]);
                }
            }
        }
    };
    let zone = zone_of(cx.options, "WhatsApp times")?;

    let mut problems = Vec::new();
    let mut skipped = Vec::new();
    // (line, time, sender, body)
    let mut said: Vec<(usize, Time, String, String)> = Vec::new();
    for (head, more) in entries {
        let at = format!("line {}", head.line);
        let (day, month) = if day_first {
            (head.first, head.second)
        } else {
            (head.second, head.first)
        };
        let year = if head.year < 100 {
            2000 + head.year
        } else {
            head.year
        };
        let hour = match head.pm {
            None => head.hour,
            Some(_) if head.hour == 0 || head.hour > 12 => {
                problems.push(Problem::new(
                    &at,
                    format!("{} is not an hour on a 12-hour clock", head.hour),
                ));
                continue;
            }
            Some(false) => head.hour % 12,
            Some(true) => head.hour % 12 + 12,
        };
        let when = time::local(
            year as i16,
            month as i8,
            day as i8,
            hour as i8,
            head.minute as i8,
            head.secs as i8,
            zone,
        );
        let when = match when {
            Ok(t) => t,
            Err(why) => {
                problems.push(Problem::new(&at, why));
                continue;
            }
        };
        let Some((sender, first)) = head.rest.split_once(": ") else {
            skipped.push(Problem::new(&at, "a notice from WhatsApp, not a message"));
            continue;
        };
        said.push((
            head.line,
            when,
            sender.trim().to_owned(),
            format!("{first}{more}"),
        ));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let members: BTreeSet<String> = said.iter().map(|(_, _, s, _)| s.clone()).collect();
    let thread_id = format!(
        "whatsapp:{}",
        members.iter().cloned().collect::<Vec<_>>().join(", ")
    );
    let records = said
        .into_iter()
        .map(|(line, when, sender, body)| Record {
            source_ts: when,
            account_id: cx.options.account.clone().unwrap_or_default(),
            native_id: format!("line {line}"),
            edited_at: None,
            body: Body::Message(Message {
                thread_id: thread_id.clone(),
                recipients: Recipients {
                    to: members.iter().filter(|m| **m != sender).cloned().collect(),
                    cc: Vec::new(),
                },
                is_from_self: is_me(cx.options, &sender),
                channel_id: None,
                sender_id: sender,
                sender_name: None,
                subject: None,
                body_text: body.trim_end().to_owned(),
                automated: None,
            }),
        })
        .collect();
    Ok(Parsed { records, skipped })
}

/// Read the date and time that start an entry, and what follows them.
fn head(line: &str, line_no: usize) -> Option<Head> {
    let mut s = Scan(line.trim_start_matches(['\u{200e}', '\u{feff}']));
    let bracketed = s.eat("[");
    let first = s.number(1, 2)?;
    let sep = s.one_of("/.-")?;
    let second = s.number(1, 2)?;
    if s.one_of("/.-")? != sep {
        return None;
    }
    let year = s.number(2, 4)? as i32;
    s.eat(",");
    if !s.spaces() {
        return None;
    }
    let hour = s.number(1, 2)?;
    s.one_of(":.")?;
    let minute = s.number(2, 2)?;
    let secs = if s.eat(":") { s.number(2, 2)? } else { 0 };
    let before_space = s.0;
    s.spaces();
    let pm = if s.eat_any(&["AM", "am", "a.m.", "A.M."]) {
        Some(false)
    } else if s.eat_any(&["PM", "pm", "p.m.", "P.M."]) {
        Some(true)
    } else {
        s.0 = before_space;
        None
    };
    let ok = if bracketed {
        s.eat("] ") || s.eat("]")
    } else {
        s.eat(" - ")
    };
    if !ok || minute > 59 || secs > 59 || hour > 23 {
        return None;
    }
    Some(Head {
        line: line_no,
        first,
        second,
        year,
        hour,
        minute,
        secs,
        pm,
        rest: s.0.to_owned(),
    })
}

struct Scan<'a>(&'a str);

impl Scan<'_> {
    fn eat(&mut self, prefix: &str) -> bool {
        match self.0.strip_prefix(prefix) {
            Some(rest) => {
                self.0 = rest;
                true
            }
            None => false,
        }
    }

    fn eat_any(&mut self, prefixes: &[&str]) -> bool {
        prefixes.iter().any(|p| self.eat(p))
    }

    fn one_of(&mut self, chars: &str) -> Option<char> {
        let c = self.0.chars().next().filter(|c| chars.contains(*c))?;
        self.0 = &self.0[c.len_utf8()..];
        Some(c)
    }

    fn number(&mut self, min: usize, max: usize) -> Option<u32> {
        let len = self.0.bytes().take_while(u8::is_ascii_digit).count();
        if len < min || len > max {
            return None;
        }
        let n = self.0[..len].parse().ok()?;
        self.0 = &self.0[len..];
        Some(n)
    }

    /// Ordinary, no-break and narrow no-break spaces.
    fn spaces(&mut self) -> bool {
        let rest = self.0.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
        let moved = rest.len() != self.0.len();
        self.0 = rest;
        moved
    }
}

// ---------------------------------------------------------------------------
// Telegram

/// A Telegram Desktop export in JSON: one chat (`name`, `id`, `messages`), or the full
/// export (`chats.list`). Service entries such as calls and joins are left out.
pub(crate) fn telegram(bytes: &[u8], cx: &Context) -> Parse {
    let root: Json = serde_json::from_slice(bytes).map_err(|e| {
        vec![Problem::new(
            format!("line {} column {}", e.line(), e.column()),
            format!("the JSON does not parse: {e}"),
        )]
    })?;
    let self_id = root
        .pointer("/personal_information/user_id")
        .and_then(id_text)
        .map(|id| format!("user{id}"));
    let chats: Vec<&Json> = if let Some(list) = root.pointer("/chats/list").and_then(Json::as_array)
    {
        list.iter().collect()
    } else if root.get("messages").is_some_and(Json::is_array) {
        vec![&root]
    } else {
        return Err(vec![Problem::new(
            "the whole file",
            "this is not a Telegram export: it has neither `messages` nor `chats.list`",
        )]);
    };
    let mut problems = Vec::new();
    let mut parsed = Parsed {
        records: Vec::new(),
        skipped: Vec::new(),
    };
    for (c, chat) in chats.iter().enumerate() {
        let chat_id = chat
            .get("id")
            .and_then(id_text)
            .unwrap_or_else(|| format!("chat {}", c + 1));
        let Some(messages) = chat.get("messages").and_then(Json::as_array) else {
            problems.push(Problem::new(
                format!("chat {chat_id}"),
                "it has no `messages` list",
            ));
            continue;
        };
        let mut said: Vec<(String, Time, Option<Time>, String, String, String)> = Vec::new();
        for (i, m) in messages.iter().enumerate() {
            let id = m
                .get("id")
                .and_then(id_text)
                .unwrap_or_else(|| format!("#{}", i + 1));
            let at = format!("chat {chat_id}, message {id}");
            match m.get("type").and_then(Json::as_str) {
                Some("message") => {}
                Some("service") => {
                    let action = m.get("action").and_then(Json::as_str).unwrap_or("notice");
                    parsed.skipped.push(Problem::new(
                        &at,
                        format!("a service entry ({action}), not a message"),
                    ));
                    continue;
                }
                other => {
                    parsed.skipped.push(Problem::new(
                        &at,
                        format!(
                            "an entry of type {}, not a message",
                            other.unwrap_or("none")
                        ),
                    ));
                    continue;
                }
            }
            let when = match stamp(m, "date", cx) {
                Ok(Some(t)) => t,
                Ok(None) => {
                    problems.push(Problem::new(&at, "it has no date"));
                    continue;
                }
                Err(why) => {
                    problems.push(Problem::new(&at, why));
                    continue;
                }
            };
            let edited = match stamp(m, "edited", cx) {
                Ok(t) => t,
                Err(why) => {
                    problems.push(Problem::new(&at, why));
                    continue;
                }
            };
            let sender = m
                .get("from_id")
                .and_then(Json::as_str)
                .or_else(|| m.get("from").and_then(Json::as_str))
                .map(str::to_owned);
            let Some(sender) = sender else {
                problems.push(Problem::new(&at, "it has no sender"));
                continue;
            };
            let name = m
                .get("from")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned();
            let text = match m.get("text") {
                None | Some(Json::Null) => String::new(),
                Some(t) => match flatten_text(t) {
                    Some(t) => t,
                    None => {
                        problems.push(Problem::new(
                            &at,
                            "its text is neither a string nor a list of parts",
                        ));
                        continue;
                    }
                },
            };
            said.push((id, when, edited, sender, name, text));
        }
        let mut members: BTreeSet<String> = said.iter().map(|s| s.3.clone()).collect();
        members.extend(self_id.clone());
        for (id, when, edited, sender, name, text) in said {
            let from_self = self_id.as_deref() == Some(sender.as_str())
                || is_me(cx.options, &sender)
                || is_me(cx.options, &name);
            parsed.records.push(Record {
                source_ts: when,
                account_id: cx
                    .options
                    .account
                    .clone()
                    .or_else(|| self_id.clone())
                    .unwrap_or_default(),
                native_id: format!("{chat_id}/{id}"),
                edited_at: edited,
                body: Body::Message(Message {
                    thread_id: format!("telegram:{chat_id}"),
                    recipients: Recipients {
                        to: members.iter().filter(|m| **m != sender).cloned().collect(),
                        cc: Vec::new(),
                    },
                    is_from_self: from_self,
                    channel_id: None,
                    sender_id: sender,
                    sender_name: None,
                    subject: None,
                    body_text: text,
                    automated: None,
                }),
            });
        }
    }
    if problems.is_empty() {
        Ok(parsed)
    } else {
        Err(problems)
    }
}

fn id_text(v: &Json) -> Option<String> {
    match v {
        Json::Number(n) => Some(n.to_string()),
        Json::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

/// A time field of a Telegram message: `<name>_unixtime` (UTC) when present, else
/// `<name>` as local time in the given zone.
fn stamp(m: &Json, name: &str, cx: &Context) -> Result<Option<Time>, String> {
    if let Some(unix) = m.get(format!("{name}_unixtime")) {
        let secs: i64 = match unix {
            Json::String(s) => s
                .parse()
                .map_err(|_| format!("`{name}_unixtime` is not a number"))?,
            Json::Number(n) => n
                .as_i64()
                .ok_or_else(|| format!("`{name}_unixtime` is not a whole number"))?,
            _ => return Err(format!("`{name}_unixtime` is not a number")),
        };
        return time::unix(secs).map(Some);
    }
    let Some(text) = m.get(name).and_then(Json::as_str) else {
        return Ok(None);
    };
    let zone = zone_of(cx.options, "Telegram times written without `_unixtime`")
        .map_err(|p| p[0].why.clone())?;
    time::with_format(text, "%Y-%m-%dT%H:%M:%S", zone).map(Some)
}

/// Telegram writes a message's text as a string, or as a list of strings and parts
/// such as `{"type": "link", "text": "…"}`.
fn flatten_text(v: &Json) -> Option<String> {
    match v {
        Json::String(s) => Some(s.clone()),
        Json::Array(parts) => {
            let mut out = String::new();
            for p in parts {
                match p {
                    Json::String(s) => out.push_str(s),
                    Json::Object(o) => out.push_str(o.get("text").and_then(Json::as_str)?),
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}
