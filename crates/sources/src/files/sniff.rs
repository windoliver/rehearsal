//! What a file is, read from its bytes (package 6.2, sentence 2; design §10 "One inbox
//! for anything you give it"). Code recognises the formats it knows by their content,
//! never by the name alone: an export one of the importers reads, a PDF, a sheet, a
//! recording, a picture. Everything else is text or bytes code does not know, and a model
//! may only name the route for those.
//!
//! Nothing here follows what a file says: it looks at the shape of the bytes.

use super::Format;

/// What a file was taken to be.
#[derive(Clone, Debug, PartialEq)]
pub enum Sniffed {
    /// An export an importer reads, used straight away as a record of what happened,
    /// filed under its usual source.
    Export {
        format: Format,
        source: &'static str,
    },
    /// A PDF: code reads its text, and a model names the route.
    Pdf,
    /// A spreadsheet or a CSV file: read through a column mapping you confirm.
    Sheet { media_type: &'static str },
    /// A recording: audio, or a video whose sound is transcribed.
    Recording {
        media_type: &'static str,
        video: bool,
    },
    /// A picture: stored as a document under its hash. Its content is not read.
    Image { media_type: &'static str },
    /// Text in no format code knows.
    Text,
    /// Bytes in no format code knows.
    Unknown,
}

impl Sniffed {
    /// The words a receipt uses for what the file was taken to be.
    pub fn taken(&self) -> String {
        match self {
            Sniffed::Export { format, .. } => format!("{} export", format.name()),
            Sniffed::Pdf => "PDF".into(),
            Sniffed::Sheet { .. } => "sheet".into(),
            Sniffed::Recording { video: true, .. } => "video".into(),
            Sniffed::Recording { .. } => "audio".into(),
            Sniffed::Image { .. } => "image".into(),
            Sniffed::Text => "text".into(),
            Sniffed::Unknown => "unknown".into(),
        }
    }
}

/// Recognise a file by its content. `name` only tells an old Excel file from another
/// compound document, whose bytes begin the same way.
pub fn sniff(name: &str, bytes: &[u8]) -> Sniffed {
    if let Some(found) = binary(name, bytes) {
        return found;
    }
    let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let Ok(text) = std::str::from_utf8(body) else {
        return Sniffed::Unknown;
    };
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}'))
    {
        return Sniffed::Unknown;
    }
    textual(text)
}

fn export(format: Format, source: &'static str) -> Option<Sniffed> {
    Some(Sniffed::Export { format, source })
}

/// The brand of an ISO media file (MP4, M4A, MOV, HEIC), if it is one.
fn brand(bytes: &[u8]) -> Option<&[u8]> {
    (bytes.len() >= 12 && &bytes[4..8] == b"ftyp").then(|| &bytes[8..12])
}

fn binary(name: &str, bytes: &[u8]) -> Option<Sniffed> {
    let starts = |p: &[u8]| bytes.starts_with(p);
    let riff = |kind: &[u8]| bytes.len() >= 12 && starts(b"RIFF") && &bytes[8..12] == kind;
    let lower = name.to_ascii_lowercase();
    if starts(b"!BDN") {
        return export(Format::Pst, "mail");
    }
    if starts(b"%PDF-") {
        return Some(Sniffed::Pdf);
    }
    if starts(b"PK\x03\x04") {
        let head = &bytes[..bytes.len().min(4096)];
        let has = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
        if has(b"xl/") {
            return Some(Sniffed::Sheet {
                media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            });
        }
        if has(b"application/vnd.oasis.opendocument.spreadsheet") {
            return Some(Sniffed::Sheet {
                media_type: "application/vnd.oasis.opendocument.spreadsheet",
            });
        }
        return Some(Sniffed::Unknown);
    }
    if starts(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return Some(if lower.ends_with(".xls") {
            Sniffed::Sheet {
                media_type: "application/vnd.ms-excel",
            }
        } else {
            Sniffed::Unknown
        });
    }
    let image = |media_type| Some(Sniffed::Image { media_type });
    let audio = |media_type| {
        Some(Sniffed::Recording {
            media_type,
            video: false,
        })
    };
    let video = |media_type| {
        Some(Sniffed::Recording {
            media_type,
            video: true,
        })
    };
    if starts(b"\x89PNG\r\n\x1a\n") {
        return image("image/png");
    }
    if starts(b"\xff\xd8\xff") {
        return image("image/jpeg");
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return image("image/gif");
    }
    if riff(b"WEBP") {
        return image("image/webp");
    }
    if starts(b"II*\0") || starts(b"MM\0*") {
        return image("image/tiff");
    }
    if riff(b"WAVE") {
        return audio("audio/wav");
    }
    if starts(b"fLaC") {
        return audio("audio/flac");
    }
    if starts(b"OggS") {
        return audio("audio/ogg");
    }
    if starts(b"ID3") {
        return audio("audio/mpeg");
    }
    if starts(b"\x1a\x45\xdf\xa3") {
        return video("video/webm");
    }
    if let Some(brand) = brand(bytes) {
        return match brand {
            b"heic" | b"heix" | b"heif" | b"mif1" | b"msf1" | b"avif" => image("image/heic"),
            b"M4A " | b"M4B " | b"M4P " => audio("audio/mp4"),
            b"qt  " => video("video/quicktime"),
            b"3gp4" | b"3gp5" | b"3gp6" | b"3g2a" => video("video/3gpp"),
            _ => video("video/mp4"),
        };
    }
    // An MPEG audio frame: eleven sync bits, a valid layer and bitrate.
    if bytes.len() >= 4
        && bytes[0] == 0xff
        && bytes[1] & 0xe0 == 0xe0
        && bytes[1] & 0x06 != 0
        && bytes[2] & 0xf0 != 0xf0
    {
        return audio("audio/mpeg");
    }
    None
}

fn textual(text: &str) -> Sniffed {
    let head: String = text.chars().take(4096).collect();
    let trimmed = head.trim_start();
    let upper = head.to_ascii_uppercase();
    if trimmed.starts_with("BEGIN:VCALENDAR") {
        return Sniffed::Export {
            format: Format::Calendar,
            source: "calendar",
        };
    }
    if upper.contains("OFXHEADER") || upper.contains("<OFX>") {
        return Sniffed::Export {
            format: Format::Ofx,
            source: "bank",
        };
    }
    if mbox(&head) {
        let format = if head.contains("X-GM-THRID:") {
            Format::Takeout
        } else {
            Format::Mbox
        };
        return Sniffed::Export {
            format,
            source: "mail",
        };
    }
    if trimmed.starts_with('{') && telegram(text) {
        return Sniffed::Export {
            format: Format::Telegram,
            source: "chat",
        };
    }
    let lines: Vec<&str> = head.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.first().is_some_and(|l| whatsapp(l)) {
        return Sniffed::Export {
            format: Format::WhatsApp,
            source: "chat",
        };
    }
    if lines.iter().any(|l| beancount(l)) {
        return Sniffed::Export {
            format: Format::Beancount,
            source: "bank",
        };
    }
    if hledger(&lines) {
        return Sniffed::Export {
            format: Format::Hledger,
            source: "bank",
        };
    }
    if csv(&lines) {
        return Sniffed::Sheet {
            media_type: "text/csv",
        };
    }
    Sniffed::Text
}

/// An mbox starts with a `From ` line and goes on with mail headers.
fn mbox(head: &str) -> bool {
    let mut lines = head.lines();
    let Some(first) = lines.next() else {
        return false;
    };
    if !first.starts_with("From ") {
        return false;
    }
    lines.take(40).any(|l| {
        let l = l.to_ascii_lowercase();
        ["from:", "date:", "subject:", "message-id:", "to:"]
            .iter()
            .any(|h| l.starts_with(h))
    })
}

/// A Telegram Desktop export: an object with a `messages` list, or `chats.list`.
fn telegram(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    value
        .get("messages")
        .is_some_and(serde_json::Value::is_array)
        || value
            .get("chats")
            .and_then(|c| c.get("list"))
            .is_some_and(serde_json::Value::is_array)
}

/// The date a WhatsApp entry starts with, `12/03/2024`, and what follows it. The app never
/// writes the year first, so `2024-03-12` is some other transcript.
fn date_at(s: &str) -> Option<&str> {
    let mut rest = s;
    for part in 0..3 {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        let written = if part == 2 { 2..=4 } else { 1..=2 };
        if !written.contains(&digits) {
            return None;
        }
        rest = &rest[digits..];
        if part < 2 {
            rest = rest.strip_prefix(['/', '.', '-'])?;
        }
    }
    Some(rest)
}

fn time_at(s: &str) -> bool {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    (1..=2).contains(&digits)
        && s[digits..].starts_with(':')
        && s[digits + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .count()
            == 2
}

/// `[12/03/2024, 14:05:12] Name: text` or `12/03/2024, 14:05 - Name: text`.
fn whatsapp(line: &str) -> bool {
    let line = line.trim_start_matches(['\u{200e}', '\u{feff}']);
    let line = line.strip_prefix('[').unwrap_or(line);
    let Some(rest) = date_at(line) else {
        return false;
    };
    let rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    time_at(rest)
}

fn iso_date(line: &str) -> Option<&str> {
    let b = line.as_bytes();
    (b.len() >= 10
        && b[..4].iter().all(u8::is_ascii_digit)
        && matches!(b[4], b'-' | b'/')
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b[4]
        && b[8..10].iter().all(u8::is_ascii_digit))
    .then(|| &line[10..])
}

fn beancount(line: &str) -> bool {
    if line.starts_with("option \"") {
        return true;
    }
    iso_date(line).is_some_and(|rest| {
        let word = rest.split_whitespace().next().unwrap_or_default();
        matches!(
            word,
            "open" | "close" | "balance" | "pad" | "commodity" | "price" | "note" | "document"
        )
    })
}

/// A dated line, then indented postings to accounts written with colons.
fn hledger(lines: &[&str]) -> bool {
    lines.windows(2).any(|w| {
        iso_date(w[0]).is_some()
            && w[1].starts_with([' ', '\t'])
            && w[1]
                .split_whitespace()
                .next()
                .is_some_and(|account| account.contains(':'))
    })
}

/// At least two lines with the same number of separated columns, more than one.
fn csv(lines: &[&str]) -> bool {
    if lines.len() < 2 {
        return false;
    }
    [',', ';', '\t'].iter().any(|&sep| {
        let count = |l: &str| l.matches(sep).count();
        let first = count(lines[0]);
        first >= 1 && lines.iter().take(20).all(|l| count(l) == first)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_export(s: Sniffed, name: &str) -> bool {
        matches!(s, Sniffed::Export { format, .. } if format.name() == name)
    }

    #[test]
    fn known_exports_are_recognised_by_content_whatever_their_name() {
        let mbox = "From ada@example.org Mon Dec  8 10:00:00 2025\nFrom: Ada <ada@example.org>\nSubject: hi\n\nbody\n";
        assert!(is_export(sniff("notes.txt", mbox.as_bytes()), "mbox"));
        let takeout =
            format!("{mbox}X-GM-THRID: 1\n").replacen("\nSubject", "\nX-GM-THRID: 1\nSubject", 1);
        assert!(is_export(sniff("all.mbox", takeout.as_bytes()), "takeout"));
        assert!(is_export(
            sniff("x", b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"),
            "calendar"
        ));
        assert!(is_export(
            sniff("x", b"OFXHEADER:100\nDATA:OFXSGML\n<OFX>"),
            "ofx"
        ));
        assert!(is_export(sniff("x", b"!BDN\0\0\0\0"), "pst"));
        assert!(is_export(
            sniff(
                "x",
                b"[12/03/2024, 14:05:12] Ada: hello\n[12/03/2024, 14:06:00] Bo: hi\n"
            ),
            "whatsapp"
        ));
        assert!(is_export(
            sniff("x", b"12/03/2024, 14:05 - Ada: hello\n"),
            "whatsapp"
        ));
        assert!(is_export(
            sniff(
                "result.json",
                br#"{"name":"Ada","type":"personal_chat","messages":[]}"#
            ),
            "telegram"
        ));
        assert!(is_export(
            sniff("x", b"2024-01-01 open Assets:Bank EUR\n"),
            "beancount"
        ));
        assert!(is_export(
            sniff(
                "x",
                b"2024-01-02 Corner Bakery\n    expenses:food   4.50\n    assets:bank\n"
            ),
            "hledger"
        ));
    }

    #[test]
    fn documents_recordings_and_pictures_are_told_apart() {
        assert_eq!(sniff("x", b"%PDF-1.7\n"), Sniffed::Pdf);
        assert!(matches!(
            sniff("x", b"\x89PNG\r\n\x1a\n...."),
            Sniffed::Image { .. }
        ));
        assert!(matches!(
            sniff("x", b"\xff\xd8\xff\xe0...."),
            Sniffed::Image { .. }
        ));
        assert!(matches!(
            sniff("x", b"\0\0\0\x20ftypheic\0\0\0\0"),
            Sniffed::Image { .. }
        ));
        assert_eq!(
            sniff("x", b"\0\0\0\x20ftypM4A \0\0\0\0"),
            Sniffed::Recording {
                media_type: "audio/mp4",
                video: false
            }
        );
        assert!(matches!(
            sniff("x", b"\0\0\0\x20ftypisom\0\0\0\0"),
            Sniffed::Recording { video: true, .. }
        ));
        assert!(matches!(
            sniff("x", b"RIFF\0\0\0\0WAVEfmt "),
            Sniffed::Recording { video: false, .. }
        ));
        assert!(matches!(
            sniff("x", b"PK\x03\x04....xl/workbook.xml"),
            Sniffed::Sheet { .. }
        ));
        assert!(matches!(
            sniff("p.csv", b"date,amount\n2024-01-01,4\n"),
            Sniffed::Sheet { .. }
        ));
    }

    #[test]
    fn what_code_does_not_know_is_text_or_unknown_never_a_guess() {
        assert_eq!(
            sniff("notes.txt", b"Ideas for the offsite.\nBring snacks."),
            Sniffed::Text
        );
        // A transcript with the year first is not the WhatsApp export it was taken for.
        assert_eq!(
            sniff(
                "x",
                b"[2026-12-21 09:30] Maya: hello\n[2026-12-21 09:31] Sam: hi\n"
            ),
            Sniffed::Text
        );
        // A name is not a format: an `.mbox` of plain text is text.
        assert_eq!(sniff("mail.mbox", b"just some words"), Sniffed::Text);
        assert_eq!(
            sniff("blob.bin", &[0, 159, 146, 150, 1, 2, 3]),
            Sniffed::Unknown
        );
        assert_eq!(
            sniff("archive.zip", b"PK\x03\x04 nothing known"),
            Sniffed::Unknown
        );
        assert_eq!(
            sniff("x.doc", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"),
            Sniffed::Unknown
        );
    }
}
