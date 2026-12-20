import { useEffect, useId, useRef, useState } from "react";
import { onEvent, served } from "../data/source";
import { request, useRemote } from "../screens/decision/shared";
import "../styles/agent.css";

// The Claude panel: one Claude Code session on this computer, which Rehearsal's server
// runs headless and this panel is the chat window of. Your words go to the server with
// the screen you have open, never into a link. A step that needs your permission waits
// here for your answer.

type Item = { id: number; who: "you" | "claude" | "tool" | "note" | "error"; text: string; state?: string | null };
export type AgentView = {
  state: "off" | "working" | "idle" | "stopped" | "failed" | "missing";
  reason?: string | null;
  session?: string | null;
  resume?: string | null;
  items: Item[];
  approvals: { id: number; tool: string; preview: string }[];
  /** Questions a tool asks you through Claude, such as whether Rehearsal may read a source. */
  questions: { id: number; from: string; text: string }[];
};

const STATE: Record<AgentView["state"], string> = {
  off: "Not started",
  working: "Working",
  idle: "Ready",
  stopped: "Paused · your next message continues",
  failed: "Stopped with an error",
  missing: "Claude Code not found",
};

const KEY = "rehearsal-agent";
const listeners = new Set<(open: boolean) => void>();
let opened = (() => {
  try {
    return sessionStorage.getItem(KEY) === "open";
  } catch {
    return false;
  }
})();

function setOpen(next: boolean) {
  opened = next;
  try {
    sessionStorage.setItem(KEY, next ? "open" : "closed");
  } catch {
    // Storage refused: the panel still opens, for this page only.
  }
  listeners.forEach((l) => l(next));
}

export function useAgentOpen(): boolean {
  const [open, set] = useState(opened);
  useEffect(() => {
    listeners.add(set);
    set(opened);
    return () => {
      listeners.delete(set);
    };
  }, []);
  return open;
}

/** Whether this server runs a Claude session for the page. */
export function agentServed(): boolean {
  return served("agent");
}

/** Send `text` to the session, from the screen you have open, and show the panel. */
export async function askAgent(text: string): Promise<void> {
  setOpen(true);
  await request("/agent/say", { method: "POST", body: JSON.stringify({ text, page: window.location.pathname }) });
}

/** The panel's switch, under the screens in the sidebar. */
export function AgentKey() {
  const open = useAgentOpen();
  return (
    <button type="button" className="tab agent-key" aria-expanded={open} aria-controls="agent" onClick={() => setOpen(!open)}>
      <svg className="nav-symbol" viewBox="0 0 24 24" aria-hidden="true" width="17" height="17">
        <path d="M4 4h16v12H11l-5 4v-4H4zM8 9h8M8 12h5" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinejoin="round" strokeLinecap="round" />
      </svg>
      Claude
    </button>
  );
}

export function AgentPanel() {
  return useAgentOpen() ? <Panel /> : null;
}

function Line({ item }: { item: Item }) {
  if (item.who === "tool") {
    return (
      <p className="agent-tool" data-state={item.state ?? undefined}>
        <span className="agent-tag">Tool</span> {item.text}
        {item.state && <span className="agent-tag"> · {item.state}</span>}
      </p>
    );
  }
  const label = { you: "You", claude: "Claude", note: "Note", error: "Error" }[item.who];
  return (
    <div className={`agent-${item.who}`} data-who={item.who}>
      <span className="sr-only">{label}: </span>
      {item.text}
    </div>
  );
}

const busyWhile = (v: AgentView) => v.state === "working" || v.approvals.length > 0 || v.questions.length > 0;

function Panel() {
  const { data, refresh, post, busy, notice } = useRemote<AgentView>("/view/agent", true, busyWhile);
  const [text, setText] = useState("");
  const log = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const field = useId();
  useEffect(() => onEvent("agent", () => refresh()), [refresh]);
  useEffect(() => input.current?.focus(), []);
  const size =
    (data?.items.length ?? 0) + (data?.approvals.length ?? 0) + (data?.questions.length ?? 0) + (data?.items.at(-1)?.text.length ?? 0);
  useEffect(() => {
    const el = log.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [size]);
  const missing = data?.state === "missing";
  async function send() {
    const words = text.trim();
    if (!words) return;
    const sent = await post("/agent/say", { text: words, page: window.location.pathname });
    if (sent) setText("");
  }
  return (
    <aside id="agent" className="agent" aria-label="Claude">
      <div className="agent-head">
        <p>
          <b>Claude</b>{" "}
          <span className="agent-state" role="status">
            {data ? STATE[data.state] : "Loading"}
          </span>
        </p>
        <div className="agent-actions">
          {data?.state === "working" && (
            <button type="button" className="btn btn-s" onClick={() => post("/agent/stop")}>
              Stop
            </button>
          )}
          <button type="button" className="btn btn-s" onClick={() => setOpen(false)}>
            Close
          </button>
        </div>
      </div>
      <div className="agent-log" ref={log} role="log" aria-label="Conversation with Claude">
        {data && data.items.length === 0 && !missing && (
          <p className="agent-empty">
            Ask about your decisions, people or sources, or ask Claude to set Rehearsal up. It is one Claude Code session on this
            computer, with your sign-in and Rehearsal&rsquo;s tools, and it sees which screen you have open.
          </p>
        )}
        {data?.items.map((i) => <Line key={i.id} item={i} />)}
        {data?.approvals.map((a) => (
          <div key={a.id} className="agent-approval" role="group" aria-label={`Permission for ${a.tool}`} data-approval={a.id}>
            <p>
              Claude asks to use <b>{a.tool}</b>
            </p>
            {a.preview && <code>{a.preview}</code>}
            <div className="agent-actions">
              <button type="button" className="btn btn-p btn-s" onClick={() => post(`/agent/approvals/${a.id}`, { allow: true })}>
                Allow
              </button>
              <button type="button" className="btn btn-s" onClick={() => post(`/agent/approvals/${a.id}`, { allow: false })}>
                Decline
              </button>
            </div>
          </div>
        ))}
        {data?.questions.map((q) => (
          <div key={q.id} className="agent-approval" role="group" aria-label={`Question from ${q.from}`} data-question={q.id}>
            <p>
              Question from <b>{q.from === "rehearsal" ? "Rehearsal" : q.from}</b>
            </p>
            <p className="agent-question">{q.text}</p>
            <div className="agent-actions">
              <button type="button" className="btn btn-p btn-s" onClick={() => post(`/agent/questions/${q.id}`, { yes: true })}>
                Yes
              </button>
              <button type="button" className="btn btn-s" onClick={() => post(`/agent/questions/${q.id}`, { yes: false })}>
                No
              </button>
            </div>
          </div>
        ))}
        {missing && (
          <p role="alert" className="caveat">
            {data.reason}
          </p>
        )}
      </div>
      {notice}
      <form
        className="agent-say"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <label htmlFor={field} className="sr-only">
          Message to Claude
        </label>
        <textarea
          id={field}
          ref={input}
          rows={3}
          value={text}
          placeholder="Ask Claude"
          disabled={missing}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            }
          }}
        />
        <button type="submit" className="btn btn-p" disabled={busy || missing || !text.trim()}>
          Send
        </button>
      </form>
      <details className="agent-more">
        <summary>About this session</summary>
        <p>
          Claude Code runs on this computer with your sign-in, settings and connectors, and with Rehearsal&rsquo;s own tools. A step
          that needs your permission, and any yes a tool asks you, waits here for your answer. Claude is told never to send a message, post or move money.
        </p>
        {data?.resume && (
          <p>
            To continue in a terminal, stop it here first, then run <code className="agent-resume">{data.resume}</code>
          </p>
        )}
        <button type="button" className="btn btn-s" disabled={!data?.session} onClick={() => post("/agent/new")}>
          New conversation
        </button>
      </details>
    </aside>
  );
}
