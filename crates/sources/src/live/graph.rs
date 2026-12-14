use super::*;
const GRAPH: &str = "https://graph.microsoft.com/v1.0";
impl Reader<'_> {
    pub(super) fn graph(&self, from: &Cursor) -> Result<Batch, String> {
        let kind = self.config.kind;
        let id = segment(&self.config.container);
        let base = match kind {
            Kind::GraphMail => format!("{GRAPH}/me/mailFolders/{id}/messages/delta"),
            Kind::GraphCalendar => format!("{GRAPH}/me/calendars/{id}/events"),
            _ => format!("{GRAPH}/chats/{id}/messages?$top=50"),
        };
        let mut url = if kind == Kind::GraphMail && !from.position.is_empty() {
            from.position.clone()
        } else {
            base.clone()
        };
        let mut events = vec![];
        for _ in 0..10000 {
            // Pagination URLs and stored cursors are data, never a choice of
            // which host should receive a delegated access token.
            if url.split('?').next() != base.split('?').next() {
                return Err("Invalid Graph continuation.".into());
            }
            let r = self.get(&url, &[])?;
            if r.status == 410 && url != base && kind == Kind::GraphMail {
                url = base.clone();
                events.clear();
                continue;
            }
            let v = r.json()?;
            for item in rows(&v, "value")? {
                let id = field(item, "id")?;
                if !item["@removed"].is_null()
                    || item["deletedDateTime"].is_string()
                    || item["isCancelled"] == true
                {
                    events.push(self.deleted(from, id));
                    continue;
                }
                let edited = item["lastModifiedDateTime"]
                    .as_str()
                    .map(instant)
                    .transpose()?;
                if kind == Kind::GraphCalendar {
                    let event = calendar_event(item, true)?;
                    events.push(self.event(
                        from,
                        id,
                        edited.unwrap_or(event.start),
                        edited,
                        Body::Event(event),
                    ));
                    continue;
                }
                let mail = kind == Kind::GraphMail;
                let at = instant(field(
                    item,
                    if mail {
                        "sentDateTime"
                    } else {
                        "createdDateTime"
                    },
                )?)?;
                if !mail && edited.unwrap_or(at) < from.watermark {
                    continue;
                }
                // A chat message an app posted names the app, not a user: its bot id.
                let bot = !mail && item["from"]["user"].is_null();
                let sender = if mail {
                    field(&item["from"]["emailAddress"], "address")?
                } else if bot {
                    field(&item["from"]["application"], "id")?
                } else {
                    field(&item["from"]["user"], "id")?
                };
                let mut m = self.message(
                    item["conversationId"]
                        .as_str()
                        .unwrap_or(&self.config.container),
                    sender,
                    item["body"]["content"].as_str().unwrap_or_default(),
                );
                if mail {
                    let addresses = |k: &str| {
                        item[k]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|a| a["emailAddress"]["address"].as_str().map(handle))
                            .collect()
                    };
                    m.recipients = Recipients {
                        to: addresses("toRecipients"),
                        cc: addresses("ccRecipients"),
                    };
                    m.subject = item["subject"].as_str().map(String::from);
                }
                if bot {
                    m.automated = Some(crate::files::automated::BOT_ID.into());
                }
                events.push(self.event(from, id, at, edited, Body::Message(m)));
            }
            if let Some(next) = v["@odata.nextLink"].as_str() {
                url = next.into();
                continue;
            }
            let position = if kind == Kind::GraphMail {
                field(&v, "@odata.deltaLink")?.into()
            } else {
                self.now.to_string()
            };
            return Ok((events, position));
        }
        Err("Too many Graph pages.".into())
    }
}
