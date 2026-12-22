//! Mail archives in mbox form, and Gmail's mbox from Google Takeout.

use mail_parser::{HeaderValue, MessageParser};

use super::automated;
use super::envelope::{Body, Message, Recipients, Record, handle};
use super::time;
use super::{Context, Parse, Parsed, Problem};

/// An mbox file: messages, each after a line that starts `From `. A body line that
/// starts `>From ` is unquoted by one `>`. With `takeout`, Gmail's thread id and labels
/// are read as well.
pub(crate) fn mbox(bytes: &[u8], cx: &Context, takeout: bool) -> Parse {
    let mut problems = Vec::new();
    let mut parsed = Parsed {
        records: Vec::new(),
        skipped: Vec::new(),
    };
    let messages = split(bytes)?;
    let parser = MessageParser::default();
    for (n, (line, from_line, raw)) in messages.iter().enumerate() {
        let at = format!("message {} (line {line})", n + 1);
        let Some(m) = parser.parse(raw) else {
            problems.push(Problem::new(&at, "it is not a mail message"));
            continue;
        };
        let sent = match (m.header_raw("Date"), m.date()) {
            (Some(_), Some(d)) if d.is_valid() => time::unix(d.to_timestamp()),
            (Some(raw), _) => Err(format!("the Date header `{}` is not a date", raw.trim())),
            (None, _) => from_line_date(from_line).ok_or_else(|| {
                "it has no Date header, and its From line carries no date".to_owned()
            }),
        };
        let sent = match sent {
            Ok(t) => t,
            Err(why) => {
                problems.push(Problem::new(&at, why));
                continue;
            }
        };
        let from = m.from().and_then(|a| a.first());
        let Some(sender) = from.and_then(|a| a.address()).map(handle) else {
            parsed
                .skipped
                .push(Problem::new(&at, "it has no sender, as a draft has none"));
            continue;
        };
        let addresses = |a: Option<&mail_parser::Address>| -> Vec<String> {
            a.map(|a| a.iter().filter_map(|x| x.address()).map(handle).collect())
                .unwrap_or_default()
        };
        let recipients = Recipients {
            to: addresses(m.to()),
            cc: addresses(m.cc()),
        };
        let message_id = m.message_id().map(|id| format!("<{id}>"));
        let first_reference = |v: &HeaderValue| {
            v.as_text_list()
                .and_then(|l| l.first())
                .map(|id| format!("<{id}>"))
        };
        let thread_id = takeout
            .then(|| m.header_raw("X-GM-THRID").map(|t| t.trim().to_owned()))
            .flatten()
            .or_else(|| first_reference(m.references()))
            .or_else(|| first_reference(m.in_reply_to()))
            .or_else(|| message_id.clone())
            .unwrap_or_default();
        let labelled_sent = takeout
            && m.header_raw("X-Gmail-Labels").is_some_and(|labels| {
                labels
                    .split(',')
                    .any(|l| l.trim().eq_ignore_ascii_case("sent"))
            });
        let body_text = m
            .body_text(0)
            .map(|b| b.replace("\r\n", "\n"))
            .unwrap_or_default();
        parsed.records.push(Record {
            source_ts: sent,
            account_id: cx.options.account.clone().unwrap_or_default(),
            native_id: message_id.unwrap_or_else(|| at.clone()),
            edited_at: None,
            body: Body::Message(Message {
                thread_id,
                is_from_self: labelled_sent || super::is_me(cx.options, &sender),
                channel_id: None,
                sender_id: sender,
                sender_name: from.and_then(|a| a.name()).map(str::to_owned),
                recipients,
                subject: m.subject().map(str::to_owned),
                body_text,
                automated: automated::by_headers(|name| m.header_raw(name).map(str::to_owned)),
            }),
        });
    }
    if problems.is_empty() {
        Ok(parsed)
    } else {
        Err(problems)
    }
}

/// One message of an mbox: the line it starts on, its `From ` line, and its bytes.
type Raw = (usize, String, Vec<u8>);

fn split(bytes: &[u8]) -> Result<Vec<Raw>, Vec<Problem>> {
    let mut out: Vec<Raw> = Vec::new();
    let mut line_no = 0;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        line_no += 1;
        if line.starts_with(b"From ") {
            let text = String::from_utf8_lossy(line).trim_end().to_owned();
            out.push((line_no, text, Vec::new()));
            continue;
        }
        let Some((_, _, body)) = out.last_mut() else {
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            return Err(vec![Problem::new(
                format!("line {line_no}"),
                "this is not an mbox: a message must start with a line beginning `From `",
            )]);
        };
        let quotes = line.iter().take_while(|b| **b == b'>').count();
        if quotes > 0 && line[quotes..].starts_with(b"From ") {
            body.extend_from_slice(&line[1..]);
        } else {
            body.extend_from_slice(line);
        }
    }
    if out.is_empty() {
        return Err(vec![Problem::new("the whole file", "it holds no messages")]);
    }
    Ok(out)
}

/// The date on a `From ` line, written as C's `asctime` does (`Tue Dec  8 10:43:12
/// 2026`), with or without a zone before the year; UTC when there is none.
fn from_line_date(line: &str) -> Option<kernel::nouns::Time> {
    let words: Vec<&str> = line.split_whitespace().collect();
    // From <sender> <weekday> <month> <day> <hh:mm:ss> [zone] <year>
    let month_at = words.iter().position(|w| month(w).is_some())?;
    let month = month(words[month_at])?;
    let day: i8 = words.get(month_at + 1)?.parse().ok()?;
    let mut hms = words.get(month_at + 2)?.split(':');
    let (h, m, s): (i8, i8, i8) = (
        hms.next()?.parse().ok()?,
        hms.next()?.parse().ok()?,
        hms.next().unwrap_or("0").parse().ok()?,
    );
    let rest = &words[month_at + 3..];
    let (east, year) = match rest {
        [year] => (0, year.parse().ok()?),
        [zone, year, ..] => (zone_offset(zone).unwrap_or(0), year.parse().ok()?),
        [] => return None,
    };
    time::offset(year, month, day, h, m, s, east).ok()
}

fn month(word: &str) -> Option<i8> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = word.to_ascii_lowercase();
    MONTHS.iter().position(|m| *m == lower).map(|i| i as i8 + 1)
}

fn zone_offset(zone: &str) -> Option<i32> {
    let (sign, digits) = match zone.as_bytes().first()? {
        b'+' => (1, &zone[1..]),
        b'-' => (-1, &zone[1..]),
        _ => return None,
    };
    if digits.len() != 4 {
        return None;
    }
    let h: i32 = digits[..2].parse().ok()?;
    let m: i32 = digits[2..].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_lines_carry_a_date() {
        let t = from_line_date("From ada@example.org Tue Dec  8 10:43:12 2026").unwrap();
        assert_eq!(t.to_string(), "2026-12-08T10:43:12Z");
        let t = from_line_date("From 1798@xxx Tue Dec 08 11:43:12 +0100 2026").unwrap();
        assert_eq!(t.to_string(), "2026-12-08T10:43:12Z");
        assert!(from_line_date("From MAILER-DAEMON").is_none());
    }
}
