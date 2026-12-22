use super::*;
use crate::files::{automated, time};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use mail_parser::decoders::html::html_to_text;
const GRAPH: &str = "https://graph.microsoft.com/v1.0";
/// What to ask for of one series: the days of its cancelled sittings, and for each changed
/// one what the list gives for a meeting, and the start it had.
const EXCEPTIONS: &str = "$select=cancelledOccurrences,exceptionOccurrences,originalStart,\
    subject,body,organizer,attendees,start,end,isAllDay,location,isCancelled,\
    lastModifiedDateTime&$expand=exceptionOccurrences";

/// What to ask for of a mail. Graph gives the headers only when they are named, and then
/// nothing that is not, so each field read is here.
const MAIL: &str = "$select=internetMessageHeaders,from,toRecipients,ccRecipients,subject,\
    body,conversationId,sentDateTime,lastModifiedDateTime";
/// Marks a mail link that gives the headers (issue #330). A link keeps what its first
/// request named, so after one without the mark the folder is listed whole once. The mail
/// read before is held as HTML: it is left as it is, not taken for changed.
const HEADERS_ASKED: &str = "headers:";
/// Asks for a mail's words without the HTML around them. No link keeps it.
pub(super) const PLAIN: &str = "outlook.body-content-type=\"text\"";

/// The position in a Microsoft calendar: the series asked for at the last read. The list
/// is the whole calendar each time, and leaves out an event that was deleted, so one of
/// these that is not in it any more was.
#[derive(Default, Serialize, Deserialize)]
struct Asked {
    series: BTreeSet<String>,
}
impl Reader<'_> {
    pub(super) fn graph(&self, from: &Cursor) -> Result<Batch, String> {
        let kind = self.config.kind;
        let id = segment(&self.config.container);
        let base = match kind {
            Kind::GraphMail => format!("{GRAPH}/me/mailFolders/{id}/messages/delta"),
            Kind::GraphCalendar => format!("{GRAPH}/me/calendars/{id}/events"),
            _ => format!("{GRAPH}/chats/{id}/messages?$top=50"),
        };
        let whole = if kind == Kind::GraphMail {
            format!("{base}?{MAIL}")
        } else {
            base.clone()
        };
        let (mut url, old_link) = match from.position.strip_prefix(HEADERS_ASKED) {
            Some(link) => (link.to_owned(), false),
            None if kind == Kind::GraphMail && !from.position.is_empty() => {
                (from.position.clone(), true)
            }
            None => (whole.clone(), false),
        };
        let mut on_old_link = old_link;
        // The mail an old link gave. It comes again with its headers.
        let mut changed = BTreeSet::new();
        let mut events = vec![];
        let mut records = vec![];
        let mut listed = BTreeSet::new();
        let mut asked = Asked::default();
        for _ in 0..10000 {
            // Pagination URLs and stored cursors are data, never a choice of
            // which host should receive a delegated access token.
            if url.split('?').next() != base.split('?').next() {
                return Err("Invalid Graph continuation.".into());
            }
            let r = self.get(&url, &[])?;
            if r.status == 410 && url != whole && kind == Kind::GraphMail {
                url = whole.clone();
                on_old_link = false;
                events.clear();
                continue;
            }
            let v = r.json()?;
            for item in rows(&v, "value")? {
                let id = field(item, "id")?;
                if !item["@removed"].is_null() || item["deletedDateTime"].is_string() {
                    events.push(self.deleted(from, id));
                    continue;
                }
                if on_old_link {
                    changed.insert(id.to_owned());
                    continue;
                }
                // What happened in a chat, such as a new name. Nobody wrote it.
                let written = |kind| kind == "message";
                if kind == Kind::Teams && !item["messageType"].as_str().is_none_or(written) {
                    continue;
                }
                let edited = item["lastModifiedDateTime"]
                    .as_str()
                    .map(instant)
                    .transpose()?;
                if kind == Kind::GraphCalendar {
                    let mut event = calendar_event(item, true)?;
                    if let Some(zone) = repeats_in(item, self.now) {
                        let r = self.get(&format!("{base}/{}?{EXCEPTIONS}", segment(id)), &[])?;
                        // Deleted since it was listed.
                        if r.status == 404 {
                            continue;
                        }
                        asked.series.insert(id.into());
                        if let Some((off, changed)) = exceptions(&r.json()?, id, event.start, &zone)
                        {
                            event.exdates = Some(off);
                            event.time_zone = Some(zone);
                            for (item, event) in changed {
                                records.push(self.meeting(&item, event)?);
                            }
                        }
                    }
                    listed.insert(id.to_owned());
                    records.push(self.meeting(item, event)?);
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
                let read = edited.unwrap_or(at) < from.watermark;
                if read && (!mail || old_link && !changed.contains(id)) {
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
                    &plain(&item["body"]),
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
                    m.automated = automated::by_headers(|name| header(item, name));
                }
                if bot {
                    m.automated = Some(automated::BOT_ID.into());
                }
                events.push(self.event(from, id, at, edited, Body::Message(m)));
            }
            if let Some(next) = v["@odata.nextLink"].as_str() {
                url = next.into();
                continue;
            }
            let position = match kind {
                Kind::GraphMail if on_old_link => {
                    url = whole.clone();
                    on_old_link = false;
                    continue;
                }
                Kind::GraphMail => format!("{HEADERS_ASKED}{}", field(&v, "@odata.deltaLink")?),
                Kind::GraphCalendar => {
                    let before: Asked = serde_json::from_str(&from.position).unwrap_or_default();
                    let gone = before.series.difference(&listed);
                    events.extend(gone.map(|id| self.deleted(from, id)));
                    events.extend(self.meetings(from, std::mem::take(&mut records)));
                    json!(asked).to_string()
                }
                _ => self.now.to_string(),
            };
            return Ok((events, position));
        }
        Err("Too many Graph pages.".into())
    }
    fn meeting(&self, item: &Json, event: CalendarEvent) -> Result<Record, String> {
        let edited = item["lastModifiedDateTime"]
            .as_str()
            .map(instant)
            .transpose()?;
        Ok(self.record(
            field(item, "id")?,
            edited.unwrap_or(event.start),
            edited,
            Body::Event(event),
        ))
    }
}

/// A header of a mail, by its name in any case.
fn header(mail: &Json, name: &str) -> Option<String> {
    let headers = mail["internetMessageHeaders"].as_array()?;
    let named = |h: &&Json| {
        h["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(name))
    };
    headers.iter().find(named)?["value"]
        .as_str()
        .map(str::to_owned)
}

/// The words of a mail or a chat message, with plain spaces and line ends. Graph's pages
/// do not say whether a folder's changes heed [`PLAIN`], and a chat has no such choice, so
/// HTML is read here, as it is in other mail.
fn plain(body: &Json) -> String {
    let content = body["content"].as_str().unwrap_or_default();
    let kind = body["contentType"].as_str().unwrap_or_default();
    if kind.eq_ignore_ascii_case("html") {
        // Outlook puts a line in a `div`, whose end is not read as the end of a line.
        let text = html_to_text(&content.replace("</div>", "</div><br>"));
        return text.replace('\u{a0}', " ");
    }
    content.replace("\r\n", "\n")
}

/// The zone a listed event repeats in, if a later sitting of it can be read: it repeats by
/// days or weeks and has not ended, and is not cancelled or all day.
fn repeats_in(item: &Json, now: Time) -> Option<String> {
    let range = &item["recurrence"]["range"];
    let kind = item["recurrence"]["pattern"]["type"].as_str()?;
    // Its last day is a day in its own zone, which can be a day behind.
    let yesterday = time::date(Time(now.0 - 86_400));
    let ended = range["type"] == "endDate" && *range["endDate"].as_str()? < *yesterday;
    if !["daily", "weekly"].contains(&kind)
        || ended
        || item["isCancelled"] == true
        || item["isAllDay"] == true
    {
        return None;
    }
    let zone = [&range["recurrenceTimeZone"], &item["originalStartTimeZone"]]
        .into_iter()
        .filter_map(Json::as_str)
        .find(|z| !z.is_empty())?;
    zones::iana(zone).map(String::from)
}

/// The days taken out of a series, and each changed sitting with its place in it.
type Exceptions = (Vec<String>, Vec<(Json, CalendarEvent)>);

/// What the answer for one series says became of its sittings. None unless it can all be
/// read.
fn exceptions(answer: &Json, series: &str, start: Time, zone: &str) -> Option<Exceptions> {
    if !answer["exceptionOccurrences@odata.nextLink"].is_null() {
        return None;
    }
    let zone = TimeZone::get(zone).ok()?;
    let mut off = BTreeSet::new();
    for sitting in answer["cancelledOccurrences"].as_array()? {
        off.extend(days(sitting.as_str()?, start, &zone)?);
    }
    let mut changed = vec![];
    for item in answer["exceptionOccurrences"].as_array()? {
        let mut event = calendar_event(item, true).ok()?;
        event.sitting = Some(Sitting {
            series_id: series.to_owned(),
            original_start: instant(item["originalStart"].as_str()?).ok()?.to_string(),
        });
        changed.push((item.clone(), event));
    }
    Some((off.iter().map(Date::to_string).collect(), changed))
}

/// The days a cancelled sitting takes out. Microsoft names it `OID.<series>.<day>` and does
/// not say in which zone the day is. So the sitting on that day in UTC is off, as well as
/// the one on that day in the series' own zone.
fn days(sitting: &str, start: Time, zone: &TimeZone) -> Option<Vec<Date>> {
    let day: Date = sitting.rsplit_once('.')?.1.parse().ok()?;
    let at = Timestamp::from_second(start.0).ok()?;
    let at = at.to_zoned(zone.clone()).time();
    let in_utc = |d: &Date| {
        let sits = d.to_datetime(at).to_zoned(zone.clone()).ok()?;
        Some(sits.with_time_zone(TimeZone::UTC).date())
    };
    let around = [day.yesterday().ok()?, day, day.tomorrow().ok()?];
    Some(
        around
            .into_iter()
            .filter(|d| *d == day || in_utc(d) == Some(day))
            .collect(),
    )
}
