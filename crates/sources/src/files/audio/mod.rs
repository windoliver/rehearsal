//! Recordings (package 6.2, sentences 4 and 10; design §10 "Audio and video").
//!
//! A recording is transcribed on this machine and split into speaker turns, behind the
//! [`Speech`] port: [`Local`] decodes it ([`decode`]), transcribes it with Whisper
//! base.en on the CPU ([`whisper`]) and groups its segments by voice ([`voices`]). The
//! speech models are fetched once by `rehearsal audio install` ([`install`]): each file
//! is pinned by its SHA-256 and checked before it is kept.
//!
//! A transcript is filed as a meeting ([`meeting`]): one event, with its turns as
//! messages. Each turn's sender is "speaker 1", "speaker 2"…, never a name: a wrong name
//! on a turn would teach the wrong person's model, and package 4.4 keeps whatever is
//! taken from a turn so labelled in the "maybe" list.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use kernel::nouns::{Span, Time};
use sha2::{Digest, Sha256};

use super::envelope::{Body, CalendarEvent, Message, Recipients, Record, hex};

pub mod decode;
pub mod mel;
pub mod voices;
pub mod whisper;

/// One stretch of speech by one voice.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    /// 1, 2, …: which voice, in the order they first speak.
    pub speaker: u32,
    /// From the start of the recording.
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// A recording, transcribed.
#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    pub turns: Vec<Turn>,
    pub duration_ms: u64,
}

impl Transcript {
    /// How many voices it holds.
    pub fn speakers(&self) -> u32 {
        self.turns.iter().map(|t| t.speaker).max().unwrap_or(0)
    }
}

/// Why a recording was not transcribed.
#[derive(Clone, Debug, PartialEq)]
pub enum NotTranscribed {
    /// The speech models are not installed: `rehearsal audio install` fetches them.
    NoModels,
    /// It is queued to be transcribed on this machine, away from the request.
    Queued,
    /// It could not be transcribed, and why.
    Failed(String),
}

impl std::fmt::Display for NotTranscribed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotTranscribed::NoModels => {
                f.write_str("the speech models are not installed: run rehearsal audio install")
            }
            NotTranscribed::Queued => f.write_str("it is being transcribed on this machine"),
            NotTranscribed::Failed(why) => write!(f, "it could not be transcribed: {why}"),
        }
    }
}

/// Speech to text, on this machine, split into speaker turns. Nothing leaves the machine.
pub trait Speech: Send + Sync {
    fn transcribe(&self, bytes: &[u8], media_type: &str) -> Result<Transcript, NotTranscribed>;
}

/// The speech engine over the models in a folder.
pub struct Local {
    dir: PathBuf,
}

impl Local {
    pub fn new(dir: impl Into<PathBuf>) -> Local {
        Local { dir: dir.into() }
    }

    /// Whether the models are installed, checked by size; their hashes were checked when
    /// they were fetched.
    pub fn ready(&self) -> Result<(), NotTranscribed> {
        if missing(&self.dir, MODELS).is_empty() {
            Ok(())
        } else {
            Err(NotTranscribed::NoModels)
        }
    }
}

impl Speech for Local {
    fn transcribe(&self, bytes: &[u8], media_type: &str) -> Result<Transcript, NotTranscribed> {
        self.ready()?;
        let pcm = decode::pcm16k(bytes, media_type).map_err(NotTranscribed::Failed)?;
        let mut engine =
            whisper::Engine::load(&self.dir.join(WHISPER)).map_err(NotTranscribed::Failed)?;
        let segments = engine.segments(&pcm).map_err(NotTranscribed::Failed)?;
        Ok(Transcript {
            turns: voices::turns(&pcm, &segments),
            duration_ms: pcm.len() as u64 * 1000 / u64::from(decode::RATE),
        })
    }
}

// ---------------------------------------------------------------------------
// The models

/// One file a speech engine reads, pinned by its hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub bytes: u64,
}

/// Whisper base.en, at one revision of its published weights.
/// The folder under the models folder that holds Whisper base.en.
pub const WHISPER: &str = "whisper-base.en";

pub const MODELS: &[Model] = &[
    Model {
        file: "whisper-base.en/config.json",
        url: "https://huggingface.co/openai/whisper-base.en/resolve/911407f4214e0e1d82085af863093ec0b66f9cd6/config.json",
        sha256: "160c1df40a60d4ef5a6014d536fd845c33aabfd1f318458ac7f87cfe91ebbe76",
        bytes: 1_937,
    },
    Model {
        file: "whisper-base.en/tokenizer.json",
        url: "https://huggingface.co/openai/whisper-base.en/resolve/911407f4214e0e1d82085af863093ec0b66f9cd6/tokenizer.json",
        sha256: "5eb60cec1e77aeeb6869a2bb5a8e01a84c3fe5d072d75369343021fe6f5310d0",
        bytes: 2_405_679,
    },
    Model {
        file: "whisper-base.en/model.safetensors",
        url: "https://huggingface.co/openai/whisper-base.en/resolve/911407f4214e0e1d82085af863093ec0b66f9cd6/model.safetensors",
        sha256: "d4dd5542fd6a1d35639e21384238f3bfe6c557c849d392b5905d33ee29e71db5",
        bytes: 290_401_888,
    },
];

/// Where a data folder keeps its speech models.
pub fn models_dir(root: &Path) -> PathBuf {
    root.join("models").join("speech")
}

/// The files of `models` not in `dir` at their pinned size.
pub fn missing<'m>(dir: &Path, models: &'m [Model]) -> Vec<&'m Model> {
    models
        .iter()
        .filter(|m| {
            !dir.join(m.file)
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_file() && meta.len() == m.bytes)
        })
        .collect()
}

/// What [`install`] did with one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetched {
    /// Already here with the pinned hash.
    Kept(String),
    /// Fetched and checked.
    Fetched(String),
}

/// Fetch each model file that is missing, check its hash, and keep it. A file whose
/// bytes are not the pinned ones is not kept, and nothing after it is fetched.
pub fn install(
    dir: &Path,
    models: &[Model],
    fetch: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<Fetched>, String> {
    let mut done = Vec::new();
    for m in models {
        let path = dir.join(m.file);
        if path.symlink_metadata().is_ok_and(|meta| meta.is_file())
            && fs::read(&path).is_ok_and(|b| hex(&Sha256::digest(&b)) == m.sha256)
        {
            done.push(Fetched::Kept(m.file.to_owned()));
            continue;
        }
        let bytes = fetch(m.url).map_err(|e| format!("{}: {e}", m.file))?;
        let got = hex(&Sha256::digest(&bytes));
        if got != m.sha256 {
            return Err(format!(
                "{}: the bytes fetched are not the pinned ones (sha256 {got}, pinned {}); nothing was kept",
                m.file, m.sha256
            ));
        }
        let parent = path.parent().expect("a model file is inside the folder");
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let partial = parent.join(format!(".{}.partial", sha_name(m)));
        let mut out = fs::File::create(&partial).map_err(|e| e.to_string())?;
        out.write_all(&bytes)
            .and_then(|()| out.sync_all())
            .map_err(|e| e.to_string())?;
        fs::rename(&partial, &path).map_err(|e| e.to_string())?;
        done.push(Fetched::Fetched(m.file.to_owned()));
    }
    Ok(done)
}

fn sha_name(m: &Model) -> &str {
    &m.sha256[..16]
}

/// Fetch a file over HTTPS. A read: nothing is sent but the request.
pub fn fetch_http(url: &str) -> Result<Vec<u8>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client.get(url).send().map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("the server answered {}", response.status()));
    }
    response
        .bytes()
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Filing

/// When an MP4, M4A or MOV recording says it was made: its movie header's creation time.
pub fn recorded_at(bytes: &[u8]) -> Option<Time> {
    // Seconds from 1904-01-01 to 1970-01-01.
    const MAC_EPOCH: i64 = 2_082_844_800;
    let at = bytes.windows(4).position(|w| w == b"mvhd")?;
    let body = bytes.get(at + 4..)?;
    let version = *body.first()?;
    let seconds = if version == 1 {
        i64::try_from(u64::from_be_bytes(body.get(4..12)?.try_into().ok()?)).ok()?
    } else {
        i64::from(u32::from_be_bytes(body.get(4..8)?.try_into().ok()?))
    };
    (seconds > MAC_EPOCH).then(|| Time(seconds - MAC_EPOCH))
}

/// "speaker 1", "speaker 2", …
pub fn label(speaker: u32) -> String {
    format!("speaker {speaker}")
}

/// The thread a meeting's turns share, from the recording's hash.
pub fn meeting_id(sha256: &str) -> String {
    format!("meeting:{}", &sha256[..sha256.len().min(16)])
}

/// A transcript filed as a meeting: one event, then each turn as a message from its
/// speaker's label to the other voices.
pub fn meeting(transcript: &Transcript, title: &str, start: Time, sha256: &str) -> Vec<Record> {
    let thread = meeting_id(sha256);
    let labels: Vec<String> = (1..=transcript.speakers()).map(label).collect();
    let millis = |ms: u64| Span(i64::try_from(ms / 1000).unwrap_or(i64::MAX));
    let mut records = vec![Record {
        source_ts: start,
        account_id: String::new(),
        native_id: thread.clone(),
        edited_at: None,
        body: Body::Event(CalendarEvent {
            organiser: String::new(),
            start,
            end: Some(start.plus(millis(transcript.duration_ms))),
            all_day: false,
            title: format!("Recording: {title}"),
            description: None,
            location: None,
            attendees: labels.clone(),
            responses: Default::default(),
            recurrence: None,
            exdates: None,
            time_zone: None,
            sitting: None,
            status: None,
        }),
    }];
    for (n, turn) in transcript.turns.iter().enumerate() {
        let me = label(turn.speaker);
        records.push(Record {
            source_ts: start.plus(millis(turn.start_ms)),
            account_id: String::new(),
            native_id: format!("{thread}#turn-{}", n + 1),
            edited_at: None,
            body: Body::Message(Message {
                thread_id: thread.clone(),
                sender_id: me.clone(),
                sender_name: None,
                recipients: Recipients {
                    to: labels.iter().filter(|l| **l != me).cloned().collect(),
                    cc: Vec::new(),
                },
                subject: None,
                body_text: turn.text.clone(),
                is_from_self: false,
                automated: None,
                channel_id: None,
            }),
        });
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(bytes: &'static [u8], sha: &'static str) -> Model {
        Model {
            file: "m/weights.bin",
            url: "http://models.invalid/weights.bin",
            sha256: sha,
            bytes: bytes.len() as u64,
        }
    }

    #[test]
    fn a_model_file_is_kept_only_with_its_pinned_hash() {
        let dir = tempfile::tempdir().unwrap();
        const GOOD: &[u8] = b"weights";
        let sha: &'static str = Box::leak(hex(&Sha256::digest(GOOD)).into_boxed_str());
        let m = model(GOOD, sha);
        let wrong = |_: &str| Ok(b"tampered".to_vec());
        let e = install(dir.path(), &[m], &wrong).unwrap_err();
        assert!(e.contains("not the pinned ones"), "{e}");
        assert_eq!(missing(dir.path(), &[m]).len(), 1);

        let right = |url: &str| {
            assert_eq!(url, "http://models.invalid/weights.bin");
            Ok(GOOD.to_vec())
        };
        assert_eq!(
            install(dir.path(), &[m], &right).unwrap(),
            [Fetched::Fetched("m/weights.bin".into())]
        );
        assert!(missing(dir.path(), &[m]).is_empty());
        let never = |_: &str| -> Result<Vec<u8>, String> { panic!("nothing to fetch") };
        assert_eq!(
            install(dir.path(), &[m], &never).unwrap(),
            [Fetched::Kept("m/weights.bin".into())]
        );
    }

    #[test]
    fn without_the_models_nothing_is_transcribed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            Local::new(dir.path()).transcribe(b"RIFF", "audio/wav"),
            Err(NotTranscribed::NoModels)
        );
    }

    #[test]
    fn a_movie_header_gives_the_time_a_recording_was_made() {
        // The header counts seconds from 1904-01-01.
        let made = Time::parse("2025-12-08T10:00:00Z").unwrap();
        let mut bytes = b"\0\0\0\x20ftypM4A \0\0\0\0....moov\0\0\0\x6cmvhd".to_vec();
        bytes.extend([0, 0, 0, 0]);
        bytes.extend(u32::try_from(made.0 + 2_082_844_800).unwrap().to_be_bytes());
        assert_eq!(recorded_at(&bytes), Some(made));
        assert_eq!(recorded_at(b"RIFF....WAVE"), None);
    }

    #[test]
    fn a_meeting_is_one_event_and_its_turns_from_speaker_labels() {
        let t = Transcript {
            turns: vec![
                Turn {
                    speaker: 1,
                    start_ms: 0,
                    end_ms: 4_000,
                    text: "Shall we start?".into(),
                },
                Turn {
                    speaker: 2,
                    start_ms: 4_000,
                    end_ms: 9_000,
                    text: "Yes.".into(),
                },
            ],
            duration_ms: 60_000,
        };
        let start = Time::parse("2025-12-08T10:00:00Z").unwrap();
        let records = meeting(&t, "sync", start, &"ab".repeat(32));
        assert_eq!(records.len(), 3);
        let Body::Event(e) = &records[0].body else {
            panic!("an event first")
        };
        assert_eq!(e.attendees, ["speaker 1", "speaker 2"]);
        assert_eq!(e.end, Some(start.plus(Span(60))));
        let Body::Message(m) = &records[2].body else {
            panic!("a turn")
        };
        assert_eq!(m.sender_id, "speaker 2");
        assert_eq!(m.recipients.to, ["speaker 1"]);
        assert_eq!(m.thread_id, meeting_id(&"ab".repeat(32)));
        assert_eq!(records[2].source_ts, start.plus(Span(4)));
    }
}
