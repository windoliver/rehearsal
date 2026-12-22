//! What the author of a message wrote, without the earlier messages a mail program puts
//! under a reply. Each program marks those in its own way: ">" before every line, a line
//! such as "On Mon, 30 Mar 2026, Sam wrote:", or, in Outlook, a block that says who sent
//! the earlier message and when ("From: …", "Sent: …"), in the language Outlook runs in.
//! A chat has marks of its own, which [`written_out`] writes as its screen shows them, and
//! a mail program puts the address of a link after its words ([`without_addresses`]).
//! What a program puts before a subject ("Re:", "Canceled:") is not the author's either.

use std::collections::BTreeMap;

use kernel::nouns::{Event, Value};

use super::automated::{ANSWERED, by_subject};

/// The field of a record that names the people its text mentions by user ID, as a JSON
/// object of names by ID.
pub const MENTIONS: &str = "mentions";

/// What Outlook calls the first lines of that block: who sent the earlier message, when,
/// and what it was about.
const FROM: &[&str] = &["from", "发件人", "寄件者"];
const SENT: &[&str] = &["sent", "date", "发送时间", "日期", "寄件日期"];
const SUBJECT: &[&str] = &["subject", "主题", "主旨"];

/// How many lines of the block are read for its subject.
const BLOCK: usize = 6;

/// What starts the joining details a meeting invitation ends with.
const JOINING: &[&str] = &["microsoft teams need help?", "microsoft teams meeting"];

/// What a mail program puts before the subject of a reply and of a message passed on.
const PASSED_ON: &[&str] = &["re", "fw", "fwd", "回复", "答复", "回覆", "转发", "轉寄"];

/// What a calendar puts before the title of an event it writes to someone about.
const CALENDAR: &[&str] = &[
    "invitation",
    "updated invitation",
    "new time proposed",
    "accepted",
    "tentative",
    "tentatively accepted",
    "declined",
    "canceled",
    "cancelled",
    "canceled event",
];

/// What stands before the first colon of a subject, in lower case, and what follows it.
fn before(subject: &str) -> Option<(String, &str)> {
    let (before, after) = subject.split_once([':', '：'])?;
    Some((before.trim().to_lowercase(), after.trim()))
}

/// What a subject is about: "River survey" for "RE: FW: River survey" and for "Canceled:
/// River survey".
pub fn topic_of(subject: &str) -> &str {
    let mut topic = subject.trim();
    while let Some((put, rest)) = before(topic)
        && !rest.is_empty()
        && [PASSED_ON, CALENDAR, &ANSWERED].concat().contains(&&*put)
    {
        topic = rest;
    }
    topic
}

/// Whether a program wrote this mail in its sender's name: a mail program that answered by
/// itself, or a calendar. A calendar's mail holds nothing but how to join, or nothing at all
/// under a subject that only a calendar writes.
pub fn by_program(subject: &str, body: &str) -> bool {
    by_subject(subject).is_some()
        || said(body).trim().is_empty()
            && (!body.trim().is_empty()
                || before(subject).is_some_and(|(put, _)| CALENDAR.contains(&&*put)))
}

/// The text without what it quotes, its signature and a meeting's joining details.
pub fn own_text(text: &str) -> String {
    // A chat hands over its ">" as "&gt;".
    let quoted = |line: &str| line.starts_with('>') || line.starts_with("&gt;");
    let own = above_quote(text).lines();
    own.filter(|line| !quoted(line.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What to show as the words of a message: its author's own, or all of it when it only
/// passes another message on. An invitation of nothing but joining details says nothing.
pub fn said(text: &str) -> String {
    let own = own_text(text);
    let first = text
        .lines()
        .find(|l| l.contains(|c: char| c != '_' && !c.is_whitespace()));
    if own.trim().is_empty() && !first.is_some_and(joining) {
        text.to_owned()
    } else {
        own
    }
}

/// Whether a line starts a meeting's joining details.
fn joining(line: &str) -> bool {
    JOINING.contains(&&*without_links(line))
}

/// What a message's author wrote, as a person reads it: [`said`], with a chat's marks
/// written out, the people it mentions named, and no address behind a mail's words. `None`
/// when it holds no words.
pub fn words_of(e: &Event) -> Option<String> {
    let body = said(e.fields.get("body_text")?.as_text()?);
    let words = if of_a_chat(e) {
        written_out(&body, &mentioned(e))
    } else {
        without_addresses(&body)
    };
    (!words.trim().is_empty()).then_some(words)
}

/// Whether a message was written in a chat.
pub fn of_a_chat(e: &Event) -> bool {
    e.fields.contains_key("channel_id")
}

/// The names a record gives the people its text mentions, by user ID.
pub fn mentioned(e: &Event) -> BTreeMap<String, String> {
    let names = e.fields.get(MENTIONS).and_then(Value::as_text);
    names
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default()
}

/// A chat text as its screen shows it. Slack writes a mention, a channel and a link
/// between "<" and ">", often with the words to show after a "|", and "&", "<" and ">"
/// of the author's own as "&amp;", "&lt;" and "&gt;". `names` are the people by user ID.
pub fn written_out(text: &str, names: &BTreeMap<String, String>) -> String {
    // "&amp;" last, so that "&amp;lt;" stays the "&lt;" its author wrote.
    marks(text, |inside, _| mark(inside, names))
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// A mail's text without the address a mail program puts after the words of a link: "the
/// plan<https://…>" reads "the plan". An address that follows no words is shown, as there
/// is nothing else to see. A link with words of its own, "<https://…|the plan>", is a
/// chat's.
pub fn without_addresses(text: &str) -> String {
    marks(text, |inside, before| {
        let address = address(inside).filter(|a| !a.contains('|'))?;
        let alone = |c: char| c.is_whitespace() || "([\"'“‘（【".contains(c);
        let alone = before.is_empty() || before.ends_with(alone);
        Some(if alone { address } else { "" }.to_owned())
    })
}

/// A text in which each mark, a "<" to the next ">", is written as `shown` gives it from
/// what is inside and from the text before it. One it gives nothing for stays as it is.
fn marks(text: &str, shown: impl Fn(&str, &str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        let written = from
            .find('>')
            .and_then(|end| Some((shown(&from[1..end], &out)?, end)));
        if let Some((written, end)) = written {
            out.push_str(&written);
            rest = &from[end + 1..];
        } else {
            out.push('<');
            rest = &from[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The address a link leads to, as a person writes it.
fn address(link: &str) -> Option<&str> {
    let is = |scheme: &&str| link.starts_with(*scheme);
    ["http://", "https://", "mailto:"]
        .iter()
        .any(is)
        .then(|| link.trim_start_matches("mailto:"))
}

/// What one mark shows, or `None` when it is not one.
fn mark(inside: &str, names: &BTreeMap<String, String>) -> Option<String> {
    let (what, label) = match inside.split_once('|') {
        Some((what, label)) => (what, Some(label).filter(|l| !l.trim().is_empty())),
        None => (inside, None),
    };
    if let Some(id) = what.strip_prefix('@') {
        return Some(format!(
            "@{}",
            names.get(id).map(String::as_str).or(label).unwrap_or(id)
        ));
    }
    if let Some(id) = what.strip_prefix('#') {
        return Some(format!("#{}", label.unwrap_or(id)));
    }
    if let Some(what) = what.strip_prefix('!') {
        // "<!here>", "<!subteam^S1|@survey>", "<!date^1^…|3 May>".
        return Some(label.map_or_else(|| format!("@{what}"), str::to_owned));
    }
    address(what).map(|address| label.unwrap_or(address).to_owned())
}

/// The text down to the earlier message it quotes, its signature or a meeting's joining
/// details. Lines quoted one by one, with ">", are still in it.
pub fn above_quote(text: &str) -> &str {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut end = 0;
    for (n, line) in lines.iter().enumerate() {
        let said = line.trim();
        if said == "--"
            || joining(said)
            || introduces(said, lines.get(n + 1).map_or("", |next| next.trim()))
            || heads(&lines[n..])
        {
            break;
        }
        end += line.len();
    }
    // Outlook rules a line above what it quotes.
    text[..end].trim_end_matches(|c: char| c == '_' || c.is_whitespace())
}

/// A line in lower case, without the addresses a mail program puts after a link's words.
fn without_links(line: &str) -> String {
    let words = line.split_whitespace().map(|w| match w.find("<http") {
        Some(at) if w.ends_with('>') => &w[..at],
        _ => w,
    });
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    words.join(" ").to_lowercase()
}

/// "On Mon, 30 Mar 2026, Sam wrote:", which a long name breaks in two, or "-----Original
/// Message-----".
fn introduces(line: &str, next: &str) -> bool {
    let line = line.to_lowercase();
    let wrote = |s: &str| s.ends_with("wrote:");
    line.starts_with("-----original message")
        || line.starts_with("on ") && (wrote(&line) || wrote(&next.to_lowercase()))
        || line.ends_with("写道：")
        || line.ends_with("写道:")
}

/// A line's label and what follows it: "Sent" and "Monday" in "Sent: Monday".
fn label(line: &str) -> Option<(String, String)> {
    let (label, rest) = line.split_once([':', '：'])?;
    let label = label.trim().trim_matches('*').to_lowercase();
    Some((label, rest.to_lowercase()))
}

/// Whether the first of these lines starts the block Outlook puts above an earlier
/// message. A list of the author's own can start "From: … Date: …" too, so the block needs
/// the sender's address or a subject as well.
fn heads(lines: &[&str]) -> bool {
    let labelled =
        |names: &[&str], line: &str| label(line).is_some_and(|(l, _)| names.contains(&&*l));
    let Some((_, rest)) = label(lines[0]).filter(|(l, _)| FROM.contains(&&**l)) else {
        return false;
    };
    // Some connectors hand the whole block over as one line.
    let within = |names: &[&str]| names.iter().any(|n| rest.contains(&format!(" {n}:")));
    let mut block = lines[1..]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .take(BLOCK);
    let sent = within(SENT) || block.next().is_some_and(|l| labelled(SENT, l));
    sent && (rest.contains('@') || within(SUBJECT) || block.any(|l| labelled(SUBJECT, l)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_keeps_only_what_its_author_wrote() {
        for (from, quoted) in [
            (
                "Outlook on Windows",
                "________________________________\n\nFrom: Sam Rivera <sam@example.com>\n\
                 Sent: Wednesday, December 9, 2026 11:00 AM\nTo: Maya Lin <maya@example.com>\n\
                 Subject: Survey map\n\nIs the survey map done?",
            ),
            (
                "Outlook on a Mac, with no address",
                "From: Sam Rivera\nDate: Tuesday, December 8, 2026 at 3:10 PM\n\
                 To: Maya Lin\nCc: Dan Ortiz\nSubject: Survey map\n\nIs the survey map done?",
            ),
            (
                "Outlook in Chinese",
                "发件人: Sam Rivera <sam@example.com>\n发送时间: 2026年12月15日 10:20\n\
                 收件人: Maya Lin <maya@example.com>\n主题: Survey map\n\nIs the survey map done?",
            ),
            (
                "Outlook in traditional Chinese, with wide colons",
                "寄件者：Sam Rivera\n寄件日期：2026年12月15日 10:20\n收件者：Maya Lin\n\
                 主旨：Survey map\n\nIs the survey map done?",
            ),
            (
                "a block a connector put on one line",
                "From: Sam Rivera <sam@example.com> Sent: Wednesday, December 9, 2026 11:00 AM \
                 To: Maya Lin <maya@example.com> Subject: Survey map Is the survey map done?",
            ),
            (
                "Gmail",
                "On Mon, 30 Mar 2026 at 09:12, Sam wrote:\n> Is the survey map done?",
            ),
            (
                "Gmail, wrapped",
                "On Mon, 30 Mar 2026 at 09:12, Sam Rivera <sam.rivera@example.com>\nwrote:\n\
                 > Is the survey map done?",
            ),
            (
                "Gmail, wrapped inside the address",
                "On Mon, 30 Mar 2026 at 09:12, Samantha Rivera-Quill <\n\
                 samantha.rivera.quill@example.com> wrote:\n> Is the survey map done?",
            ),
            (
                "Gmail in Chinese",
                "Sam Rivera <sam@example.com> 于2026年3月30日周一 09:12写道：\n\
                 > Is the survey map done?",
            ),
            (
                "an older Outlook",
                "-----Original Message-----\nFrom: Sam Rivera\n\nIs the survey map done?",
            ),
            ("a signature", "--\nMaya Lin\nDid you know we moved?"),
        ] {
            assert_eq!(
                own_text(&format!("Yes, it is done.\n\nMaya\n\n{quoted}")),
                "Yes, it is done.\n\nMaya",
                "{from}"
            );
        }
        // Answers written between quoted lines are the author's.
        assert_eq!(
            own_text("> Is it done?\nYes.\n> When?\nToday."),
            "Yes.\nToday."
        );
        // Slack hands over the mark of a quoted line as "&gt;".
        assert_eq!(own_text("&gt; Is it done?\nYes."), "Yes.");
        // A message that only passes another one on has no words of its author's.
        let passed_on = "From: Sam <sam@example.com>\nSent: Monday\n\nDone?";
        assert_eq!(own_text(passed_on), "");
        assert_eq!(said(passed_on), passed_on);
        assert_eq!(said(&format!("See below.\n\n{passed_on}")), "See below.");
    }

    #[test]
    fn a_chat_text_reads_as_its_screen_shows_it() {
        let names = BTreeMap::from([("U0SAM".to_owned(), "Sam Rivera".to_owned())]);
        for (stored, shown) in [
            ("<@U0SAM> can you look?", "@Sam Rivera can you look?"),
            ("ask <@U0KIM|kim> or <@U0INES>", "ask @kim or @U0INES"),
            ("<https://example.com/maps/7|map tiles v7>", "map tiles v7"),
            (
                "see <https://example.com/a?b=1&amp;c=2>",
                "see https://example.com/a?b=1&c=2",
            ),
            (
                "<mailto:maya@example.com|maya@example.com>",
                "maya@example.com",
            ),
            ("<!here> in <#C0CEDAR|cedar>", "@here in #cedar"),
            ("<!subteam^S0|@survey> done", "@survey done"),
            ("256 &amp; not 512, x &lt; y", "256 & not 512, x < y"),
            ("a < b and b > c", "a < b and b > c"),
        ] {
            assert_eq!(written_out(stored, &names), shown);
        }
    }

    /// "Kim Lee<mailto:kim@example.com>" was shown as it is stored, and in the words of an
    /// ask the address ran into the name.
    #[test]
    fn a_mail_reads_without_the_addresses_behind_its_words() {
        for (stored, shown) in [
            (
                "@Kim Lee<mailto:kim@example.com> has the plan<https://example.com/a?b=1>.",
                "@Kim Lee has the plan.",
            ),
            // Nothing else shows where it leads.
            (
                "See <https://example.com/doc> (<https://example.com/old>)",
                "See https://example.com/doc (https://example.com/old)",
            ),
            ("<mailto:kim@example.com>", "kim@example.com"),
            // An address of the author's own, a sign and a mark that never ends stay.
            (
                "Kim <kim@example.com>, a < b & c > d",
                "Kim <kim@example.com>, a < b & c > d",
            ),
            ("the plan<https://exa", "the plan<https://exa"),
            (
                "see <https://example.com/7|the plan>",
                "see <https://example.com/7|the plan>",
            ),
        ] {
            assert_eq!(without_addresses(stored), shown);
        }
    }

    #[test]
    fn the_joining_details_of_a_meeting_are_not_its_authors_words() {
        for joining in [
            "________________________________\nMicrosoft Teams Need help?\nJoin the meeting now",
            "Microsoft Teams Need help? <https://help.example.com/join>\nJoin the meeting now",
            "Microsoft Teams meeting\nJoin on your computer, mobile app or room device",
        ] {
            assert_eq!(
                own_text(&format!("Can you bring the map?\n\n{joining}")),
                "Can you bring the map?"
            );
            assert_eq!(said(joining), "");
        }
    }

    #[test]
    fn a_subject_is_about_one_thing_whatever_a_program_puts_before_it() {
        for (subject, thing) in [
            ("River survey", "River survey"),
            ("Re: River survey", "River survey"),
            ("RE: FW: re: River survey", "River survey"),
            ("Canceled: River survey", "River survey"),
            ("Fwd: Accepted: River survey", "River survey"),
            ("New Time Proposed: River survey", "River survey"),
            ("Automatic reply: River survey", "River survey"),
            ("答复：转发: River survey", "River survey"),
            // A colon of the author's own stays, and so does a subject that is only a mark.
            ("Survey: what is left", "Survey: what is left"),
            ("Re: Survey: what is left", "Survey: what is left"),
            ("Canceled:", "Canceled:"),
            ("", ""),
        ] {
            assert_eq!(topic_of(subject), thing, "{subject}");
        }
    }

    #[test]
    fn a_program_wrote_the_mail_that_holds_no_word_of_its_sender() {
        let joining = "____\nMicrosoft Teams meeting\nJoin: https://meet.example.com/1";
        let asked = format!("Can you bring the map?\n\n{joining}");
        for (subject, body, program) in [
            ("River survey", joining, true),
            ("Canceled: River survey", joining, true),
            ("Canceled: River survey", "", true),
            ("Accepted: River survey", " \n", true),
            ("Automatic reply: River survey", "I am away.", true),
            ("River survey", &asked, false),
            ("Canceled: River survey", "I am ill. Is Friday fine?", false),
            // All of a short mail can stand in its subject.
            ("Can you send the map?", "", false),
            ("Re: River survey", "", false),
        ] {
            assert_eq!(by_program(subject, body), program, "{subject}: {body}");
        }
    }

    #[test]
    fn a_list_of_the_authors_own_is_not_a_quoted_message() {
        for own in [
            "Can you book my train?\nFrom: Harbor\nDate: 3 May\nTo: Cedar Hill\n\
             Can you book a room as well?",
            "From: the survey team\n\nCan you send the map?",
            "On Monday the team wrote: all done. Can you check it?",
            "Section one\n____\nCan you send the map?",
        ] {
            assert_eq!(own_text(own), own);
        }
    }
}
