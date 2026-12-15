use super::*;
use crate::files::automated;
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use kernel::nouns::EventType;
use std::collections::BTreeMap;

const MAIL: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
/// Marks a sync token from a read that kept the cancelled sittings of repeating events.
/// They used to be dropped, and a sync does not send them again, so a token without the
/// mark is not used: the calendar is read whole once.
const SITTINGS_KEPT: &str = "sittings:";
// Keep the history checkpoint separate from the optional older-mail
// page. A full mailbox takes many polls, and new arrivals must not wait.
#[derive(Default, Serialize, Deserialize)]
struct MailCursor {
    history: String,
    older: Option<String>,
}
impl Reader<'_> {
    fn changes(&self, at: &mut MailCursor, ids: &mut BTreeMap<String, bool>) -> Result<(), String> {
        let mut page = String::new();
        for _ in 0..10000 {
            let mut params = vec![("startHistoryId", at.history.as_str())];
            if !page.is_empty() {
                params.push(("pageToken", &page));
            }
            let response = self.get(&format!("{MAIL}/history"), &params)?;
            if response.status == 404 {
                // The provider no longer holds this checkpoint.
                *at = MailCursor::default();
                ids.clear();
                return Ok(());
            }
            let data = response.json()?;
            for change in data["history"].as_array().into_iter().flatten() {
                for key in ["messagesAdded", "messagesDeleted"] {
                    for item in change[key].as_array().into_iter().flatten() {
                        ids.insert(
                            field(&item["message"], "id")?.into(),
                            key == "messagesDeleted",
                        );
                    }
                }
            }
            let Some(next) = data["nextPageToken"].as_str() else {
                at.history = field(&data, "historyId")?.into();
                return Ok(());
            };
            page = next.into();
        }
        Err("Too many Gmail history pages.".into())
    }
    pub(super) fn gmail(&self, from: &Cursor) -> Result<Batch, String> {
        let mut at = if from.position.starts_with('{') {
            serde_json::from_str::<MailCursor>(&from.position)
                .map_err(|_| "Invalid Gmail cursor.")?
        } else {
            MailCursor {
                history: from.position.clone(),
                older: None,
            }
        };
        let mut ids = BTreeMap::new();
        if !at.history.is_empty() {
            self.changes(&mut at, &mut ids)?;
        }
        if at.history.is_empty() || (at.older.is_some() && ids.len() < 40) {
            if at.history.is_empty() {
                // Capture the checkpoint before listing, so mail received
                // during this request is included in the next poll.
                at.history = field(
                    &self.get(&format!("{MAIL}/profile"), &[])?.json()?,
                    "historyId",
                )?
                .into();
            }
            let mut params = vec![("maxResults", "50")];
            if let Some(older) = &at.older {
                params.push(("pageToken", older));
            }
            let data = self.get(&format!("{MAIL}/messages"), &params)?.json()?;
            for item in data["messages"].as_array().into_iter().flatten() {
                ids.entry(field(item, "id")?.to_string()).or_insert(false);
            }
            at.older = data["nextPageToken"].as_str().map(String::from);
        }
        let position = if at.older.is_some() {
            json!(at).to_string()
        } else {
            at.history
        };
        let mut events = vec![];
        for (id, deleted) in ids {
            if deleted {
                events.push(self.deleted(from, &id));
                continue;
            }
            let raw = self.get(
                &format!("{MAIL}/messages/{}", segment(&id)),
                &[("format", "raw")],
            )?;
            if raw.status == 404 {
                events.push(self.deleted(from, &id));
                continue;
            }
            let v = raw.json()?;
            let encoded = field(&v, "raw")?;
            let bytes = URL_SAFE_NO_PAD
                .decode(encoded)
                .or_else(|_| URL_SAFE.decode(encoded))
                .map_err(|_| "Invalid Gmail encoding.")?;
            let m = mail_parser::MessageParser::default()
                .parse(&bytes)
                .ok_or("Invalid Gmail message.")?;
            let Some(sender) = m.from().and_then(|a| a.first()).and_then(|x| x.address()) else {
                continue;
            };
            let mut message = self.message(
                field(&v, "threadId")?,
                &handle(sender),
                &m.body_text(0).unwrap_or_default().replace("\r\n", "\n"),
            );
            let addresses = |a: Option<&mail_parser::Address>| {
                a.map(|a| a.iter().filter_map(|x| x.address()).map(handle).collect())
                    .unwrap_or_default()
            };
            message.recipients = Recipients {
                to: addresses(m.to()),
                cc: addresses(m.cc()),
            };
            message.subject = m.subject().map(String::from);
            message.automated = automated::by_headers(|name| m.header_raw(name).map(str::to_owned));
            message.is_from_self |= v["labelIds"]
                .as_array()
                .is_some_and(|ls| ls.iter().any(|l| l == "SENT"));
            let at = m
                .date()
                .filter(|d| d.is_valid())
                .map(|d| Time(d.to_timestamp()))
                .or_else(|| {
                    v["internalDate"]
                        .as_str()?
                        .parse::<i64>()
                        .ok()
                        .map(|t| Time(t / 1000))
                })
                .ok_or("Missing Gmail date.")?;
            events.push(self.event(from, &id, at, None, Body::Message(message)));
        }
        Ok((events, position))
    }
    pub(super) fn calendar(&self, from: &Cursor) -> Result<Batch, String> {
        let url = format!(
            "https://www.googleapis.com/calendar/v3/calendars/{}/events",
            segment(&self.config.container)
        );
        let mut sync = from.position.strip_prefix(SITTINGS_KEPT).unwrap_or("");
        let mut page = String::new();
        let mut events = vec![];
        let mut records = vec![];
        for _ in 0..10000 {
            let mut params = vec![("showDeleted", "true")];
            if !page.is_empty() {
                params.push(("pageToken", &page));
            }
            if !sync.is_empty() {
                params.push(("syncToken", sync));
            }
            let r = self.get(&url, &params)?;
            if !sync.is_empty() && r.status == 410 {
                sync = "";
                page.clear();
                events.clear();
                records.clear();
                continue;
            }
            let v = r.json()?;
            for item in rows(&v, "items")? {
                let id = field(item, "id")?;
                if item["status"] == "cancelled" {
                    let mut gone = self.deleted(from, id);
                    if let Some(sitting) = sitting(item)? {
                        gone.kind = EventType::new("event");
                        sitting.put(&mut gone.fields);
                    }
                    events.push(gone);
                    continue;
                }
                let event = calendar_event(item, false)?;
                let updated = item["updated"].as_str().map(instant).transpose()?;
                let at = updated.unwrap_or(event.start);
                records.push(self.record(id, at, updated, Body::Event(event)));
            }
            let Some(next) = v["nextPageToken"].as_str() else {
                events.extend(self.meetings(from, records));
                let token = field(&v, "nextSyncToken")?;
                return Ok((events, format!("{SITTINGS_KEPT}{token}")));
            };
            page = next.into();
        }
        Err("Too many calendar pages.".into())
    }
}
