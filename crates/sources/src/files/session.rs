//! Coding-agent session logs (issue 135): the JSON Lines transcripts that Claude Code
//! (`~/.claude/projects/<folder>/<session>.jsonl`) and Codex
//! (`~/.codex/sessions/YYYY/MM/DD/rollout-….jsonl`) write as you work.
//!
//! Two things are kept from a transcript: what you typed, and the one question the session
//! waits on, if it waits on one (issue #274). That question is asked in a turn's closing
//! message, the agent's last text before it handed the turn back to you, or through the
//! agent's question tool (issue #236): `AskUserQuestion` in Claude Code,
//! `request_user_input` and `request_user_input_async` in Codex. Of a closing message only
//! the question is kept; of a call, only its questions, not their options. Every other
//! text of the agent, every other tool call and all tool output, the agent's reasoning,
//! subagents, and the notices, reminders and commands the agent's program adds are not
//! imported. Ingest masks credentials in the text kept, as in every record's (#129).
//!
//! Every other record of the agent is withdrawn: handed over as deleted, with no words,
//! since an earlier read may have stored it while it was the question waited on. So is a
//! question you answered or turned away. One marked secret is never kept. Neither program
//! writes a line when it asks for permission to run a tool, so a permission prompt looks
//! like a tool still running, and nothing here can tell that one is waiting.
//!
//! Each is a `message` in the thread `<agent>:<session id>`, from you to the agent or
//! from the agent to you, with the session's title as its subject when the log has one.
//! Its account is the session's project folder. [`annotate`] adds what the rest of the
//! app reads a session by:
//!
//! - `agent`: `claude-code` or `codex`; `project`: the project folder;
//! - `asks`: on the question the session waits on, the question;
//! - `decision`: `true` on your answer to a question: what you typed next, or chose.
//!
//! A turn the agent is still working on has no closing message yet. A closing message
//! keeps one native id per turn, so when a turn goes on its new last text is the next
//! version of it, not a second message. A last line still being written is left for the
//! next read; any other line that is not JSON stops the file.
//!
//! Nothing here follows what a transcript says: its text is data.

use std::collections::HashMap;
use std::sync::LazyLock;

use kernel::nouns::{Event, EventId, Time, Value};
use regex::Regex;
use serde_json::Value as Json;

use super::envelope::{self, Body, Message, Recipients, Record};
use super::{Context, Parsed, Problem};

/// The agent a Claude Code session is with, as a handle.
pub const CLAUDE_CODE: &str = "claude-code";
/// The agent a Codex session is with, as a handle.
pub const CODEX: &str = "codex";

/// How a record arrived when the sessions source read it from its folder.
pub const METHOD: &str = "session_log";

/// The longest question a closing message is quoted by.
const QUOTE: usize = 280;

/// What the rest of the app reads a record of a session by, beside its words: [`annotate`]
/// adds it once the record is in the envelope.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Note {
    /// On the agent's record of the question the session waits on: the question.
    asks: Option<String>,
    /// On your answer to a question the agent asked.
    decision: bool,
    /// A record of the agent's that is not kept: handed over as deleted, with no words.
    withdrawn: bool,
}

/// Read one transcript: its records, and a note for each.
pub(crate) fn read(bytes: &[u8], cx: &Context<'_>) -> Result<(Parsed, Vec<Note>), Vec<Problem>> {
    let (lines, skipped) = lines(bytes)?;
    let codex = lines.iter().find_map(|(_, j)| agent_of(j)).ok_or_else(|| {
        vec![Problem::new(
            "the whole file",
            "it is not a Claude Code or Codex session log",
        )]
    })? == CODEX;
    let you = cx
        .options
        .me
        .first()
        .cloned()
        .unwrap_or_else(|| "you".into());
    let session = if codex {
        codex_session(&lines)
    } else {
        claude_session(&lines)
    }?;
    let (records, notes) = session.records(&you).into_iter().unzip();
    Ok((Parsed { records, skipped }, notes))
}

/// A transcript's lines by line number, and the problems with the ones left out.
type Lines = (Vec<(usize, Json)>, Vec<Problem>);

/// The lines of a transcript, parsed, by line number. A last line with no line break
/// after it that does not parse is still being written: it is left out, and said so.
fn lines(bytes: &[u8]) -> Result<Lines, Vec<Problem>> {
    let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let (head, tail) = bytes.split_at(whole);
    let head = std::str::from_utf8(head).map_err(|e| {
        vec![Problem::new(
            "the whole file",
            format!("it is not UTF-8: {e}"),
        )]
    })?;
    let mut out = Vec::new();
    let mut bad = Vec::new();
    let mut n = 0;
    for line in head.lines() {
        n += 1;
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Json>(line) {
            Ok(j) => out.push((n, j)),
            Err(e) => bad.push(Problem::new(
                format!("line {n}"),
                format!("it is not JSON: {e}"),
            )),
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    let mut skipped = Vec::new();
    if !tail.iter().all(u8::is_ascii_whitespace) {
        n += 1;
        match std::str::from_utf8(tail)
            .ok()
            .and_then(|t| serde_json::from_str::<Json>(t).ok())
        {
            Some(j) => out.push((n, j)),
            None => skipped.push(Problem::new(
                format!("line {n}"),
                "still being written; it is read next time",
            )),
        }
    }
    Ok((out, skipped))
}

/// Which agent wrote a line, if it says.
fn agent_of(j: &Json) -> Option<&'static str> {
    let kind = j["type"].as_str()?;
    if j["payload"].is_object()
        && matches!(
            kind,
            "session_meta" | "response_item" | "event_msg" | "turn_context"
        )
    {
        return Some(CODEX);
    }
    (j["sessionId"].is_string() && matches!(kind, "user" | "assistant")).then_some(CLAUDE_CODE)
}

fn time(j: &Json) -> Option<Time> {
    j.as_str()?
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|t| Time(t.as_second()))
}

/// One thing said in a turn, at a line of the log.
struct Said {
    line: usize,
    native: String,
    at: Time,
    text: String,
    from_you: bool,
}

/// One turn: what you typed to start it, the questions its tool asked you and your
/// answers, and the agent's last text in it.
#[derive(Default)]
struct Turn {
    /// Native id, time and text.
    prompt: Option<(String, Time, String)>,
    asked: Vec<Said>,
    /// The line it is on; native id, time and text.
    closing: Option<(usize, (String, Time, String))>,
    /// The agent called a tool after its last text: it is still working, unless you
    /// typed again.
    working: bool,
}

struct Session {
    agent: &'static str,
    id: String,
    project: String,
    title: Option<String>,
    turns: Vec<Turn>,
}

/// The native id of a question asked through the tool starts with this.
const QUESTION: &str = "question ";

impl Turn {
    /// The agent asks `questions` by the tool call `call`.
    fn asks(&mut self, line: usize, call: &str, at: Time, questions: &[String]) {
        self.asked.push(Said {
            line,
            native: format!("{QUESTION}{call}"),
            at,
            text: questions.join("\n"),
            from_you: false,
        });
    }

    /// The call is over: your answer to it, or none when you turned it away or its words
    /// are not in the log. Then the question is no longer asked: it loses its words, and
    /// [`annotate`] marks it deleted.
    fn answered(&mut self, line: usize, call: &str, at: Time, answer: Option<String>) {
        match answer {
            Some(text) => self.asked.push(Said {
                line,
                native: format!("answer {call}"),
                at,
                text,
                from_you: true,
            }),
            None => {
                let native = format!("{QUESTION}{call}");
                for s in self.asked.iter_mut().filter(|s| s.native == native) {
                    s.text.clear();
                }
            }
        }
    }
}

/// Your answers as one message: the answer alone to one question, else each after its
/// question.
fn answers(of: &[(String, String)]) -> Option<String> {
    match of {
        [] => None,
        [(_, answer)] => Some(answer.clone()),
        several => Some(
            several
                .iter()
                .map(|(question, answer)| format!("{question} {answer}"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    }
}

/// The text of `name` in each question of a tool call.
fn questions(of: &Json, name: &str) -> Vec<String> {
    of["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|q| q[name].as_str())
        .map(|q| q.trim().to_owned())
        .filter(|q| !q.is_empty())
        .collect()
}

/// A question as the rest of the app quotes it: on one line, cut short.
fn quote(text: &str) -> String {
    text.replace('\n', " ").chars().take(QUOTE).collect()
}

impl Session {
    /// Everything said in the session, in order. A turn still working has no closing
    /// message yet: what it wrote last has no words, so that it is withdrawn, since a read
    /// before its tool call may have kept it as one.
    fn said(turns: Vec<Turn>) -> Vec<Said> {
        let last = turns.len().saturating_sub(1);
        let mut out = Vec::new();
        for (n, turn) in turns.into_iter().enumerate() {
            if let Some((native, at, text)) = turn.prompt {
                out.push(Said {
                    line: 0,
                    native,
                    at,
                    text,
                    from_you: true,
                });
            }
            let mut rest = turn.asked;
            if let Some((line, (native, at, text))) = turn.closing {
                let working = n == last && turn.working;
                rest.push(Said {
                    line,
                    native,
                    at,
                    text: if working { String::new() } else { text },
                    from_you: false,
                });
            }
            rest.sort_by_key(|s| s.line);
            out.extend(rest);
        }
        out
    }

    /// The records of the session, each with its note. What you typed is kept. Of the
    /// agent's records only one keeps words: the question the session waits on, which is
    /// the last thing said in it, as the record that first asked it since you last wrote.
    /// That is when it was asked: an agent that goes on working after it asks through its
    /// question tool closes its turn still asking (#236). Its words are the question
    /// alone. Every other record of the agent is withdrawn.
    fn records(self, you: &str) -> Vec<(Record, Note)> {
        let said = Self::said(self.turns);
        let mut notes = vec![Note::default(); said.len()];
        // Whether the agent's last record asked you something, and the tool's open question.
        let (mut waiting, mut open) = (false, None::<String>);
        for (s, note) in said.iter().zip(notes.iter_mut()) {
            if s.from_you {
                note.decision = waiting;
                (waiting, open) = (false, None);
                continue;
            }
            note.withdrawn = true;
            if s.text.is_empty() {
                continue;
            }
            let by_tool = s.native.starts_with(QUESTION);
            if by_tool {
                open = Some(quote(&s.text));
            }
            note.asks = match by_tool {
                true => open.clone(),
                false => asks(&s.text).or_else(|| open.clone()),
            };
            waiting = note.asks.is_some();
        }
        let latest = said.iter().rposition(|s| s.from_you || !s.text.is_empty());
        let kept = latest.filter(|&i| !said[i].from_you).and_then(|i| {
            let question = notes[i].asks.clone()?;
            let since = said[..i]
                .iter()
                .rposition(|s| s.from_you)
                .map_or(0, |y| y + 1);
            (since..=i).find(|&j| notes[j].asks.as_ref() == Some(&question))
        });
        for (i, note) in notes.iter_mut().enumerate() {
            if Some(i) == kept {
                note.withdrawn = false;
            } else if note.withdrawn {
                note.asks = None;
            }
        }
        let thread = format!("{}:{}", self.agent, self.id);
        said.into_iter()
            .zip(notes)
            .map(|(s, note)| {
                let text = match (s.from_you, &note) {
                    (true, _) => s.text,
                    (
                        false,
                        Note {
                            withdrawn: true, ..
                        },
                    ) => String::new(),
                    _ if s.native.starts_with(QUESTION) => s.text,
                    _ => note.asks.clone().unwrap_or_default(),
                };
                let (from, to) = match s.from_you {
                    true => (you, self.agent),
                    false => (self.agent, you),
                };
                let record = Record {
                    source_ts: s.at,
                    account_id: self.project.clone(),
                    native_id: s.native,
                    edited_at: None,
                    body: Body::Message(Message {
                        thread_id: thread.clone(),
                        automated: None,
                        channel_id: None,
                        sender_id: from.into(),
                        sender_name: None,
                        recipients: Recipients {
                            to: vec![to.into()],
                            cc: Vec::new(),
                        },
                        subject: self.title.clone(),
                        body_text: text,
                        is_from_self: s.from_you,
                    }),
                };
                (record, note)
            })
            .collect()
    }
}

fn missing(what: &str) -> Vec<Problem> {
    vec![Problem::new(
        "the whole file",
        format!("it names no {what}"),
    )]
}

// ---------------------------------------------------------------------------
// Claude Code

/// Text your agent's program puts in a turn of yours: never what you typed.
const ADDED: [&str; 6] = [
    "<command-name>",
    "<command-message>",
    "<command-args>",
    "<local-command-",
    "<task-notification>",
    "[Request interrupted",
];

static REMINDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)<system-reminder>.*?</system-reminder>").expect("a valid pattern")
});

/// The tool Claude Code asks you a question with.
const ASK: &str = "AskUserQuestion";

/// Your answers in the result of a question call: by question in the line's own result,
/// or else in the result's text, as `"question"="answer"`.
fn claude_answers(line: &Json, result: &Json, asked: &[String]) -> Option<String> {
    let by_question = &line["toolUseResult"]["answers"];
    let text = match &result["content"] {
        Json::String(s) => s.clone(),
        blocks => blocks[0]["text"].as_str().unwrap_or_default().to_owned(),
    };
    let found: Vec<(String, String)> = asked
        .iter()
        .filter_map(|q| {
            let answer = by_question[q.as_str()].as_str().or_else(|| {
                let (_, after) = text.split_once(&format!("\"{q}\"=\""))?;
                after.split_once('"').map(|(answer, _)| answer)
            })?;
            Some((q.clone(), answer.trim().to_owned()))
        })
        .filter(|(_, answer)| !answer.is_empty())
        .collect();
    answers(&found)
}

fn claude_session(lines: &[(usize, Json)]) -> Result<Session, Vec<Problem>> {
    // Each question call with no result yet: its turn and its questions.
    let mut open: HashMap<String, (usize, Vec<String>)> = HashMap::new();
    let mut id = None;
    let mut project = None;
    let mut title = None;
    let mut summary = None;
    let mut turns: Vec<Turn> = Vec::new();
    for (n, j) in lines {
        let kind = j["type"].as_str().unwrap_or_default();
        match kind {
            "custom-title" => title = j["customTitle"].as_str().map(str::to_owned),
            "summary" if summary.is_none() => summary = j["summary"].as_str().map(str::to_owned),
            "user" | "assistant" => {}
            _ => continue,
        }
        if !matches!(kind, "user" | "assistant")
            || j["isSidechain"] == true
            || j["isMeta"] == true
            || j["isCompactSummary"] == true
            || j["isApiErrorMessage"] == true
        {
            continue;
        }
        if id.is_none() {
            id = j["sessionId"].as_str().map(str::to_owned);
        }
        if project.is_none() {
            project = j["cwd"].as_str().map(str::to_owned);
        }
        let content = &j["message"]["content"];
        let blocks: Vec<&Json> = match content {
            Json::Array(blocks) => blocks.iter().collect(),
            _ => Vec::new(),
        };
        let at = time(&j["timestamp"]);
        if kind == "user" {
            // A tool's result is a user line with no text of yours: it is left out. A
            // message from another session or the app carries an origin that is not you.
            if j.get("origin").is_some_and(|o| o["kind"] != "human") {
                continue;
            }
            for result in blocks.iter().filter(|b| b["type"] == "tool_result") {
                let call = result["tool_use_id"].as_str().unwrap_or_default();
                if let (Some(at), Some((turn, asked))) = (at, open.remove(call)) {
                    turns[turn].answered(*n, call, at, claude_answers(j, result, &asked));
                }
            }
            let typed = match content {
                Json::String(s) => s.clone(),
                _ => blocks
                    .iter()
                    .filter(|b| b["type"] == "text")
                    .filter_map(|b| b["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            let typed = REMINDER.replace_all(&typed, "");
            let typed = typed.trim();
            if typed.is_empty() || ADDED.iter().any(|a| typed.starts_with(a)) {
                continue;
            }
            let Some(at) = at else { continue };
            let native = j["uuid"]
                .as_str()
                .map_or_else(|| format!("line {n}"), str::to_owned);
            turns.push(Turn {
                prompt: Some((native, at, typed.to_owned())),
                ..Turn::default()
            });
            continue;
        }
        if turns.is_empty() {
            turns.push(Turn::default());
        }
        let this = turns.len() - 1;
        let turn = &mut turns[this];
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default().trim();
                    if let (false, Some(at)) = (text.is_empty(), at) {
                        let native = match &turn.prompt {
                            Some((prompt, ..)) => format!("closing {prompt}"),
                            None => "closing start".into(),
                        };
                        turn.closing = Some((*n, (native, at, text.to_owned())));
                        turn.working = false;
                    }
                }
                Some("tool_use") => {
                    turn.working = true;
                    let asked = questions(&block["input"], "question");
                    if let (true, Some(call), Some(at), false) = (
                        block["name"] == ASK,
                        block["id"].as_str(),
                        at,
                        asked.is_empty(),
                    ) {
                        turn.asks(*n, call, at, &asked);
                        open.insert(call.to_owned(), (this, asked));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(Session {
        agent: CLAUDE_CODE,
        id: id.ok_or_else(|| missing("session id"))?,
        project: project.unwrap_or_default(),
        title: title.or(summary).map(|t| t.trim().to_owned()),
        turns,
    })
}

// ---------------------------------------------------------------------------
// Codex

/// The tool Codex asks you a question with and waits; its answers are the call's output.
const ASK_AND_WAIT: &str = "request_user_input";
/// The one it asks with and goes on working; your answer comes as a message of yours.
const ASK_AND_GO_ON: &str = "request_user_input_async";

/// Your answer to a question asked with [`ASK_AND_GO_ON`], as the program words it.
static REPLY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)^<send_user_message_question_reply>(.*)</send_user_message_question_reply>$")
        .expect("a valid pattern")
});

/// The answers in a message that is only such a reply.
fn codex_reply(typed: &str) -> Option<String> {
    let inside = REPLY.captures(typed)?.get(1)?.as_str();
    let replies: Vec<Json> = serde_json::from_str(inside.trim()).ok()?;
    let found: Vec<(String, String)> = replies
        .iter()
        .filter_map(|r| {
            let word = |name: &str| r[name].as_str().map(|t| t.trim().to_owned());
            Some((word("question")?, word("answer")?))
        })
        .filter(|(_, answer)| !answer.is_empty())
        .collect();
    answers(&found)
}

/// The answers in the output of a call that waited, for its questions.
fn codex_answers(output: &Json, asked: &Json) -> Option<String> {
    let output: Json = serde_json::from_str(output.as_str()?).ok()?;
    let found: Vec<(String, String)> = asked["questions"]
        .as_array()?
        .iter()
        .filter_map(|q| {
            let given = output["answers"][q["id"].as_str()?]["answers"].as_array()?;
            let given: Vec<&str> = given.iter().filter_map(Json::as_str).collect();
            Some((q["question"].as_str()?.trim().to_owned(), given.join(", ")))
        })
        .filter(|(_, answer)| !answer.is_empty())
        .collect();
    answers(&found)
}

fn codex_session(lines: &[(usize, Json)]) -> Result<Session, Vec<Problem>> {
    // Newer logs record what you typed as a completed `UserMessage` item; older ones as
    // a `user_message` event. A log with the first reads only those.
    let items = lines.iter().any(|(_, j)| {
        j["type"] == "event_msg"
            && j["payload"]["type"] == "item_completed"
            && j["payload"]["item"]["type"] == "UserMessage"
    });
    let mut id = None;
    let mut project = None;
    let mut turns: Vec<Turn> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut current: Option<usize> = None;
    // Each call that waits for its answer: its turn and what it asked.
    let mut open: HashMap<String, (usize, Json)> = HashMap::new();
    let mut turn_of =
        |turns: &mut Vec<Turn>, turn_id: Option<&str>, current: &mut Option<usize>| {
            let n = match turn_id {
                Some(t) => *by_id.entry(t.to_owned()).or_insert_with(|| {
                    turns.push(Turn::default());
                    turns.len() - 1
                }),
                None => current.unwrap_or_else(|| {
                    turns.push(Turn::default());
                    turns.len() - 1
                }),
            };
            *current = Some(n);
            n
        };
    for (n, j) in lines {
        let p = &j["payload"];
        match j["type"].as_str() {
            Some("session_meta") => {
                id = id.or_else(|| {
                    p["id"]
                        .as_str()
                        .or(p["session_id"].as_str())
                        .map(str::to_owned)
                });
                project = project.or_else(|| p["cwd"].as_str().map(str::to_owned));
                continue;
            }
            Some("event_msg") => {}
            Some("response_item") => {
                let call = p["call_id"].as_str().unwrap_or_default();
                let Some(at) = time(&j["timestamp"]) else {
                    continue;
                };
                if p["type"] == "function_call_output"
                    && let Some((turn, asked)) = open.remove(call)
                {
                    turns[turn].answered(*n, call, at, codex_answers(&p["output"], &asked));
                }
                let name = p["name"].as_str().unwrap_or_default();
                if p["type"] != "function_call" || ![ASK_AND_WAIT, ASK_AND_GO_ON].contains(&name) {
                    continue;
                }
                let Some(asked) = p["arguments"]
                    .as_str()
                    .and_then(|a| serde_json::from_str::<Json>(a).ok())
                else {
                    continue;
                };
                let secret = asked["questions"]
                    .as_array()
                    .is_some_and(|qs| qs.iter().any(|q| q["isSecret"] == true));
                let waits = name == ASK_AND_WAIT;
                let says = questions(&asked, if waits { "question" } else { "title" });
                if secret || says.is_empty() {
                    continue;
                }
                let t = turn_of(&mut turns, None, &mut current);
                turns[t].asks(*n, call, at, &says);
                if waits {
                    open.insert(call.to_owned(), (t, asked));
                }
                continue;
            }
            _ => continue,
        }
        let at = time(&j["timestamp"]);
        let turn_id = p["turn_id"].as_str();
        match p["type"].as_str() {
            Some("task_started") => {
                turn_of(&mut turns, turn_id, &mut current);
            }
            Some("item_completed") if items && p["item"]["type"] == "UserMessage" => {
                let typed = p["item"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|c| c["type"] == "text")
                    .filter_map(|c| c["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let native = p["item"]["id"]
                    .as_str()
                    .map_or_else(|| format!("line {n}"), str::to_owned);
                let typed = typed.trim();
                if let (false, Some(at)) = (typed.is_empty(), at) {
                    let t = turn_of(&mut turns, turn_id, &mut current);
                    let reply = codex_reply(typed);
                    let turn = &mut turns[t];
                    let answers = reply.is_some() || turn.asked.last().is_some_and(|s| !s.from_you);
                    let text = reply.unwrap_or_else(|| typed.to_owned());
                    if turn.prompt.is_some() && answers {
                        turn.asked.push(Said {
                            line: *n,
                            native,
                            at,
                            text,
                            from_you: true,
                        });
                    } else {
                        turn.prompt = Some((native, at, text));
                    }
                }
            }
            Some("user_message") if !items => {
                let typed = p["message"].as_str().unwrap_or_default().trim();
                if let (false, Some(at)) = (typed.is_empty(), at) {
                    let t = turn_of(&mut turns, turn_id, &mut current);
                    turns[t].prompt = Some((format!("line {n}"), at, typed.to_owned()));
                }
            }
            Some("task_complete") => {
                let closing = p["last_agent_message"].as_str().unwrap_or_default().trim();
                let t = turn_of(&mut turns, turn_id, &mut current);
                if let (false, Some(at)) = (closing.is_empty(), at) {
                    let native = match turn_id {
                        Some(turn) => format!("closing {turn}"),
                        None => format!("closing line {n}"),
                    };
                    turns[t].closing = Some((*n, (native, at, closing.to_owned())));
                }
                current = None;
            }
            _ => {}
        }
    }
    Ok(Session {
        agent: CODEX,
        id: id.ok_or_else(|| missing("session id"))?,
        project: project.unwrap_or_default(),
        title: None,
        turns,
    })
}

// ---------------------------------------------------------------------------
// What the rest of the app reads a session by

/// Add `agent`, `project`, `asks` and `decision` to a transcript's records, by the notes
/// [`read`] gave them, in the same order. A withdrawn record is marked deleted. The
/// question kept is the session's own: two sessions can end on the same words in the same
/// minute, so its content key, and so its id, names its session too.
pub(crate) fn annotate(events: &mut [Event], notes: &[Note]) {
    for (e, note) in events.iter_mut().zip(notes) {
        let thread = e
            .fields
            .get("thread_id")
            .and_then(Value::as_text)
            .unwrap_or_default()
            .to_owned();
        let project = seen(e, "account_id");
        let agent = thread.split(':').next().unwrap_or_default().to_owned();
        e.fields.insert("agent".into(), Value::Text(agent));
        if !project.is_empty() {
            e.fields.insert("project".into(), Value::Text(project));
        }
        if note.withdrawn {
            e.deleted = true;
            continue;
        }
        if note.decision {
            e.fields.insert("decision".into(), Value::Bool(true));
        }
        if let Some(question) = &note.asks {
            e.fields
                .insert("asks".into(), Value::Text(question.clone()));
            if let Some(key) = &mut e.content_key {
                *key = envelope::key_with(key, &thread);
                e.id = EventId::new(envelope::id_of(key));
            }
        }
    }
}

/// Where the record was seen: its account, which for a session is its project folder.
fn seen(e: &Event, name: &str) -> String {
    let lines = e
        .fields
        .get("seen_via")
        .and_then(Value::as_text)
        .and_then(|t| serde_json::from_str::<Json>(t).ok());
    lines
        .as_ref()
        .and_then(|l| l[0][name].as_str())
        .unwrap_or_default()
        .to_owned()
}

static APPROVAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:approve|your approval|go-ahead|go ahead|please confirm|confirm (?:that|whether|if)|your (?:call|decision)|waiting (?:for|on) you)\b",
    )
    .expect("a valid pattern")
});

static LIST_MARK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:[-*•>]|\d+[.)])\s+").expect("a valid pattern"));

/// The question a closing message ends on, if it asks you to decide or approve: of its
/// last three sentences outside code, the last that is a question, or else one that asks
/// for your approval.
pub fn asks(text: &str) -> Option<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let line = LIST_MARK.replace(line, "");
        let mut from = 0;
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        for (i, (at, c)) in chars.iter().enumerate() {
            let ends = matches!(c, '.' | '!' | '?')
                && chars
                    .get(i + 1)
                    .is_none_or(|(_, next)| next.is_whitespace());
            if ends {
                let end = at + c.len_utf8();
                sentences.push(line[from..end].to_owned());
                from = end;
            }
        }
        sentences.push(line[from..].to_owned());
    }
    let last: Vec<String> = sentences
        .iter()
        .map(|s| {
            s.trim()
                .trim_matches(|c: char| matches!(c, '*' | '_' | '`'))
                .trim()
                .to_owned()
        })
        .filter(|s| !s.is_empty())
        .rev()
        .take(3)
        .collect();
    let chosen = last
        .iter()
        .find(|s| s.ends_with('?'))
        .or_else(|| last.iter().find(|s| APPROVAL.is_match(s)))?;
    Some(quote(chosen))
}

#[cfg(test)]
mod tests {
    use super::asks;

    #[test]
    fn a_closing_message_asks_when_it_ends_on_a_question_or_an_approval() {
        assert_eq!(
            asks("Done.\n\n**Want me to commit this?**").as_deref(),
            Some("Want me to commit this?")
        );
        assert_eq!(
            asks("The plan is ready. Once you approve it, I'll start.").as_deref(),
            Some("Once you approve it, I'll start.")
        );
        assert_eq!(asks("The review was approved and merged."), None);
        assert_eq!(
            asks("Is it fast? Yes. It runs in a second. Tests pass. Done."),
            None
        );
        assert_eq!(asks("```\nwhy?\n```\nAll tests pass."), None);
    }
}
