use super::*;
use crate::files::{automated, decimal, envelope::Transaction};
use std::collections::{BTreeMap, BTreeSet};

/// A Slack connection to your direct messages instead of one channel.
const SLACK_DIRECT: &str = "direct";
/// A Slack connection to the messages that mention you instead of one channel.
const SLACK_MENTIONS: &str = "mentions";
/// How far back a later Slack read looks for threads with new replies.
const THREAD_DAYS: i64 = 7;
/// How far back the first read of your direct messages or mentions goes.
const FIRST_DAYS: i64 = 30;

/// What one Slack read has found so far: each message once, and the latest time read.
struct Chat {
    events: Vec<Event>,
    seen: BTreeSet<String>,
    latest: String,
}
impl Chat {
    fn add(&mut self, channel: &str, ts: &str, e: Event) {
        if self.seen.insert(format!("{channel}/{ts}")) {
            if ts > self.latest.as_str() {
                self.latest = ts.into();
            }
            self.events.push(e);
        }
    }
}
/// Slack times are seconds with six decimals, so as text they sort as numbers do.
fn after(ts: &str, mark: &str) -> bool {
    mark.is_empty() || ts > mark
}
fn seconds(ts: &str) -> Result<i64, String> {
    ts.split('.')
        .next()
        .unwrap_or_default()
        .parse()
        .map_err(|_| "Invalid Slack time.".into())
}
/// Slack names a direct message's channel with a leading `D`.
fn direct(channel: &str) -> bool {
    channel.starts_with('D')
}
/// The user IDs a Slack text mentions, `<@U…>` or `<@U…|name>`, once each in order.
/// `<!here>`, `<!channel>` and `<!everyone>` name nobody.
fn mentioned(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for part in text.split("<@").skip(1) {
        let Some(end) = part.find(['>', '|']) else {
            continue;
        };
        let id = &part[..end];
        if !id.is_empty() && !out.iter().any(|o| o == id) {
            out.push(id.into());
        }
    }
    out
}
fn refused(method: &str) -> String {
    match method {
        "users.conversations" | "conversations.info" => {
            "Slack would not say who is in your direct messages. Sign in with a token that also has im:read."
        }
        "search.messages" => {
            "Slack refused the search. Sign in with a token that also has search:read."
        }
        _ => "Slack refused the read. Check the channel ID and sign in with a history token.",
    }
    .into()
}
impl Reader<'_> {
    pub(super) fn simplefin(&self, from: &Cursor) -> Result<Batch, String> {
        let url = format!("{}/accounts", self.config.address.trim_end_matches('/'));
        let mut since = from.watermark.0.saturating_sub(86400).max(0);
        if from.position.is_empty() {
            since = (self.now.0 - 60 * 86400).max(0);
        }
        let v = self
            .get(
                &url,
                &[("start-date", &since.to_string()), ("pending", "1")],
            )?
            .json()?;
        if v["errors"].as_array().is_some_and(|v| !v.is_empty()) {
            return Err(
                "SimpleFIN reported a connection error. Reconnect the account in SimpleFIN.".into(),
            );
        }
        let mut events = vec![];
        for a in rows(&v, "accounts")? {
            let account = field(a, "id")?;
            if !self.config.container.is_empty() && account != self.config.container {
                continue;
            }
            for item in rows(a, "transactions")? {
                let posted = item["posted"].as_i64().ok_or("Missing transaction date.")?;
                let pending = item["pending"] == true || posted == 0;
                let at = if posted == 0 {
                    Time(item["transacted_at"].as_i64().unwrap_or(self.now.0))
                } else {
                    Time(posted)
                };
                let date = jiff::Timestamp::from_second(at.0)
                    .map_err(|_| "Invalid transaction date.")?
                    .to_zoned(jiff::tz::TimeZone::UTC)
                    .date()
                    .to_string();
                let t = Transaction {
                    account: account.into(),
                    currency: a["currency"].as_str().map(String::from),
                    date,
                    amount: decimal::parse(field(item, "amount")?, false)
                        .map_err(|_| "Invalid transaction amount.")?,
                    counterparty: field(item, "description")?.into(),
                    memo: item["memo"].as_str().map(String::from),
                    pending,
                    source_line: 0,
                };
                events.push(self.event(
                    from,
                    &format!("{account}/{}", field(item, "id")?),
                    at,
                    None,
                    Body::Transaction(t),
                ));
            }
        }
        Ok((events, self.now.0.to_string()))
    }
    /// Slack (#130): one channel, your direct messages ([`SLACK_DIRECT`]) or the
    /// messages that mention you ([`SLACK_MENTIONS`]), with the replies in their
    /// threads. A message is `<channel>/<ts>`. A reply names its parent as its thread;
    /// any other message in a channel starts a thread of its own, and a direct message
    /// is one conversation, named by its channel. A message is to the other person in a
    /// direct message, to the people it mentions in a channel, and to nobody otherwise.
    pub(super) fn slack(&self, from: &Cursor) -> Result<Batch, String> {
        let mut chat = Chat {
            events: vec![],
            seen: BTreeSet::new(),
            latest: from.position.clone(),
        };
        match self.config.container.as_str() {
            SLACK_DIRECT => {
                let floor = self.slack_floor(&from.position, Some(FIRST_DAYS))?;
                let mut ims = vec![];
                self.slack_pages(
                    "users.conversations",
                    &[
                        ("types", "im"),
                        ("exclude_archived", "true"),
                        ("limit", "200"),
                    ],
                    "channels",
                    |c| {
                        ims.push((field(c, "id")?.to_owned(), field(c, "user")?.to_owned()));
                        Ok(())
                    },
                )?;
                for (channel, person) in ims {
                    self.slack_channel(from, &floor, &channel, Some(&person), &mut chat)?;
                }
            }
            SLACK_MENTIONS => {
                let floor = self.slack_floor(&from.position, Some(FIRST_DAYS))?;
                self.slack_mentions(from, &floor, &mut chat)?;
            }
            channel => {
                let floor = self.slack_floor(&from.position, None)?;
                let person = if direct(channel) {
                    Some(self.slack_person(channel)?)
                } else {
                    None
                };
                self.slack_channel(from, &floor, channel, person.as_deref(), &mut chat)?;
            }
        }
        Ok((chat.events, chat.latest))
    }
    /// Where a read starts. A later read goes back [`THREAD_DAYS`] before the last one,
    /// for threads that may have new replies; a first read, `first_days` back, or to the
    /// start of the channel.
    fn slack_floor(&self, since: &str, first_days: Option<i64>) -> Result<String, String> {
        if since.is_empty() {
            return Ok(first_days
                .map(|days| (self.now.0 - days * 86_400).to_string())
                .unwrap_or_default());
        }
        Ok((seconds(since)? - THREAD_DAYS * 86_400).to_string())
    }
    /// One channel: each message since the last read, and new replies in the threads
    /// started since `floor`.
    fn slack_channel(
        &self,
        from: &Cursor,
        floor: &str,
        channel: &str,
        person: Option<&str>,
        chat: &mut Chat,
    ) -> Result<(), String> {
        let since = from.position.as_str();
        let mut args = vec![("channel", channel), ("limit", "100")];
        if !floor.is_empty() {
            args.push(("oldest", floor));
        }
        let mut threads = vec![];
        self.slack_pages("conversations.history", &args, "messages", |item| {
            let ts = field(item, "ts")?;
            if after(ts, since) {
                chat.add(
                    channel,
                    ts,
                    self.slack_message(from, channel, person, item)?,
                );
            }
            if item["reply_count"].as_u64().is_some_and(|n| n > 0)
                && item["thread_ts"].as_str() == Some(ts)
                && item["latest_reply"]
                    .as_str()
                    .is_none_or(|r| after(r, since))
            {
                threads.push(ts.to_owned());
            }
            Ok(())
        })?;
        for root in threads {
            self.slack_thread(from, channel, person, &root, None, chat)?;
        }
        Ok(())
    }
    /// The messages of the thread `ts` is in that came after the last read, from `first`
    /// on if given.
    fn slack_thread(
        &self,
        from: &Cursor,
        channel: &str,
        person: Option<&str>,
        ts: &str,
        first: Option<&str>,
        chat: &mut Chat,
    ) -> Result<(), String> {
        let since = from.position.as_str();
        let mut args = vec![("channel", channel), ("ts", ts), ("limit", "100")];
        if !since.is_empty() {
            args.push(("oldest", since));
        }
        self.slack_pages("conversations.replies", &args, "messages", |item| {
            let ts = field(item, "ts")?;
            if after(ts, since) && first.is_none_or(|f| ts >= f) {
                chat.add(
                    channel,
                    ts,
                    self.slack_message(from, channel, person, item)?,
                );
            }
            Ok(())
        })
    }
    /// The messages that mention you, found back to `floor`, each with the rest of its
    /// thread that came after the last read.
    fn slack_mentions(&self, from: &Cursor, floor: &str, chat: &mut Chat) -> Result<(), String> {
        let query = format!("<@{}>", self.config.account);
        let mut found = vec![];
        for page in 1..=100u64 {
            let number = page.to_string();
            let v = self
                .get(
                    "https://slack.com/api/search.messages",
                    &[
                        ("query", &query),
                        ("sort", "timestamp"),
                        ("sort_dir", "desc"),
                        ("count", "100"),
                        ("page", &number),
                    ],
                )?
                .json()?;
            if v["ok"] != true {
                return Err(refused("search.messages"));
            }
            let mut older = false;
            for m in rows(&v["messages"], "matches")? {
                let ts = field(m, "ts")?;
                if after(ts, floor) {
                    found.push((field(&m["channel"], "id")?.to_owned(), ts.to_owned()));
                } else {
                    older = true;
                }
            }
            let pages = v["messages"]["paging"]["pages"].as_u64().unwrap_or(0);
            if older || page >= pages {
                break;
            }
        }
        let mut people: BTreeMap<String, String> = BTreeMap::new();
        for (channel, ts) in found {
            let person = match people.get(&channel) {
                Some(p) => Some(p.clone()),
                None if direct(&channel) => {
                    let p = self.slack_person(&channel)?;
                    people.insert(channel.clone(), p.clone());
                    Some(p)
                }
                None => None,
            };
            self.slack_thread(from, &channel, person.as_deref(), &ts, Some(&ts), chat)?;
        }
        Ok(())
    }
    /// The other person in a direct message.
    fn slack_person(&self, channel: &str) -> Result<String, String> {
        let v = self
            .get(
                "https://slack.com/api/conversations.info",
                &[("channel", channel)],
            )?
            .json()?;
        if v["ok"] != true {
            return Err(refused("conversations.info"));
        }
        Ok(field(&v["channel"], "user")?.into())
    }
    /// Every page of a Slack list.
    fn slack_pages(
        &self,
        method: &str,
        args: &[(&str, &str)],
        list: &str,
        mut each: impl FnMut(&Json) -> Result<(), String>,
    ) -> Result<(), String> {
        let url = format!("https://slack.com/api/{method}");
        let mut page = String::new();
        for _ in 0..10000 {
            let v = {
                let mut query = args.to_vec();
                if !page.is_empty() {
                    query.push(("cursor", &page));
                }
                self.get(&url, &query)?.json()?
            };
            if v["ok"] != true {
                return Err(refused(method));
            }
            for item in rows(&v, list)? {
                each(item)?;
            }
            page = v["response_metadata"]["next_cursor"]
                .as_str()
                .unwrap_or_default()
                .into();
            if page.is_empty() {
                return Ok(());
            }
        }
        Err("Too many Slack pages.".into())
    }
    /// One Slack message of `channel`, whose other person is `person` in a direct message.
    fn slack_message(
        &self,
        from: &Cursor,
        channel: &str,
        person: Option<&str>,
        item: &Json,
    ) -> Result<Event, String> {
        let ts = field(item, "ts")?;
        let native = format!("{channel}/{ts}");
        let thread = match item["thread_ts"].as_str() {
            Some(root) if root != ts => format!("{channel}/{root}"),
            _ if person.is_some() => channel.to_owned(),
            _ => native.clone(),
        };
        let sender = item["user"]
            .as_str()
            .or_else(|| item["bot_id"].as_str())
            .unwrap_or("Slack");
        let text = item["text"].as_str().unwrap_or_default();
        let mut msg = self.message(&thread, sender, text);
        msg.channel_id = Some(channel.into());
        // An app or integration posts with a bot id, with or without a user.
        if item["bot_id"].is_string() {
            msg.automated = Some(automated::BOT_ID.into());
        }
        msg.recipients.to = match person {
            Some(p) if msg.is_from_self => vec![p.into()],
            Some(_) => vec![self.config.account.clone()],
            None => mentioned(text),
        };
        Ok(self.event(from, &native, Time(seconds(ts)?), None, Body::Message(msg)))
    }
    // Receive-only adapter for a user-operated bridge. Never link a device,
    // send, acknowledge a read or follow a URL from the returned messages.
    pub(super) fn whatsapp(&self, from: &Cursor) -> Result<Batch, String> {
        let url = format!("{}/messages", self.config.address.trim_end_matches('/'));
        let v = self
            .get(
                &url,
                &[("cursor", &from.position), ("chat", &self.config.container)],
            )?
            .json()?;
        let mut events = vec![];
        for item in rows(&v, "messages")? {
            if item
                .get("chat")
                .is_some_and(|chat| chat != &self.config.container)
            {
                return Err("The bridge returned a different chat. Check the chat ID.".into());
            }
            let msg = self.message(
                &self.config.container,
                field(item, "sender")?,
                field(item, "text")?,
            );
            events.push(self.event(
                from,
                field(item, "id")?,
                Time(item["timestamp"].as_i64().ok_or("Missing message time.")?),
                None,
                Body::Message(msg),
            ));
        }
        Ok((events, field(&v, "cursor")?.into()))
    }
}
