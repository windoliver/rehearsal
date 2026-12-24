import { useEffect, useRef, useState } from "react";
import { Link } from "../../app/Link";
import { agentServed, fillAgent } from "../../app/Agent";
import { navigate } from "../../app/router";
import { day } from "../../time";
import { ShareBar } from "../../parts/ShareBar";
import { RunTimeline } from "../../parts/RunTimeline";
import { type Base, date, key, percent, pretty, sentence, pathSummary, fidelityReason, rehearsal, request, Screen, Section, useRemote } from "./shared";
import type { Paths } from "./Compare";
import { Citation, type Source } from "./Citation";
import { Facts, factWords, type Fact } from "./Facts";
import { Advice, type Guidance } from "./Guidance";
import { StoryScene } from "./StoryScene";
import { SET_UP, type LocalModelState } from "../LocalModel";

type Rehearsal = { person: string; rehearsal: string };
type Predictions = {
  samples: number;
  draw: number;
  failed: number;
  shown?: { says: string; sample: number; means: string };
  spread: { count: number; means: string }[];
};
type Turn = {
  n: number;
  draft: string;
  at: string;
  channel: string;
  notes: { note: string; words?: string }[];
  timing: { summary?: string; basis: string };
  reply: { predictions?: Predictions; why?: string };
};
/** The name on a person's card. The server sends the identifier when the card has none. */
const named = (id: string, name: string) => (name === id ? sentence(id) : name);
type Step =
  | { at: string; engine: string; who: string[]; names?: string[]; fields: Record<string, unknown> }
  | { at: string; speaker: string; name: string; speech: string; trigger: string; cites: (Source | null)[] };
type Chat = Base & {
  person: string;
  /** The name on the person's card, or `person` when the card has none (issue 329). */
  name: string;
  why: string;
  mode: string;
  turns: Turn[];
  choice?: string;
  situation?: string;
  plan?: { text: string; ask: string; cue: object; expires: string; basis: string };
  planned?: boolean;
  take?: { open: boolean; why?: string };
  forecasts?: { state: string; reason?: string };
  resample?: { allowed: boolean };
  variations: { variation: string; label: string }[];
  prefix?: Step[];
  prefixWhy?: string;
  /** The ask you owe this person that the rehearsal answers (issue 270). */
  ask?: Answering;
  /** What the guidance you accepted says of the last draft, or of the ask before one
   * (issue 337). */
  guidance?: Guidance;
  /** What your records hold that helps here. */
  facts?: Fact[];
  /** The words of the decision that the rehearsal practises. */
  decision?: string;
};
type Answering = { item: string; what: string; sentence: string; source: string; at: string };
type Simulation = Base & {
  canRehearse: boolean;
  id: string;
  job: string;
  seed: number;
  seeds?: number[];
  choice: string;
  about?: string;
  text: string;
  person: string;
  paths?: Paths;
  participants?: Record<string, string>;
  steps?: Step[];
  failed: number;
  asked: number;
  partial: boolean;
  withheld?: string;
};
/** A first draft: a suggestion for the draft box, never a forecast. */
type First = { draft?: string | null; assumed: string[]; why?: string; voice?: string; guidance?: Guidance };
type EvidenceLine = Source & { record: string; text?: string | null };
export type Answer = {
  question: string;
  as_of: string;
  answer: string;
  rows: {
    belief: string;
    situation: string;
    behaviour: string;
    origin: "records" | "stated";
    count: number;
    against: number;
    first: string;
    last: string;
    records: EvidenceLine[];
  }[];
  words: EvidenceLine[];
  /** Set when the question asks when they last wrote: the time of the message in `words`. */
  last?: string;
  guidance?: Guidance;
};
/** A card row in the app's words. The server's `line` says the same with UTC days, for a
 * reader with no screen. */
function summary(r: Answer["rows"][number]) {
  const said = r.situation.replace(/^when\s+/i, "") + (r.origin === "stated" ? ", " : ": ") + r.behaviour;
  if (r.origin === "stated" && !r.count && !r.against) return `You stated, on ${day(r.first)}: when ${said}.`;
  const counted = `${r.count} ${r.count === 1 ? "record" : "records"} for, ${r.against} against, from ${day(r.first)} to ${day(r.last)}.`;
  return `${r.origin === "stated" ? "You stated: when" : "When"} ${said}. ${counted}`;
}
/** How many messages show at once, the newest first. The rest open below them. */
const FIRST = 3;
function Evidence({ lines }: { lines: EvidenceLine[] }) {
  if (!lines.length) return null;
  const list = (some: EvidenceLine[]) => (
    <ul className="learn">
      {some.map((c) => (
        <li key={c.record}>
          {c.text && <q className="ev">{c.text}</q>}
          <span className="src">
            <Citation source={c} />
          </span>
        </li>
      ))}
    </ul>
  );
  const newest = [...lines].sort((a, b) => b.at.localeCompare(a.at));
  const more = lines.length - FIRST;
  return (
    <>
      {list(newest.slice(0, FIRST))}
      {more > 0 && (
        <details>
          <summary>{more} more {more === 1 ? "message" : "messages"}</summary>
          {list(newest.slice(FIRST))}
        </details>
      )}
    </>
  );
}

// A card entry can have several citations. A separate matching message is
// evidence in its own right, never a citation for the preceding entry.
export function PastEvidence({ answer, name = "They", again }: { answer: Answer; name?: string; again?: () => void }) {
  const found = answer.rows.length > 0 || answer.words.length > 0;
  return (
    <section className="past-evidence" aria-label="Past evidence">
      <div role="status">
        {answer.last ? `${name} last wrote on ${day(answer.last)}.`
          : found ? "From your records as of " + day(answer.as_of) + "." : answer.answer}
      </div>
      {answer.rows.map((r) => (
        <div key={r.belief}>
          <h3 className="ai-h">{r.origin === "stated" ? "Stated by you" : "Inferred from records"}</h3>
          <p>{summary(r)}</p>
          <Evidence lines={r.records} />
        </div>
      ))}
      {answer.words.length > 0 && (
        <div>
          <h3 className="ai-h">{answer.rows.length ? "Other messages" : "Past messages"}</h3>
          <Evidence lines={answer.words} />
        </div>
      )}
      <Advice guidance={answer.guidance} title="What your guides say" done={again} />
      <details>
        <summary>How was this found?</summary>
        <p>The card as of {day(answer.as_of)}: its active rows and the records behind them, read from your data folder. No model was asked.</p>
      </details>
    </section>
  );
}
function Timeline({ steps, run }: { steps: Step[]; run?: Simulation }) {
  return (
    <RunTimeline scene={run && !run.withheld ? through => <RunScene run={run} step={through} /> : undefined}>
      {steps.map((e, i) => (
        <li key={i} data-kind={"engine" in e ? "engine" : "simulated"}>
          <time>{date(e.at)}</time>
          <span className="glyph" aria-hidden="true">
            {i + 1}
          </span>
          {"engine" in e ? (
            <div className="gm" data-state-line="">
              <b>Simulated event · {sentence(pretty(e.engine))}</b>
              {e.who.length > 0 && " · " + (e.names ?? e.who.map(sentence)).join(", ")}
              {Object.entries(e.fields).map(([k, v]) => (
                <span key={k}>
                  {" "}
                  · {pretty(k)} = {String(v)}
                </span>
              ))}
            </div>
          ) : (
            <div>
              <b>{named(e.speaker, e.name)} · simulated</b>
              <p>{e.speech}</p>
              <span className="src" data-grounded="">
                Grounded in {pretty(e.trigger)} · {e.cites.length ? e.cites.map((c, n) => (
                  <span key={n}>{n > 0 && ", "}<Citation source={c} /></span>
                )) : "simulation rules only"}
              </span>
            </div>
          )}
        </li>
      ))}
    </RunTimeline>
  );
}
function Messages({ turns, reason, actions }: { turns: Turn[]; reason: string; actions?: (t: Turn) => React.ReactNode }) {
  return (
    <div className="chat">
      {turns.map((t) => {
        const p = t.reply.predictions;
        return (
          <div className="conversation-turn" key={t.n}>
            <div className="msg me">
              <div className="meta">
                <b>You</b> · draft {t.n} · {t.channel}
              </div>
              <p>{t.draft}</p>
            </div>
            {p?.shown && (
              <div className="msg">
                <div className="meta">
                  <b>
                    Simulated · sample {p.shown.sample} of {p.samples}
                  </b>
                </div>
                <p>{p.shown.says}</p>
                <div className="reply-basis" data-grounded="">
                  Based on the person’s card and your draft · {date(t.at)}
                  <br />
                  Meaning · {p.shown.means}
                </div>
              </div>
            )}
            {t.reply.why && t.reply.why !== reason && <p className="reply-basis">{fidelityReason(t.reply.why)}</p>}
            {t.timing.summary ? (
              <details className="reply-timing">
                <summary>{t.timing.summary}</summary>
                <p className="src">{t.timing.basis}</p>
              </details>
            ) : (
              <span className="src">{t.timing.basis}</span>
            )}
            {actions?.(t)}
          </div>
        );
      })}
    </div>
  );
}
function Spread({ p }: { p: Predictions }) {
  return (
    <div className="dist reply-spread">
      {p.spread.map((r) => (
        <ShareBar key={r.means} label={sentence(r.means)} share={percent(r.count / p.samples)} detail={r.count + " of " + p.samples + " samples"} />
      ))}
      <p className="src">
        Draw {p.draw + 1} · {p.samples} samples · {p.failed} failed
      </p>
    </div>
  );
}

function ConversationScene({ enabled, waiting, early, result }: {
  enabled: boolean; waiting: boolean; early: boolean; result?: Predictions;
}) {
  if (!enabled) return <StoryScene phase="practice" title="Private draft practice" />;
  if (waiting) return early
    ? <StoryScene phase="reply" title="One simulated reply" />
    : <StoryScene phase="outbound" title="Simulating…" />;
  if (!result) return <StoryScene phase="ready" title="Private rehearsal" />;
  return <StoryScene phase="spread" result={result}
    title={result.failed ? `${result.samples - result.failed} replies · ${result.failed} failed` : `${result.samples} simulated replies`} />;
}

function RunScene({ run, step }: { run: Simulation; step: number }) {
  const steps = run.steps?.slice(0, step) ?? [];
  if (run.withheld || (!run.canRehearse && !run.choice.startsWith("fieldsite/"))) return null;
  const events = steps.map(s => "engine" in s ? s.engine : "speech");
  if (run.canRehearse) {
    if (events.includes("people/replied") || events.includes("speech"))
      return <StoryScene phase="reply" title="Simulated reply" />;
    if (events.includes("people/message") || events.includes("people/question"))
      return <StoryScene phase="outbound" title="Simulated message" />;
    return <StoryScene phase="idle" title="No message in this step" />;
  }
  if (events.includes("fieldsite/received"))
    return <StoryScene field phase="arrived" title="Survey received" />;
  if (events.includes("fieldsite/started"))
    return <StoryScene field phase="outbound" title="Upload started" />;
  return <StoryScene field phase="idle" title="No upload yet" />;
}
/** Why there is no simulated reply, or no first draft, when no local model may give one. */
const NO_SETUP = "no model and prompt set are wired yet";
const NO_WRITER = "no model is set up to read your records";
/** The draft you confirmed for a situation, and where one for this choice would go (#232). */
type Sending = {
  goes: { recipient: string; about?: string } | null;
  /** The choice in the words Compare shows. */
  called?: string;
  draft: { choice: string; text: string; recipient: string; confirmed_at: string; deadline: string } | null;
  by_hand: boolean;
};
const send = <T,>(path: string, body: object) => request<T>("/rehearse/" + path, { method: "POST", body: JSON.stringify(body) });

/** Confirm the words in the draft box, for your own agent to send. The app sends nothing. */
function ForYourAgent({ sending, choice, draft, busy, error, confirm, withdraw }: {
  sending: Sending; choice: string; draft: string; busy: boolean; error: string; confirm: () => void; withdraw: () => void;
}) {
  const { goes, draft: confirmed, by_hand } = sending;
  const same = confirmed?.choice === choice && confirmed.text === draft;
  return (
    <section className="ask" aria-label="Send with your agent">
      <div className="hr" />
      <h3 className="ai-h">Send with your agent</h3>
      {confirmed && (
        <>
          <p role="status">
            <b>Confirmed</b> for {confirmed.recipient}, {date(confirmed.confirmed_at)}.{" "}
            {by_hand ? "Copy it and send it yourself." : "Your agent can send these words once you tell it to."}
          </p>
          {!same && <p className="confirmed-words"><q>{confirmed.text}</q></p>}
          <p className="src">
            {same ? "Editing these words withdraws them. " : "Confirming another draft replaces these words. "}
            They lapse {date(confirmed.deadline)}.
          </p>
        </>
      )}
      {!same && goes && (
        <p>
          Confirm the exact words in the box for {goes.recipient}, as a reply in {goes.about ? <>“{goes.about}”</> : "the same thread"}.{" "}
          {by_hand
            ? "This folder is limited to a local model, so your agent gets only a link. Copy the draft and send it yourself."
            : "Your agent can then send them once you tell it to. Rehearsal sends nothing."}
        </p>
      )}
      {error && <p role="alert">{sentence(error)}.</p>}
      <div className="actions">
        {!same && goes && <button type="button" className="btn" disabled={busy || !draft.trim()} onClick={confirm}>Confirm draft</button>}
        {confirmed && <button type="button" className="btn" disabled={busy} onClick={withdraw}>Withdraw</button>}
      </div>
    </section>
  );
}
/** The query of these values, less the ones that are missing. */
function search(values: Record<string, string | null>) {
  const given = Object.entries(values).filter((v): v is [string, string] => !!v[1]);
  return given.length ? "?" + new URLSearchParams(given) : "";
}
function go(result?: Rehearsal) {
  if (result) navigate(rehearsal(result.person, result.rehearsal));
}

type EarlyReply = { reply: NonNullable<Predictions["shown"]>; samples: number };

// Only complete, checked replies arrive on this private response. The ordinary
// gated view supplies the saved conversation and the completed distribution.
async function liveTurn(id: string, draft: string, channel: string, signal: AbortSignal, show: (p: EarlyReply) => void) {
  const response = await fetch("/rehearse/" + key(id) + "/live", {
    method: "POST", signal, cache: "no-store", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ draft, channel }),
  });
  if (!response.ok || !response.body) {
    const error = await response.json().catch(() => null);
    throw new Error(error?.error || "Could not start the turn.");
  }
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let buffer = "";
  for (;;) {
    const chunk = await reader.read();
    if (chunk.done) throw new Error("The reply was interrupted. Check the saved conversation before retrying.");
    buffer += chunk.value;
    const lines = buffer.split("\n");
    buffer = lines.pop()!;
    for (const line of lines) {
      const part = JSON.parse(line);
      if (part.error) throw new Error(part.error);
      if (part.done) return;
      if (part.reply && !signal.aborted && !document.hidden) show(part);
    }
  }
}

export function LiveRehearse({ person }: { person: string }) {
  const query = new URLSearchParams(window.location.search);
  const [id, remember] = useState(query.get("id")),
    sit = query.get("situation"),
    choice = query.get("choice"),
    // Opened from an ask you owe on Today: the rehearsal answers it. A saved one keeps it.
    asked = query.get("ask");
  const { vs, data: v, busy: posting, post, notice, refresh } = useRemote<Chat>(
    "/view/rehearse/" + key(person) + (id ? "/" + key(id) : search({ ask: asked, situation: sit, choice })), true);
  // Kept while the view is read again, so the title and the buttons stay. Until the first
  // read lands they name no one.
  const known = useRef<string>(undefined);
  if (v) known.current = named(v.person, v.name);
  const name = known.current;
  // Issue #269: practice says once what it lacks. With no model that may read your records
  // it is timing practice only, and the one next step is setting one up in Sources.
  const local = useRemote<LocalModelState>("/local-model");
  const drafts = local.data?.state === "on" && local.data.allow_records;
  const [pending, waitFor] = useState<{ draft: string; channel: string; before: number }>();
  const [early, preview] = useState<EarlyReply>();
  const [failure, fail] = useState<{ message: string; saved?: string; draft: string }>();
  const active = useRef<AbortController | null>(null);
  const busy = posting || !!pending;
  useEffect(() => () => active.current?.abort(), []);
  useEffect(() => {
    if (v?.mode !== "simulated") preview(undefined);
  }, [v?.mode]);
  const [draft, edit] = useState(""),
    [channel, via] = useState("message");
  const [ask, tab] = useState(false),
    [answer, show] = useState<Answer>();
  const [question, setQuestion] = useState("");
  const [copied, copy] = useState("");
  const [first, setFirst] = useState<First>();
  const askAbout = async () => show(await post<Answer>("/rehearse/ask", { person, question }, false));
  const askedFirst = useRef(false);
  // Undefined until the server says; null when it could not.
  const [sending, setSending] = useState<Sending | null>();
  const [settling, settle] = useState<"confirm" | "withdraw">();
  const [sendError, setSendError] = useState("");
  const editor = useRef<HTMLTextAreaElement>(null);
  const thread = useRef<HTMLDivElement>(null);
  // What is confirmed for this decision, read again when the decision moves on.
  const about = v?.situation ?? sit, chosen = v?.choice ?? choice;
  // The choice by the name Compare gives it. With no decision behind it, the pack's own.
  const reading = !!about && sending === undefined;
  const practised = !chosen ? "Private rehearsal" : sending?.called ?? (reading ? "" : pretty(chosen).replace(/^person /, ""));
  async function readSending() {
    if (about && chosen) setSending(await send<Sending>("goes", { situation: about, choice: chosen }).catch(() => null));
  }
  useEffect(() => {
    if (v) void readSending();
  }, [!!v, about, chosen, v?.take?.open, v?.forecasts?.state]);
  async function settled(path: "confirm" | "withdraw", body: object) {
    settle(path);
    setSendError("");
    try {
      await send(path, body);
    } catch (e) {
      setSendError(e instanceof Error ? e.message.replace(/\.$/, "") : "Could not reach Rehearsal");
    }
    await readSending();
    settle(undefined);
  }
  const confirmed = sending?.draft;
  const withdraw = () => settled("withdraw", { situation: about });
  /** New words for the draft box. Changing the words you confirmed withdraws them. */
  function write(text: string) {
    if (confirmed && draft === confirmed.text && text !== draft) void withdraw();
    edit(text);
    copy("");
    setSendError("");
  }
  // Opened from a situation's choice before any turn: put the words you confirmed in the
  // empty draft box, or ask once for a first draft. Words already typed are kept. Nothing
  // is sent.
  useEffect(() => {
    if (askedFirst.current || id || !sit || !choice || !v || sending === undefined) return;
    askedFirst.current = true;
    if (sending?.draft?.choice === choice) {
      const { text } = sending.draft;
      edit((typed) => typed || text);
      return;
    }
    void post<First>("/rehearse/draft", { situation: sit, choice, channel }, false).then((result) => {
      if (!result) return;
      setFirst(result);
      if (result.draft) edit((text) => text || result.draft!);
    });
  }, [v, id, sit, choice, sending]);
  useEffect(() => {
    if (thread.current) thread.current.scrollTop = thread.current.scrollHeight;
    if (pending) editor.current?.form?.scrollIntoView({ block: "nearest" });
  }, [pending, early, v?.turns.length, ask]);
  const focusNext = useRef<number | null>(id ? 0 : null);
  useEffect(() => {
    if (v && focusNext.current !== null && v.turns.length >= focusNext.current && !busy && editor.current) {
      focusNext.current = null;
      editor.current.focus();
      const end = editor.current.value.length;
      editor.current.setSelectionRange(end, end);
    }
  }, [v, busy]);
  async function practise() {
    if (busy || active.current || !draft.trim() || !v) return;
    const controller = new AbortController();
    active.current = controller;
    fail(undefined);
    waitFor({ draft, channel, before: v.turns.length });
    edit("");
    copy("");
    let saved = id;
    let completed = false;
    try {
      const start = { person, channel, situation: sit, choice, ask: asked };
      if (v.mode === "simulated") {
        if (!saved) {
          const made = await post<Rehearsal>("/rehearse", start, false);
          if (!made || controller.signal.aborted) return;
          saved = made.rehearsal;
        }
        await liveTurn(saved, draft, channel, controller.signal, preview);
      } else {
        const result = await post<Rehearsal>(id ? base + "/turn" : "/rehearse",
          id ? { draft, channel } : { ...start, draft }, false);
        if (!result) return;
        saved = result.rehearsal;
      }
      if (controller.signal.aborted) return;
      completed = true;
      focusNext.current = v.turns.length + 1;
      if (id) refresh(true);
      else {
        // Give the first turn a durable URL without remounting the editor.
        // It may already contain the user's next message.
        window.history.replaceState(null, "", rehearsal(person, saved));
        remember(saved);
      }
    } catch (e) {
      if (!controller.signal.aborted) {
        fail({ message: e instanceof Error ? e.message : "Could not finish the turn.", saved: saved ?? undefined, draft });
        if (id) refresh(true);
      }
    } finally {
      active.current = null;
      if (!completed) edit(current => current || draft);
      preview(undefined);
      waitFor(undefined);
    }
  }
  function revise(text: string, channel: string) {
    write(text);
    via(channel);
    editor.current?.focus();
  }
  const situation = v?.situation ?? sit;
  // The server's reason comes first: a model wired for replies gives its own (such as more
  // history needed), and only with none wired, and no model that may write a draft, is
  // practice about timing alone.
  const timingOnly = v?.mode === "practice" && v.why === NO_SETUP && !drafts;
  const turns = v?.turns.slice(0, pending?.before) ?? [];
  const last = turns.at(-1),
    p = last?.reply.predictions;
  const base = "/rehearse/" + key(id ?? "");
  // Of the last draft you practised, or of the suggested one before that. With neither,
  // what fits the ask or the decision itself.
  const advice = last ? v?.guidance : first?.guidance ?? v?.guidance;
  const plan = v?.plan;
  const canSample = v?.mode === "simulated" && v.resample?.allowed;
  const canTake = v?.take?.open && last;
  const take = async () => {
    if (v?.choice && v.situation) await post("/situations/" + key(v.situation) + "/take", { choice: v.choice });
  };
  /** Put what is on this page in Claude's message box. You read it there before you send it. */
  function askClaude() {
    const words = draft.trim() || last?.draft;
    fillAgent([
      `Help me ${v!.ask ? "answer" : "write to"} ${name}.`,
      v!.ask ? `They wrote: “${v!.ask.sentence}”` : v!.decision && `My decision: “${v!.decision}”`,
      practised && chosen && `What I want to do: ${sentence(practised)}.`,
      ...(v!.facts ?? []).map((f) => "- " + factWords(f, name!)),
      words && `My draft: “${words}”`,
      `${words ? "Say what you would change and why, and write it out." : "Write a short draft."} Use my guides where they fit, and name the chapter.`,
    ].filter(Boolean).join("\n"));
  }
  const actions = (
    <>
      {situation && <Link href={"/s/" + key(situation)}>Compare choices</Link>}
      {name && (
        <span className="seg" role="group" aria-label="Mode">
          <button aria-pressed={!ask} onClick={() => tab(false)}>
            Talk to {name}
          </button>
          <button disabled={busy} aria-pressed={ask} onClick={() => tab(true)}>
            Ask about {name}
          </button>
        </span>
      )}
      {!ask && (
        <button
          className="btn"
          disabled={!draft && !last}
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(draft || last!.draft);
              copy("Copied");
            } catch {
              copy("Copy unavailable");
            }
          }}
        >
          Copy my draft
        </button>
      )}
      {copied && (
        <span role="status" className="src">
          {copied}
        </span>
      )}
    </>
  );
  return (
    <Screen
      vs={vs}
      title={name ? "Rehearse · " + name : "Rehearse"}
      actions={actions}
      notice={notice}
      summary={
        v && (
          <>
            {ask ? (
              "Look up past records and their sources."
            ) : v.mode === "simulated" ? (
              "Simulated replies · Checked against past messages."
            ) : timingOnly ? (
              <>
                Timing practice only: replies and suggested drafts need a model on this machine. <Link href={SET_UP}>Set up a local model</Link>.
              </>
            ) : v.why === NO_SETUP ? (
              <>
                Draft practice · Simulated replies also need the check against past messages. <Link href={SET_UP}>Change the local model</Link>.
              </>
            ) : (
              "Draft practice · " + fidelityReason(v.why) + "."
            )}{" "}
            Nothing is sent.
          </>
        )
      }
    >
      {v && (
        <div className={ask ? "stack" : "cols cols-w"}>
          <Section
            id="rehearse.chat"
            title={ask ? "Ask about " + name : v.mode === "simulated" ? "Conversation" : timingOnly ? "Timing practice" : "Draft practice"}
            note={ask ? undefined : sentence(practised)}
          >
            {ask ? (
              <>
                <form
                  className="interview record-question"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    show(undefined);
                    await askAbout();
                  }}
                >
                  <label>
                    Question about past records
                    <input
                      name="question"
                      required
                      readOnly={busy}
                      placeholder="What came up the last time a date slipped?"
                      value={question}
                      onChange={(e) => {
                        setQuestion(e.target.value);
                        show(undefined);
                      }}
                    />
                  </label>
                  <div className="actions">
                    <button className="btn btn-p" disabled={busy || !question.trim()}>
                      Ask
                    </button>
                    <button
                      type="button"
                      className="btn"
                      onClick={() => {
                        tab(false);
                        requestAnimationFrame(() => editor.current?.focus());
                      }}
                    >
                      Back to draft
                    </button>
                  </div>
                </form>
                {answer && <PastEvidence answer={answer} name={name} again={() => void askAbout()} />}
              </>
            ) : (
              <>
                <ConversationScene key={pending ? "live" : last?.n ?? 0} enabled={v.mode === "simulated"}
                  waiting={!!pending} early={!!early} result={p}/>
                <div ref={thread} className="chat-window">
                  {v.ask && (
                    <figure className="msg answering">
                      <figcaption className="meta">
                        <b>Answering {name}</b> · {v.ask.source} · {day(v.ask.at)}
                      </figcaption>
                      <blockquote>{v.ask.sentence}</blockquote>
                    </figure>
                  )}
                  {!v.ask && v.decision && (
                    <figure className="msg answering">
                      <figcaption className="meta"><b>Your decision</b></figcaption>
                      <blockquote>{v.decision}</blockquote>
                    </figure>
                  )}
                  {v.prefixWhy && <p>{v.prefixWhy}</p>}
                  {v.prefix && <Timeline steps={v.prefix} />}
                  <Messages
                    turns={turns}
                    reason={v.why}
                    actions={(t) => (
                      <div className="actions">
                        <button className="btn btn-s" disabled={busy} onClick={() => revise(t.draft, t.channel)}>
                          Edit draft
                        </button>
                        <button
                          className="btn btn-s"
                          disabled={busy}
                          onClick={async () => go(await post<Rehearsal>(base + "/fork", { from: t.n }, false))}
                        >
                          Fork here
                        </button>
                        <Link href={"/s/" + key(id!) + "/runs/" + t.n}>Open in Runs</Link>
                      </div>
                    )}
                  />
                  {pending && (
                    <div className="conversation-turn live-turn" aria-live="polite">
                      <div className="msg me">
                        <div className="meta"><b>You</b> · {pending.channel} · unsent</div>
                        <p>{pending.draft}</p>
                      </div>
                      {early && v.mode === "simulated" && (
                        <div className="msg">
                          <div className="meta"><b>Simulated · sample {early.reply.sample} of {early.samples}</b></div>
                          <p>{early.reply.says}</p>
                          <div className="reply-basis">Based on the person’s card and this conversation</div>
                        </div>
                      )}
                      <span className="src" role="status">
                        {v.mode === "practice" ? "Checking your draft…" : early ? "Checking the remaining samples…" : "Simulating a possible reply…"}
                      </span>
                    </div>
                  )}
                </div>
                {failure && <p className="caveat" role="alert">{failure.message}{" "}
                  {draft !== failure.draft && <q>{failure.draft}</q>}{" "}
                  {failure.saved && <Link href={rehearsal(person, failure.saved)}>Open saved conversation</Link>}
                </p>}
                {answer && (answer.rows.length > 0 || answer.words.length > 0) && (
                  <details className="draft-reference">
                    <summary>Past evidence · {answer.question}</summary>
                    <PastEvidence answer={answer} name={name} />
                  </details>
                )}
                <form
                  className="composer"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void practise();
                  }}
                >
                  <label>
                    <span className="sr-only">Your draft</span>
                    <textarea
                      ref={editor}
                      rows={3}
                      required
                      readOnly={settling === "confirm" || (posting && !!pending)}
                      placeholder={pending ? "Type your next message while this turn finishes…" : last ? "Write your next message…" : timingOnly ? "Write what you would send to see when they usually reply…" : "What would you like to say?"}
                      value={draft}
                      onKeyDown={(e) => {
                        if (channel === "message" && e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                          e.preventDefault();
                          if (!busy && !e.repeat) e.currentTarget.form?.requestSubmit();
                        }
                      }}
                      onChange={(e) => write(e.target.value)}
                    />
                  </label>
                  <select disabled={busy} aria-label="Channel" value={channel} onChange={(e) => via(e.target.value)}>
                    <option value="message">Message</option>
                    <option value="email">Email</option>
                  </select>
                  {channel === "message" && <small className="src">Enter to practise · Shift+Enter for a new line</small>}
                  {agentServed() && (
                    <button type="button" className="btn" onClick={askClaude}>
                      Ask Claude
                    </button>
                  )}
                  <button disabled={busy || !draft.trim()} className="btn btn-p">
                    Practise draft
                  </button>
                </form>
                {sending && chosen && (sending.goes || sending.draft) && (
                  <ForYourAgent sending={sending} choice={chosen} draft={draft} busy={busy || !!settling} error={sendError}
                    confirm={() => void settled("confirm", { situation: about, choice: chosen, text: draft })}
                    withdraw={() => void withdraw()} />
                )}
                {last && v.take && (
                  <div className="ask">
                    <div className="hr" />
                    <h3 className="ai-h">If-then plan</h3>
                    {/* What it rests on is the line under the draft above. */}
                    {plan && <p>{plan.text}</p>}
                    <p>
                      Rehearsing commits no forecast.{" "}
                      {v.forecasts?.state === "committed" ? "Choice taken." : v.forecasts?.reason || "Taking the choice commits its forecasts."}
                    </p>
                    {canTake && (
                      <button disabled={busy} className="btn btn-p" onClick={take}>
                        I’m taking this
                      </button>
                    )}
                    {v.forecasts?.state === "committed" && (
                      <div className="actions">
                        {plan && !v.planned && (
                          <button
                            className="btn"
                            disabled={busy}
                            onClick={() =>
                              post("/situations/" + key(v.situation!) + "/plan", { cue: plan.cue, ask: plan.ask, expires: plan.expires })
                            }
                          >
                            Accept plan
                          </button>
                        )}
                        {v.planned && <span>Plan saved</span>}
                        <Link href="/ledger">Open Ledger</Link>
                      </div>
                    )}
                  </div>
                )}
              </>
            )}
          </Section>
          {!ask && (
            <aside className="stack">
              {!pending && (p || canSample) && (
                <Section id="rehearse.replies" title="Possible replies">
                  {p ? <Spread p={p} /> : <p>Run a fresh sample for this draft with the current setup.</p>}
                  {canSample && (
                    <button className="btn btn-s" disabled={busy} onClick={() => post(base + "/resample")}>
                      Re-run 20 samples
                    </button>
                  )}
                </Section>
              )}
              {!!v.facts?.length && (
                <Section id="rehearse.facts" title="Worth knowing" note="From your records">
                  <Facts facts={v.facts} person={person} name={name!} />
                </Section>
              )}
              <Section
                id="rehearse.notes"
                title={last || first?.draft || !advice ? "Notes on your wording" : "Before you write"}
                empty={
                  pending ? "Wording notes will appear when this turn finishes." : advice
                    ? undefined
                    : last
                    ? !last.notes.length
                      ? "No wording changes suggested."
                      : undefined
                    : first?.assumed.length || first?.voice
                      ? undefined
                      : first?.why && first.why !== NO_WRITER
                        ? "No suggested draft: " + first.why + "."
                        : "Practise a draft to get wording notes."
                }
              >
                {last ? (
                  last.notes.length > 0 && <ul className="learn">
                    {last.notes.map((n, i) => (
                      <li key={i}>
                        {n.words && <q className="ev">{n.words}</q>} {n.note}
                      </li>
                    ))}
                  </ul>
                ) : (
                  <>
                    {first?.voice && <p>{first.voice}</p>}
                    {!!first?.assumed.length && (
                      <>
                        <p>The suggested draft assumes:</p>
                        <ul className="learn">
                          {first.assumed.map((a, i) => (
                            <li key={i}>{a}</li>
                          ))}
                        </ul>
                      </>
                    )}
                  </>
                )}
                <Advice guidance={advice} situation={situation} done={() => refresh()}
                  title={last ? "Check your draft against your guides" : first?.guidance ? "Guidance this draft follows" : "What your guides suggest here"} />
              </Section>
              <Section id="rehearse.variations" title="Try a variation" empty={pending ? "You can type your follow-up now." : !last ? "Practise a draft to try other wording." : undefined}>
                <div className="chips">
                  {v.variations.map((x) => (
                    <button
                      className="chip"
                      key={x.variation}
                      disabled={busy}
                      onClick={async () => {
                        const variation = await post<{ draft: string; channel: string }>(base + "/vary", { variation: x.variation }, false);
                        if (variation) revise(variation.draft, variation.channel);
                      }}
                    >
                      {x.variation === "email" ? "Try as email" : x.label}
                    </button>
                  ))}
                </div>
              </Section>
            </aside>
          )}
        </div>
      )}
    </Screen>
  );
}

export function LiveRuns({ id, seed }: { id: string; seed: string }) {
  const job = new URLSearchParams(window.location.search).get("job");
  const {
    vs,
    data: v,
    busy,
    post,
    notice,
  } = useRemote<Chat | Simulation>("/view/runs/" + key(id) + "/" + key(seed) + (job ? "?job=" + key(job) : ""), true);
  const [chosen, choose] = useState<number>();
  const run = v && "seed" in v ? v : undefined;
  const chat = v && "turns" in v ? v : undefined;
  const count = chat?.turns.length ?? run?.steps?.length ?? 0;
  const step = Math.min(chosen ?? count, count);
  const seeds = run?.seeds ?? [],
    index = seeds.indexOf(Number(seed));
  const p = chat?.turns[step - 1]?.reply.predictions;
  const actions = v && (
    <>
      {[index - 1, index + 1].map(
        (n, i) =>
          seeds[n] !== undefined && (
            <Link className="btn" key={n} href={"/s/" + key(id) + "/runs/" + seeds[n] + "?job=" + key(run!.job)}>
              {i ? "Next run" : "Previous run"}
            </Link>
          ),
      )}
      {run && (
        <Link className="btn" href={"/s/" + key(id)}>
          Compare choices
        </Link>
      )}
      {chat && (
        <Link className="btn" href={rehearsal(chat.person, id)}>
          Back to rehearsal
        </Link>
      )}
    </>
  );
  return (
    <Screen
      vs={vs}
      title="Runs"
      notice={notice}
      actions={actions}
      summary={run ? run.text : chat && (chat.mode === "practice" ? "Draft practice" : "Saved rehearsal") + " · " + fidelityReason(chat.why)}
    >
      {v && (
        <div className="cols cols-l">
          <Section id="runs.tree" title={chat ? "Through turn " + step : "Where the runs went"} note={run?.partial ? "Partial" : undefined}>
            {run && (
              <>
                <p>
                  <b>{sentence(run.about || pretty(run.choice))}</b>
                  <br />
                  {run.asked} runs · {run.failed} failed
                </p>
                {run.withheld ? (
                  <p>{run.withheld}</p>
                ) : (
                  <div className="dist">
                    {run.paths?.groups.map((g, i) => (
                      <ShareBar
                        key={i}
                        label={sentence(g.steps.map(pretty).join(" → ") || "No change")}
                        share={percent(g.share)}
                        detail={g.runs + " runs · " + percent(g.lead) + "% reached the lead outcome"}
                      />
                    ))}
                  </div>
                )}
                {run.paths?.why && <p className="reply-basis">{pathSummary(run.paths.why, run.participants)}</p>}
              </>
            )}
            {chat && (p ? <Spread p={p} /> : <p>No simulated reply for this turn.</p>)}
          </Section>
          <Section
            id="runs.run"
            title={run ? (index >= 0 ? "Run " + (index + 1) + " of " + seeds.length : "Run") : "Saved rehearsal"}
            note={run ? "Seed " + seed : chat && named(chat.person, chat.name)}
          >
            {chat && (
              <>
                <Timeline steps={chat.prefix ?? []} />
                <Messages turns={chat.turns.slice(0, step)} reason={chat.why} />
              </>
            )}
            {run && (run.steps?.length
              ? <Timeline key={run.seed + "/" + step} run={run} steps={run.steps.slice(0, step)} />
              : <p>{run.withheld ?? "Nothing changed in this run."}</p>)}
            {(chat || run?.canRehearse) && <div className="fork-controls">
              <p role="status">
                {count ? (
                  <>
                    Keep {step} of {count} {count === 1 ? "step" : "steps"} in a new rehearsal. Only permitted replies carry over.
                  </>
                ) : (
                  "Start with an empty draft."
                )}
              </p>
              <div className="actions">
                {count > 0 && (
                  <select aria-label="Through step" value={step} onChange={(e) => choose(Number(e.target.value))}>
                    {Array.from({ length: count }, (_, i) => (
                      <option key={i} value={i + 1}>
                        Through step {i + 1}
                      </option>
                    ))}
                  </select>
                )}
                <button
                  className="btn btn-p"
                  disabled={busy}
                  onClick={async () => go(await post<Rehearsal>("/runs/" + key(id) + "/" + key(seed) + "/fork", { step, job: run?.job }, false))}
                >
                  {count ? "Fork from a step" : "Start a rehearsal"}
                </button>
              </div>
            </div>}
          </Section>
        </div>
      )}
    </Screen>
  );
}
