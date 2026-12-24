//! Machine senders (issue #128, sentence 1): a message is marked automated when its mail
//! headers say a machine sent it (`Auto-Submitted`, `List-Id`, `Precedence: bulk`, how to
//! unsubscribe: issue #330, or a code host's own header: issue #233), when
//! its sender is a no-reply or bot address, when its subject says a mail program answered
//! by itself, or when a chat message carries a bot id.
//!
//! The mark is the reason in a few words. The envelope keeps it on the record as
//! `automated: true` and `automated_by: <reason>`. A marked record is stored and can be
//! cited like any other; what reads records as a person's message skips it.

/// The reason a chat message is marked: it carries a bot id.
pub const BOT_ID: &str = "bot id";

/// The reason a handed-in record is marked: the agent that read it said so.
pub const AGENT: &str = "marked by the agent";

/// The headers a code host puts on its notices, whatever address it sends from: why it
/// wrote to you, when it says, else the project. The mark names the header and the
/// reason, and a pack's mail layouts read it.
const HOST: [&str; 3] = [
    "X-GitLab-NotificationReason",
    "X-GitHub-Reason",
    "X-GitLab-Project",
];

/// Why mail headers say a machine sent the message, if they do. `header` gives a
/// header's raw value by name.
///
/// - A code host's own header ([`HOST`]).
/// - `Auto-Submitted` with any value but `no` (RFC 3834).
/// - `List-Id`: sent through a mailing list (RFC 2919).
/// - `Precedence: bulk`, `list` or `junk`.
/// - `List-Unsubscribe-Post` (RFC 8058) or `List-Unsubscribe` (RFC 2369): sent to many,
///   who can each leave.
pub fn by_headers(header: impl Fn(&'static str) -> Option<String>) -> Option<String> {
    let value = |name: &'static str| {
        header(name)
            .map(|v| {
                v.split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase()
            })
            .filter(|v| !v.is_empty())
    };
    for name in HOST {
        if let Some(v) = value(name) {
            return Some(if name == "X-GitLab-Project" {
                name.to_owned()
            } else {
                format!("{name}: {v}")
            });
        }
    }
    if let Some(v) = value("Auto-Submitted")
        && v != "no"
    {
        return Some(format!("Auto-Submitted: {v}"));
    }
    if value("List-Id").is_some() {
        return Some("List-Id".into());
    }
    if let Some(v @ ("bulk" | "list" | "junk")) = value("Precedence").as_deref() {
        return Some(format!("Precedence: {v}"));
    }
    ["List-Unsubscribe-Post", "List-Unsubscribe"]
        .into_iter()
        .find(|name| value(name).is_some())
        .map(str::to_owned)
}

/// Why a sender's address is a machine's, if it is: a no-reply address
/// (`noreply@`, `no-reply@`, `do_not_reply@`, `alerts-noreply@`), or a bot's (`bot@`,
/// `ci-bot@`, `bot.alerts@`, `name[bot]@`, `mailer-daemon@`). Only the part before `@`
/// is read, so a person's address at a no-reply domain is not marked.
pub fn by_address(sender: &str) -> Option<&'static str> {
    let handle = sender.trim().to_lowercase();
    let local = handle.rsplit_once('@').map_or(handle.as_str(), |(l, _)| l);
    let compact: String = local.chars().filter(|c| c.is_alphanumeric()).collect();
    if compact.contains("noreply") || compact.contains("donotreply") {
        return Some("no-reply address");
    }
    let bot = local.contains("[bot]")
        || compact == "mailerdaemon"
        || local
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "bot");
    bot.then_some("bot address")
}

/// The reason a message is marked whose subject says a mail program answered by itself.
const ANSWER: &str = "automatic reply";

/// What a mail program puts before the subject it answers by itself.
pub(super) const ANSWERED: [&str; 6] = [
    "automatic reply",
    "auto-reply",
    "autoreply",
    "out of office autoreply",
    "自动答复",
    "自動回覆",
];

/// Why a subject says a mail program answered by itself, if it does. Some connectors hand
/// over no headers, and the subject is then all that tells.
pub fn by_subject(subject: &str) -> Option<&'static str> {
    let (before, _) = subject.split_once([':', '：'])?;
    ANSWERED
        .contains(&before.trim().to_lowercase().as_str())
        .then_some(ANSWER)
}

/// Whether a record was marked for this because a mail program answered for its sender,
/// such as while they are away. The sender can still be a person.
pub fn is_answer(why: &str) -> bool {
    why == ANSWER || why == "Auto-Submitted: auto-replied"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subject_that_says_a_mail_program_answered() {
        for said in [
            "Automatic reply: Station keys",
            "AUTOMATIC REPLY: Station keys",
            "Out of Office AutoReply: Station keys",
            "自动答复: Station keys",
            "自動回覆：Station keys",
        ] {
            assert_eq!(by_subject(said), Some("automatic reply"), "{said}");
        }
        for person in [
            "Re: Station keys",
            "Automatic reply settings",
            "Re: Automatic reply: Station keys",
            "",
        ] {
            assert_eq!(by_subject(person), None, "{person}");
        }
    }

    fn headers<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&'static str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn headers_that_say_a_machine_sent_it() {
        let says = |pairs: &[(&str, &str)]| by_headers(headers(pairs));
        assert_eq!(
            says(&[("Auto-Submitted", " Auto-Generated ")]).as_deref(),
            Some("Auto-Submitted: auto-generated")
        );
        assert_eq!(
            says(&[("Auto-Submitted", "auto-replied; owner=maya")]).as_deref(),
            Some("Auto-Submitted: auto-replied")
        );
        assert_eq!(says(&[("Auto-Submitted", "no")]), None);
        assert_eq!(
            says(&[
                ("Auto-Submitted", "auto-generated"),
                ("X-GitLab-Project", "atlas"),
                ("X-GitLab-NotificationReason", "review_requested"),
            ])
            .as_deref(),
            Some("X-GitLab-NotificationReason: review_requested")
        );
        assert_eq!(
            says(&[("X-GitLab-Project", "atlas")]).as_deref(),
            Some("X-GitLab-Project")
        );
        assert_eq!(
            says(&[("List-Id", "<builds.code.test>")]).as_deref(),
            Some("List-Id")
        );
        assert_eq!(
            says(&[("Precedence", "Bulk")]).as_deref(),
            Some("Precedence: bulk")
        );
        assert_eq!(says(&[("Precedence", "first-class")]), None);
        // An offer names how to leave it. The one-click header says more than the plain
        // one, and a list's own headers say more than either.
        let leave = ("List-Unsubscribe", "<https://shop.test/leave?u=1>");
        let one_click = ("List-Unsubscribe-Post", "List-Unsubscribe=One-Click");
        assert_eq!(says(&[leave]).as_deref(), Some("List-Unsubscribe"));
        assert_eq!(
            says(&[leave, one_click]).as_deref(),
            Some("List-Unsubscribe-Post")
        );
        assert_eq!(
            says(&[leave, one_click, ("List-Id", "<plan.example.org>")]).as_deref(),
            Some("List-Id")
        );
        assert_eq!(
            says(&[leave, ("Precedence", "list")]).as_deref(),
            Some("Precedence: list")
        );
        assert_eq!(says(&[("List-Unsubscribe", " ")]), None);
        assert_eq!(says(&[("Subject", "Bulk order")]), None);
        assert_eq!(says(&[]), None);
    }

    #[test]
    fn no_reply_and_bot_addresses_but_not_people() {
        for a in [
            "noreply@code.test",
            "No-Reply@it.example.org",
            "do_not_reply@example.org",
            "alerts-noreply@example.org",
        ] {
            assert_eq!(by_address(a), Some("no-reply address"), "{a}");
        }
        for a in [
            "bot@example.org",
            "ci-bot@code.test",
            "bot.alerts@example.org",
            "builder[bot]@code.test",
            "MAILER-DAEMON@example.org",
            "deploy-bot",
        ] {
            assert_eq!(by_address(a), Some("bot address"), "{a}");
        }
        for a in [
            "maya@example.org",
            "talbot@example.org",
            "abbott@example.org",
            "maya@noreply.example.org",
            "U12345",
            "",
        ] {
            assert_eq!(by_address(a), None, "{a}");
        }
    }
}
