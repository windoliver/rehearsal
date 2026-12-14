use super::*;
use crate::files::{automated, decimal, envelope::Transaction};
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
    pub(super) fn slack(&self, from: &Cursor) -> Result<Batch, String> {
        let mut events = vec![];
        let mut latest = from.position.clone();
        let mut page = String::new();
        for _ in 0..10000 {
            let mut args = vec![
                ("channel", self.config.container.as_str()),
                ("limit", "100"),
            ];
            if !page.is_empty() {
                args.push(("cursor", &page));
            }
            if !from.position.is_empty() {
                args.push(("oldest", &from.position));
            }
            let v = self
                .get("https://slack.com/api/conversations.history", &args)?
                .json()?;
            if v["ok"] != true {
                return Err("Slack refused the read. Check the channel ID and sign in with a history token.".into());
            }
            for item in rows(&v, "messages")? {
                let ts = field(item, "ts")?;
                let at = Time(
                    ts.split('.')
                        .next()
                        .unwrap()
                        .parse()
                        .map_err(|_| "Invalid Slack time.")?,
                );
                if ts > latest.as_str() {
                    latest = ts.into();
                }
                let sender = item["user"]
                    .as_str()
                    .or_else(|| item["bot_id"].as_str())
                    .unwrap_or("Slack");
                let mut msg = self.message(
                    &self.config.container,
                    sender,
                    item["text"].as_str().unwrap_or_default(),
                );
                // An app or integration posts with a bot id, with or without a user.
                if item["bot_id"].is_string() {
                    msg.automated = Some(automated::BOT_ID.into());
                }
                events.push(self.event(from, ts, at, None, Body::Message(msg)));
            }
            page = v["response_metadata"]["next_cursor"]
                .as_str()
                .unwrap_or_default()
                .into();
            if page.is_empty() {
                return Ok((events, latest));
            }
        }
        Err("Too many Slack pages.".into())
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
