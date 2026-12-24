//! Outlook data files (`.pst`), through Microsoft's `outlook-pst` crate. The file is parsed from
//! the bytes already read, never opened by path, so the reader cannot write to it.
//!
//! Every folder is walked from the root. Mail items are records; contacts, meetings and
//! other items are left out, and the receipt says so.

use std::collections::BTreeSet;
use std::io::Cursor;
use std::rc::Rc;

use kernel::nouns::Time;
use outlook_pst::ltp::prop_context::PropertyValue;
use outlook_pst::ltp::table_context::TableContext;
use outlook_pst::messaging::message::Message as PstMessage;
use outlook_pst::messaging::store::{AnsiStore, EntryId, Store, UnicodeStore};
use outlook_pst::ndb::node_id::{NID_ROOT_FOLDER, NodeId};
use outlook_pst::{AnsiPstFile, UnicodePstFile};

use super::automated;
use super::envelope::{Body, Message, Recipients, Record, handle};
use super::{Context, Parse, Parsed, Problem, is_me, time};

// Property tags (MS-OXPROPS).
const MESSAGE_CLASS: u16 = 0x001A;
const SUBJECT: u16 = 0x0037;
const CLIENT_SUBMIT_TIME: u16 = 0x0039;
const SENT_REPRESENTING_EMAIL: u16 = 0x0065;
/// The internet headers of a message that came over the internet, as one text.
const TRANSPORT_HEADERS: u16 = 0x007D;
const SENDER_NAME: u16 = 0x0C1A;
const SENDER_EMAIL: u16 = 0x0C1F;
const MESSAGE_DELIVERY_TIME: u16 = 0x0E06;
const MESSAGE_FLAGS: u16 = 0x0E07;
const BODY: u16 = 0x1000;
const INTERNET_MESSAGE_ID: u16 = 0x1035;
const INTERNET_REFERENCES: u16 = 0x1039;
const IN_REPLY_TO: u16 = 0x1042;
const SENDER_SMTP: u16 = 0x5D01;
const RECIPIENT_TYPE: u16 = 0x0C15;
const EMAIL_ADDRESS: u16 = 0x3003;
const SMTP_ADDRESS: u16 = 0x39FE;
/// mfFromMe: the message was sent from this store's owner.
const FROM_ME: i32 = 0x20;

pub(crate) fn parse(bytes: Vec<u8>, cx: &Context) -> Parse {
    let store = open(bytes).map_err(|e| {
        vec![Problem::new(
            "the whole file",
            format!("it is not an Outlook data file this importer can read: {e}"),
        )]
    })?;
    let mut walk = Walk {
        store: store.clone(),
        cx,
        parsed: Parsed {
            records: Vec::new(),
            skipped: Vec::new(),
        },
        problems: Vec::new(),
        seen: BTreeSet::new(),
    };
    let root = store
        .properties()
        .make_entry_id(NID_ROOT_FOLDER)
        .map_err(|e| vec![Problem::new("the root folder", e.to_string())])?;
    walk.folder(&root, "");
    if walk.problems.is_empty() {
        Ok(walk.parsed)
    } else {
        Err(walk.problems)
    }
}

fn open(bytes: Vec<u8>) -> std::io::Result<Rc<dyn Store>> {
    match UnicodePstFile::read_from(Box::new(Cursor::new(bytes.clone()))) {
        Ok(pst) => Ok(UnicodeStore::read(Rc::new(pst))?),
        Err(unicode) => match AnsiPstFile::read_from(Box::new(Cursor::new(bytes))) {
            Ok(pst) => Ok(AnsiStore::read(Rc::new(pst))?),
            Err(_) => Err(unicode),
        },
    }
}

struct Walk<'a> {
    store: Rc<dyn Store>,
    cx: &'a Context<'a>,
    parsed: Parsed,
    problems: Vec<Problem>,
    seen: BTreeSet<u32>,
}

impl Walk<'_> {
    fn folder(&mut self, entry: &EntryId, above: &str) {
        if !self.seen.insert(u32::from(entry.node_id())) {
            return;
        }
        let folder = match self.store.open_folder(entry) {
            Ok(f) => f,
            Err(e) => {
                let at = format!("folder {:#x} under `{above}`", u32::from(entry.node_id()));
                self.problems
                    .push(Problem::new(at, format!("it cannot be read: {e}")));
                return;
            }
        };
        let name = folder.properties().display_name().unwrap_or_default();
        let path = if above.is_empty() {
            name
        } else {
            format!("{above}/{name}")
        };
        if let Some(contents) = folder.contents_table() {
            let ids: Vec<u32> = contents.rows_matrix().map(|r| u32::from(r.id())).collect();
            for (n, id) in ids.into_iter().enumerate() {
                let at = format!("folder `{path}`, item {}", n + 1);
                let opened = self
                    .store
                    .properties()
                    .make_entry_id(NodeId::from(id))
                    .and_then(|e| self.store.open_message(&e, None));
                match opened {
                    Ok(m) => self.message(&*m, &at),
                    Err(e) => self
                        .problems
                        .push(Problem::new(at, format!("it cannot be read: {e}"))),
                }
            }
        }
        if let Some(children) = folder.hierarchy_table() {
            let ids: Vec<u32> = children.rows_matrix().map(|r| u32::from(r.id())).collect();
            for id in ids {
                match self.store.properties().make_entry_id(NodeId::from(id)) {
                    Ok(e) => self.folder(&e, &path),
                    Err(e) => self.problems.push(Problem::new(
                        format!("a folder under `{path}`"),
                        format!("it cannot be read: {e}"),
                    )),
                }
            }
        }
    }

    fn message(&mut self, m: &dyn PstMessage, at: &str) {
        let props = m.properties();
        let text = |id: u16| props.get(id).and_then(string);
        let class = text(MESSAGE_CLASS).unwrap_or_default();
        if !(class.eq_ignore_ascii_case("IPM.Note")
            || class.to_ascii_uppercase().starts_with("IPM.NOTE."))
        {
            self.parsed.skipped.push(Problem::new(
                at,
                format!("a `{class}` item, not a mail message"),
            ));
            return;
        }
        let when = props
            .get(CLIENT_SUBMIT_TIME)
            .or_else(|| props.get(MESSAGE_DELIVERY_TIME))
            .and_then(|v| match v {
                PropertyValue::Time(ft) => Some(*ft),
                _ => None,
            });
        let Some(when) = when.and_then(filetime) else {
            self.problems
                .push(Problem::new(at, "it has no sent or delivery time"));
            return;
        };
        let sender = text(SENDER_SMTP)
            .or_else(|| text(SENDER_EMAIL).filter(|a| a.contains('@')))
            .or_else(|| text(SENT_REPRESENTING_EMAIL).filter(|a| a.contains('@')))
            .map(|a| handle(&a));
        let Some(sender) = sender else {
            self.parsed
                .skipped
                .push(Problem::new(at, "it has no sender, as a draft has none"));
            return;
        };
        let recipients = match m.recipient_table() {
            Some(table) => match recipients(table.as_ref()) {
                Ok(r) => r,
                Err(e) => {
                    self.problems.push(Problem::new(
                        at,
                        format!("its recipients cannot be read: {e}"),
                    ));
                    return;
                }
            },
            None => Recipients::default(),
        };
        let message_id = text(INTERNET_MESSAGE_ID);
        let first_id = |s: String| s.split_whitespace().next().map(str::to_owned);
        let thread_id = text(INTERNET_REFERENCES)
            .and_then(first_id)
            .or_else(|| text(IN_REPLY_TO).and_then(first_id))
            .or_else(|| message_id.clone())
            .unwrap_or_default();
        let headers = text(TRANSPORT_HEADERS).unwrap_or_default();
        let headers = mail_parser::MessageParser::default().parse_headers(&headers);
        let from_me = matches!(props.get(MESSAGE_FLAGS), Some(PropertyValue::Integer32(f)) if f & FROM_ME != 0);
        self.parsed.records.push(Record {
            source_ts: when,
            account_id: self.cx.options.account.clone().unwrap_or_default(),
            native_id: message_id.unwrap_or_else(|| at.to_owned()),
            edited_at: None,
            body: Body::Message(Message {
                thread_id,
                is_from_self: from_me || is_me(self.cx.options, &sender),
                channel_id: None,
                sender_id: sender,
                sender_name: text(SENDER_NAME),
                recipients,
                subject: text(SUBJECT).map(|s| strip_subject_prefix(&s)),
                body_text: text(BODY)
                    .map(|b| b.replace("\r\n", "\n"))
                    .unwrap_or_default(),
                automated: headers
                    .and_then(|m| automated::by_headers(|n| m.header_raw(n).map(str::to_owned))),
            }),
        });
    }
}

fn recipients(table: &dyn TableContext) -> std::io::Result<Recipients> {
    let context = table.context();
    let mut out = Recipients::default();
    for row in table.rows_matrix() {
        let mut kind = 1;
        let mut email = None;
        let mut smtp = None;
        for (column, value) in context.columns().iter().zip(row.columns(context)?) {
            let Some(value) = value else { continue };
            let value = table.read_column(&value, column.prop_type())?;
            match column.prop_id() {
                RECIPIENT_TYPE => {
                    if let PropertyValue::Integer32(k) = value {
                        kind = k;
                    }
                }
                EMAIL_ADDRESS => email = string(&value),
                SMTP_ADDRESS => smtp = string(&value),
                _ => {}
            }
        }
        let Some(address) = smtp.or(email.filter(|e| e.contains('@'))) else {
            continue;
        };
        match kind {
            1 => out.to.push(handle(&address)),
            2 => out.cc.push(handle(&address)),
            _ => {}
        }
    }
    Ok(out)
}

fn string(v: &PropertyValue) -> Option<String> {
    match v {
        PropertyValue::Unicode(u) => Some(u.to_string()),
        PropertyValue::String8(s) => Some(s.to_string()),
        _ => None,
    }
    .map(|s| s.trim_end_matches('\0').to_owned())
    .filter(|s| !s.is_empty())
}

/// A PST subject may start with `\x01` and the length of its prefix ("RE: ").
fn strip_subject_prefix(s: &str) -> String {
    let mut chars = s.chars();
    if chars.next() == Some('\u{1}') {
        chars.next();
        return chars.collect();
    }
    s.to_owned()
}

/// A FILETIME: hundreds of nanoseconds since 1601-01-01.
fn filetime(ft: i64) -> Option<Time> {
    time::unix(ft.div_euclid(10_000_000) - 11_644_473_600).ok()
}
