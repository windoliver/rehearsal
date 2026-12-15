//! One generic importer for CSV files and spreadsheets, driven by a column mapping that a
//! pack ships in its `sources/` folder. A pack adds a file layout as data, with no code.
//!
//! ```yaml
//! source: _toy/level_readings        # the layout's name, pack/name
//! about: one row a reading, as the toy logger writes them
//! event: _toy/level                  # each row becomes this event
//! at: {column: read at, format: "%Y-%m-%d %H:%M", zone: UTC}
//! entities: [{column: tank}]         # the column holds the entity id; or {id: tank-a}
//! fields:
//!   litres: {column: litres, type: number}
//! key: [read at, tank]               # the columns that identify a row
//! ```
//!
//! A mapping for a statement says `record: transaction` instead of `event:`, and maps
//! the fields `account`, `amount` (or `credit` and `debit`), `counterparty`, `currency`,
//! `memo` and `pending`; its key is the transaction key of section 10.
//!
//! A mapping with `ofx: transactions` or `ofx: balance` reads a bank or card statement in
//! OFX instead of a table: each transaction line (`STMTTRN`), or each statement's ledger
//! balance (`LEDGERBAL`), is a row whose columns are its tags, such as `TRNAMT`, `FITID`
//! or `BALAMT`, with the statement's `ACCTID`, `BANKID` and `CURDEF` on every row. Times
//! in OFX are read with `format: ofx`.
//!
//! A mapping with `mail:` is a mail layout: it reads messages, not a file of its own
//! ([`super::notices`]). Each message is a row whose columns are `From`, `To`, `Cc`,
//! `Subject`, `Body`, `Date` and `Automated`, the reason it is marked as a machine's,
//! empty for a person's. `mail:` gives a pattern for some of those columns; a message
//! that matches every pattern becomes the event, and the named groups of the patterns are
//! columns too. `join:` makes a column from others, such as `change: '{project}!{number}'`.
//! Its time is the message's own: `at: {column: Date, format: message}`.
//!
//! ```yaml
//! source: work/notice_merged
//! event: work/merged
//! mail:
//!   From: '^notices@code\.example\.invalid$'
//!   Body: '(?m)^\S+ merged (?P<change>\S+![0-9]+)\.$'
//! at: {column: Date, format: message}
//! entities: [{column: change}]
//! key: [change, Date]
//! ```

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

use calamine::{Data, Reader};
use kernel::nouns::{EntityId, EventType, Value};
use kernel::schema::{Pack, ValueType};
use serde::{Deserialize, Serialize};

use super::envelope::{Body, Mapped, Record, Transaction};
use super::{Context, Parse, Parsed, Problem, decimal, ofx, time};

/// The time format of OFX, `YYYYMMDD[HHMMSS[.XXX]][[±h:TZ]]`, for `at.format`.
pub const OFX_TIME: &str = "ofx";

/// For a mail layout's `at.format`: the time the message was sent.
pub const MAIL_TIME: &str = "message";

/// The columns of a message as a mail layout reads it.
pub const MESSAGE_COLUMNS: [&str; 7] = ["From", "To", "Cc", "Subject", "Body", "Date", "Automated"];

/// The columns a joined column names, each written `{column}`.
pub(super) fn parts(form: &str) -> impl Iterator<Item = &str> {
    form.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
}

/// A column mapping: one file layout, read as data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub source: String,
    #[serde(default)]
    pub about: String,
    /// The event type each row becomes.
    #[serde(default)]
    pub event: Option<String>,
    /// A record type of section 10 each row becomes instead: `transaction`.
    #[serde(default)]
    pub record: Option<String>,
    /// For a spreadsheet: the sheet to read. The first when left out.
    #[serde(default)]
    pub sheet: Option<String>,
    /// For CSV: the character between columns. A comma when left out.
    #[serde(default)]
    pub delimiter: Option<char>,
    /// Whether amounts and numbers are written `1.234,56`.
    #[serde(default)]
    pub decimal_comma: bool,
    /// Lines above the header to pass over, such as a bank's title lines.
    #[serde(default)]
    pub skip_lines: usize,
    /// For a statement in OFX: the part each row is, in place of a table's rows.
    #[serde(default)]
    pub ofx: Option<OfxPart>,
    /// For a mail layout: the pattern each of these message columns must match. Named
    /// groups are columns of their own.
    #[serde(default)]
    pub mail: Option<BTreeMap<String, String>>,
    /// For a mail layout: columns made by joining others, each written `{column}`.
    #[serde(default)]
    pub join: BTreeMap<String, String>,
    pub at: TimeColumn,
    #[serde(default)]
    pub entities: Vec<EntityColumn>,
    #[serde(default)]
    pub fields: BTreeMap<String, FieldColumn>,
    /// The columns whose values identify a row. All the mapped columns when left out.
    #[serde(default)]
    pub key: Vec<String>,
}

/// The part of an OFX statement a layout reads as rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfxPart {
    /// Each transaction line, `STMTTRN`.
    Transactions,
    /// Each statement's ledger balance, `LEDGERBAL`: `BALAMT` as of `DTASOF`.
    Balance,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeColumn {
    pub column: String,
    /// A strftime-style format, such as `%d/%m/%Y` or `%Y-%m-%d %H:%M`.
    pub format: String,
    /// The zone of times written with none. The options' zone when left out.
    #[serde(default)]
    pub zone: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityColumn {
    /// The column that holds the entity's id.
    #[serde(default)]
    pub column: Option<String>,
    /// One entity for every row.
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldColumn {
    #[serde(default)]
    pub column: Option<String>,
    /// The same value on every row.
    #[serde(default)]
    pub value: Option<String>,
    /// For an amount split over two columns: money in, and money out.
    #[serde(default)]
    pub credit: Option<String>,
    #[serde(default)]
    pub debit: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: FieldType,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    #[default]
    Text,
    Number,
    /// A decimal string, never a float: for money.
    Decimal,
    Bool,
}

impl Mapping {
    /// Read one mapping file.
    pub fn load(path: &Path) -> Result<Mapping, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let m: Mapping =
            serde_saphyr::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let problems = m.problems();
        if problems.is_empty() {
            Ok(m)
        } else {
            Err(format!("{}: {}", path.display(), problems.join("; ")))
        }
    }

    /// What is wrong with the mapping on its own.
    pub fn problems(&self) -> Vec<String> {
        let mut r = Vec::new();
        match (&self.event, self.record.as_deref()) {
            (Some(_), None) => {}
            (None, Some("transaction")) => {
                for need in ["amount", "counterparty"] {
                    if !self.fields.contains_key(need) {
                        r.push(format!("a transaction layout maps `{need}`"));
                    }
                }
                if self
                    .fields
                    .get("amount")
                    .is_some_and(|f| f.kind == FieldType::Number)
                {
                    r.push("an amount is read as a decimal, never as a number".into());
                }
            }
            (None, Some(other)) => r.push(format!(
                "`record: {other}` is not a record type a layout can make; only transaction"
            )),
            (None, None) => {
                r.push("it names neither the `event` nor the `record` each row becomes".into())
            }
            (Some(_), Some(_)) => r.push("it names both an `event` and a `record`".into()),
        }
        if self.ofx.is_some()
            && (self.sheet.is_some()
                || self.delimiter.is_some()
                || self.decimal_comma
                || self.skip_lines > 0)
        {
            r.push("an OFX layout reads no sheet, delimiter, decimal comma or title lines".into());
        }
        match &self.mail {
            Some(patterns) => r.extend(self.mail_problems(patterns)),
            None if self.at.format == MAIL_TIME => {
                r.push(format!("only a mail layout reads `format: {MAIL_TIME}`"));
            }
            None if !self.join.is_empty() => r.push("only a mail layout joins columns".into()),
            None => {}
        }
        for e in &self.entities {
            if e.column.is_some() == e.id.is_some() {
                r.push("an entity names either a `column` or an `id`".into());
            }
        }
        for (name, f) in &self.fields {
            let ways = [
                f.column.is_some(),
                f.value.is_some(),
                f.credit.is_some() || f.debit.is_some(),
            ];
            if ways.iter().filter(|w| **w).count() != 1 {
                r.push(format!("field `{name}` takes its value from one `column`, a `value`, or `credit` and `debit`"));
            }
        }
        // A table's key is read from its mapped columns; an OFX part may be keyed on any
        // of its tags, such as the bank's transaction id, FITID.
        for k in self.key.iter().filter(|_| self.ofx.is_none()) {
            if !self.columns().contains(&k.as_str()) {
                r.push(format!("key column `{k}` is not a mapped column"));
            }
        }
        r
    }

    /// Check the mapping against the pack that ships it: its event type is the pack's,
    /// and each field is one the event declares, of the declared type.
    pub fn check(&self, pack: &Pack) -> Vec<String> {
        let mut r = self.problems();
        let Some(event) = &self.event else {
            return r;
        };
        let Some(def) = pack.full.event_types.get(&EventType::new(event.clone())) else {
            r.push(format!(
                "event `{event}` is not declared by the pack or the packs it uses"
            ));
            return r;
        };
        for (name, f) in &self.fields {
            match def.fields.get(name) {
                None => r.push(format!("event `{event}` has no field `{name}`")),
                Some(d) => {
                    let fits = matches!(
                        (d.value_type, f.kind),
                        (ValueType::Number, FieldType::Number)
                            | (
                                ValueType::Text | ValueType::Enum | ValueType::Date,
                                FieldType::Text | FieldType::Decimal
                            )
                            | (ValueType::Bool, FieldType::Bool)
                    );
                    if !fits {
                        r.push(format!(
                            "field `{name}` of `{event}` is {:?}, and the layout reads it as {:?}",
                            d.value_type, f.kind
                        ));
                    }
                }
            }
        }
        r
    }

    /// What is wrong with a mail layout's own parts: it makes an event, reads only a
    /// message's columns and the groups its patterns name, and takes its time from the
    /// message.
    fn mail_problems(&self, patterns: &BTreeMap<String, String>) -> Vec<String> {
        let mut r = Vec::new();
        if self.record.is_some() {
            r.push("a mail layout makes an event, not a record".into());
        }
        if self.ofx.is_some()
            || self.sheet.is_some()
            || self.delimiter.is_some()
            || self.decimal_comma
            || self.skip_lines > 0
        {
            r.push(
                "a mail layout reads no OFX part, sheet, delimiter, decimal comma or title lines"
                    .into(),
            );
        }
        if self.at.column != "Date" || self.at.format != MAIL_TIME || self.at.zone.is_some() {
            r.push(format!(
                "a mail layout takes its time from the message: `at: {{column: Date, format: {MAIL_TIME}}}`"
            ));
        }
        if patterns.is_empty() {
            r.push("a mail layout gives a pattern for at least one column".into());
        }
        let mut named: Vec<String> = Vec::new();
        for (column, pattern) in patterns {
            if !MESSAGE_COLUMNS.contains(&column.as_str()) || column == "Date" {
                r.push(format!(
                    "`{column}` is not a column a pattern reads; one of From, To, Cc, Subject, Body or Automated"
                ));
            }
            match regex::Regex::new(pattern) {
                Ok(re) => {
                    for name in re.capture_names().flatten() {
                        if MESSAGE_COLUMNS.contains(&name) || named.iter().any(|n| n == name) {
                            r.push(format!("the group `{name}` names a column twice"));
                        }
                        named.push(name.to_owned());
                    }
                }
                Err(e) => r.push(format!("the pattern for `{column}` does not read: {e}")),
            }
        }
        for (name, form) in &self.join {
            if MESSAGE_COLUMNS.contains(&name.as_str()) || named.contains(name) {
                r.push(format!("the joined column `{name}` names a column twice"));
            }
            let from: Vec<&str> = parts(form).collect();
            if from.is_empty() || from.iter().any(|c| !named.iter().any(|n| n == c)) {
                r.push(format!(
                    "the joined column `{name}` is made from groups the patterns name: `{form}`"
                ));
            }
        }
        named.extend(self.join.keys().cloned());
        for c in self.columns() {
            if !MESSAGE_COLUMNS.contains(&c) && !named.iter().any(|n| n == c) {
                r.push(format!(
                    "`{c}` is neither a message column nor a group a pattern names"
                ));
            }
        }
        if self
            .fields
            .values()
            .any(|f| f.credit.is_some() || f.debit.is_some())
        {
            r.push("a mail layout reads no money in and money out".into());
        }
        r
    }

    /// Every column the mapping reads.
    fn columns(&self) -> Vec<&str> {
        let mut cols = vec![self.at.column.as_str()];
        cols.extend(self.entities.iter().filter_map(|e| e.column.as_deref()));
        for f in self.fields.values() {
            cols.extend(
                [&f.column, &f.credit, &f.debit]
                    .into_iter()
                    .flatten()
                    .map(String::as_str),
            );
        }
        cols
    }
}

/// The column mappings a pack ships in `sources/`, each checked against the pack.
pub fn pack_mappings(pack: &Pack) -> Result<Vec<Mapping>, Vec<String>> {
    let dir = pack.dir.join("sources");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "yaml" || x == "yml"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut out: Vec<Mapping> = Vec::new();
    let mut reasons = Vec::new();
    for path in files {
        match Mapping::load(&path) {
            Ok(m) => {
                let shown = path
                    .strip_prefix(&pack.dir)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                for p in m.check(pack) {
                    reasons.push(format!("{shown}: {p}"));
                }
                out.push(m);
            }
            Err(e) => reasons.push(e),
        }
    }
    // As for the kernel's own folders: when the manifest lists what it adds, the list
    // names exactly what the folder holds.
    if let Some(listed) = pack
        .manifest
        .adds
        .as_ref()
        .and_then(|a| a.others.get("sources"))
    {
        let listed: std::collections::BTreeSet<&str> = listed.iter().map(String::as_str).collect();
        let held: std::collections::BTreeSet<&str> =
            out.iter().map(|m| m.source.as_str()).collect();
        if listed != held {
            reasons.push(format!(
                "pack.yaml: adds.sources lists {listed:?}, and sources/ holds {held:?}"
            ));
        }
    }
    if reasons.is_empty() {
        Ok(out)
    } else {
        Err(reasons)
    }
}

/// Rows of a table: each row's place in the file, and its cells by header name.
pub(crate) type Rows = Vec<(String, u64, BTreeMap<String, String>)>;

pub(crate) fn parse(bytes: &[u8], path: &Path, m: &Mapping, cx: &Context) -> Parse {
    let problems = m.problems();
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|p| Problem::new("the layout", p))
            .collect());
    }
    if m.mail.is_some() {
        return Err(vec![Problem::new(
            "the layout",
            "a mail layout reads messages as they are imported, not a file of its own: \
             import the mailbox, and its messages are read through the layout",
        )]);
    }
    let spreadsheet = path.extension().and_then(|x| x.to_str()).is_some_and(|x| {
        matches!(
            x.to_ascii_lowercase().as_str(),
            "xlsx" | "xlsm" | "xlsb" | "xls" | "ods"
        )
    });
    let mut problems = Vec::new();
    let rows = if let Some(part) = m.ofx {
        ofx::rows(bytes, part)?
    } else if spreadsheet {
        sheet_rows(bytes, m)?
    } else {
        csv_rows(bytes, m, &mut problems)?
    };
    let zone = match &m.at.zone {
        Some(z) => z.clone(),
        None => match &cx.options.zone {
            Some(z) => z.clone(),
            None => "UTC".into(),
        },
    };
    time::check_zone(&zone).map_err(|why| vec![Problem::new("the layout", why)])?;
    let mut records = Vec::new();
    for (at, line, cells) in rows {
        match row(&at, line, &cells, m, &zone, cx) {
            Ok(r) => records.push(r),
            Err(why) => problems.push(Problem::new(at, why)),
        }
    }
    if problems.is_empty() {
        Ok(Parsed {
            records,
            skipped: Vec::new(),
        })
    } else {
        problems.sort_by_key(|p| line_of(&p.at));
        Err(problems)
    }
}

/// The line number in `line 12`, to list problems in file order.
fn line_of(at: &str) -> u64 {
    at.rsplit(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn check_header(header: &[String], m: &Mapping) -> Result<(), Vec<Problem>> {
    let missing: Vec<Problem> = m
        .columns()
        .into_iter()
        .filter(|c| !header.iter().any(|h| h == c))
        .map(|c| Problem::new("the header", format!("it has no column `{c}`")))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}

fn csv_rows(bytes: &[u8], m: &Mapping, problems: &mut Vec<Problem>) -> Result<Rows, Vec<Problem>> {
    let bytes = bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(bytes);
    let mut start = 0;
    for _ in 0..m.skip_lines {
        start = bytes[start..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(bytes.len(), |i| start + i + 1);
    }
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(m.delimiter.unwrap_or(',') as u8)
        .has_headers(true)
        .flexible(false)
        .from_reader(&bytes[start..]);
    let header: Vec<String> = reader
        .headers()
        .map_err(|e| {
            vec![Problem::new(
                "the header",
                format!("it cannot be read: {e}"),
            )]
        })?
        .iter()
        .map(|h| h.trim().to_owned())
        .collect();
    check_header(&header, m)?;
    let mut rows = Vec::new();
    for record in reader.records() {
        match record {
            Ok(r) => {
                let line = r.position().map_or(0, |p| p.line()) + m.skip_lines as u64;
                if r.iter().all(|c| c.trim().is_empty()) {
                    continue;
                }
                let cells = header
                    .iter()
                    .cloned()
                    .zip(r.iter().map(|c| c.trim().to_owned()))
                    .collect();
                rows.push((format!("line {line}"), line, cells));
            }
            Err(e) => {
                let line = e.position().map_or(0, |p| p.line()) + m.skip_lines as u64;
                problems.push(Problem::new(
                    format!("line {line}"),
                    format!("the row cannot be read: {e}"),
                ));
            }
        }
    }
    Ok(rows)
}

fn sheet_rows(bytes: &[u8], m: &Mapping) -> Result<Rows, Vec<Problem>> {
    let mut book =
        calamine::open_workbook_auto_from_rs(Cursor::new(bytes.to_vec())).map_err(|e| {
            vec![Problem::new(
                "the whole file",
                format!("it is not a spreadsheet this importer can read: {e}"),
            )]
        })?;
    let name = match &m.sheet {
        Some(s) => s.clone(),
        None => book
            .sheet_names()
            .first()
            .cloned()
            .ok_or_else(|| vec![Problem::new("the whole file", "it has no sheets")])?,
    };
    let range = book.worksheet_range(&name).map_err(|e| {
        vec![Problem::new(
            format!("sheet `{name}`"),
            format!("it cannot be read: {e}"),
        )]
    })?;
    let first_row = range.start().map_or(0, |(r, _)| r) as u64;
    let mut iter = range.rows().enumerate().skip(m.skip_lines);
    let Some((_, header)) = iter.next() else {
        return Err(vec![Problem::new(format!("sheet `{name}`"), "it is empty")]);
    };
    let header: Vec<String> = header
        .iter()
        .map(|c| cell_text(c).trim().to_owned())
        .collect();
    check_header(&header, m)?;
    let mut rows = Vec::new();
    for (i, r) in iter {
        if r.iter().all(|c| cell_text(c).trim().is_empty()) {
            continue;
        }
        let number = first_row + i as u64 + 1;
        let cells = header
            .iter()
            .cloned()
            .zip(r.iter().map(|c| cell_text(c).trim().to_owned()))
            .collect();
        rows.push((format!("sheet `{name}`, row {number}"), number, cells));
    }
    Ok(rows)
}

/// A cell as text. A number is written the shortest way that reads back as the same
/// number, which is how spreadsheets store it; a date is written as a time.
fn cell_text(c: &Data) -> String {
    match c {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => f.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(d) => {
            let serial = d.as_f64();
            // Spreadsheet days count from 1899-12-30.
            let secs = ((serial - 25_569.0) * 86_400.0).round() as i64;
            kernel::nouns::Time(secs).to_string()
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{e:?}"),
    }
}

pub(super) fn row(
    at: &str,
    line: u64,
    cells: &BTreeMap<String, String>,
    m: &Mapping,
    zone: &str,
    cx: &Context,
) -> Result<Record, String> {
    let cell = |c: &str| cells.get(c).map(String::as_str).unwrap_or_default();
    let when_text = cell(&m.at.column);
    let when = if m.at.format == OFX_TIME {
        ofx::ofx_time(when_text).map(|(_, t)| t)
    } else if m.at.format == MAIL_TIME {
        kernel::nouns::Time::parse(when_text)
    } else {
        time::with_format(when_text, &m.at.format, zone).or_else(|e| {
            // A spreadsheet date cell arrives as a full time.
            kernel::nouns::Time::parse(when_text).map_err(|_| e)
        })
    }
    .map_err(|e| format!("column `{}`: {e}", m.at.column))?;
    let value_of = |name: &str, f: &FieldColumn| -> Result<Option<Value>, String> {
        let raw: String = if let Some(v) = &f.value {
            v.clone()
        } else if let Some(c) = &f.column {
            cell(c).to_owned()
        } else {
            // Credit and debit: one of the two holds the amount.
            let credit = f.credit.as_deref().map(cell).unwrap_or_default();
            let debit = f.debit.as_deref().map(cell).unwrap_or_default();
            let amount = match (credit.is_empty(), debit.is_empty()) {
                (false, true) => decimal::parse(credit, m.decimal_comma)?,
                (true, false) => decimal::negate(&decimal::parse(debit, m.decimal_comma)?),
                (true, true) => {
                    return Err(format!(
                        "field `{name}`: both money in and money out are empty"
                    ));
                }
                (false, false) => {
                    return Err(format!(
                        "field `{name}`: both money in and money out are filled"
                    ));
                }
            };
            // Both columns have already been normalised to a decimal point.
            if matches!(f.kind, FieldType::Text | FieldType::Decimal) {
                return Ok(Some(Value::Text(amount)));
            }
            amount
        };
        if raw.is_empty() {
            return Ok(None);
        }
        let bad = |what: &str| format!("field `{name}`: `{raw}` is not {what}");
        Ok(Some(match f.kind {
            FieldType::Text if name != "amount" || m.record.as_deref() != Some("transaction") => {
                Value::Text(raw.clone())
            }
            FieldType::Text | FieldType::Decimal => {
                Value::Text(decimal::parse(&raw, m.decimal_comma).map_err(|_| bad("an amount"))?)
            }
            FieldType::Number => {
                let d = decimal::parse(&raw, m.decimal_comma).map_err(|_| bad("a number"))?;
                Value::Number(d.parse().map_err(|_| bad("a number"))?)
            }
            FieldType::Bool => Value::Bool(match raw.to_ascii_lowercase().as_str() {
                "true" | "yes" | "y" | "1" => true,
                "false" | "no" | "n" | "0" => false,
                _ => return Err(bad("yes or no")),
            }),
        }))
    };
    let mut fields = BTreeMap::new();
    for (name, f) in &m.fields {
        if let Some(v) = value_of(name, f)? {
            fields.insert(name.clone(), v);
        }
    }
    if m.record.as_deref() == Some("transaction") {
        let text = |name: &str| fields.get(name).map(|v| v.to_string());
        let amount = match fields.get("amount") {
            Some(Value::Text(a)) => a.clone(),
            Some(_) => return Err("field `amount` is not an amount".into()),
            None => return Err("field `amount` is empty".into()),
        };
        let account = text("account")
            .or_else(|| cx.options.account.clone())
            .ok_or("the row names no account, and none was given")?;
        return Ok(Record {
            source_ts: when,
            account_id: account.clone(),
            native_id: at.to_owned(),
            edited_at: None,
            body: Body::Transaction(Transaction {
                account,
                date: if m.at.format == OFX_TIME {
                    ofx::ofx_time(when_text).map(|(date, _)| date)
                } else {
                    time::date_as_written(when_text, &m.at.format)
                }
                .unwrap_or_else(|_| when.to_string()[..10].to_owned()),
                amount,
                currency: text("currency"),
                counterparty: text("counterparty").unwrap_or_default(),
                memo: text("memo"),
                pending: matches!(fields.get("pending"), Some(Value::Bool(true))),
                source_line: line,
            }),
        });
    }
    let entities = m
        .entities
        .iter()
        .map(|e| match (&e.id, &e.column) {
            (Some(id), _) => Ok(EntityId::new(id.clone())),
            (None, Some(c)) if !cell(c).is_empty() => Ok(EntityId::new(cell(c))),
            (None, Some(c)) => Err(format!("column `{c}` is empty, and it names the entity")),
            (None, None) => unreachable!("checked by Mapping::problems"),
        })
        .collect::<Result<Vec<_>, String>>()?;
    let key_columns: Vec<String> = if m.key.is_empty() {
        m.columns().into_iter().map(str::to_owned).collect()
    } else {
        m.key.clone()
    };
    let key = key_columns
        .iter()
        .map(|c| {
            if *c == m.at.column {
                when.to_string()
            } else {
                cell(c).to_owned()
            }
        })
        .collect();
    Ok(Record {
        source_ts: when,
        account_id: cx.options.account.clone().unwrap_or_default(),
        native_id: at.to_owned(),
        edited_at: None,
        body: Body::Mapped(Mapped {
            event_type: m.event.clone().expect("checked by Mapping::problems"),
            entities,
            fields,
            key,
        }),
    })
}
