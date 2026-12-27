import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { isLive, onEvent, served } from "../data/source";
import { Said } from "../parts/Said";
import { request, useRemote } from "../screens/decision/shared";
import "../styles/agent.css";

// The Claude panel: one Claude Code session on this computer, which Rehearsal's server
// runs headless and this panel is the chat window of. Your words go to the server with
// the screen you have open, never into a link. A step that needs your permission waits
// here for your answer.

export type Item = { id: number; who: "you" | "claude" | "tool" | "note" | "error"; text: string; state?: string | null };
export type AgentView = {
  state: "off" | "working" | "idle" | "stopped" | "failed" | "missing";
  reason?: string | null;
  session?: string | null;
  resume?: string | null;
  items: Item[];
  /**
   * With `questions`, Claude asks you them (AskUserQuestion) and the card takes your answers.
   * With `until_reply_ends`, a second yes covers that tool of that source until the reply ends.
   */
  approvals: { id: number; tool: string; preview: string; questions?: Asked[]; until_reply_ends?: { tool: string; source: string } }[];
  /** Questions a tool asks you through Claude, such as whether Rehearsal may read a source. */
  questions: { id: number; from: string; text: string }[];
  /** Claude Code's connectors that say what people do, and the common ones it lacks. */
  sources: Source[];
  /** Your message waits while the server asks Claude Code about its connectors. */
  connecting: boolean;
  /** The claude.ai account Claude Code uses: connectors added on another one do not reach it. */
  account?: Account | null;
  /** Claude Code names one account but is signed in to another, so `account` is not known. */
  unclear?: Unclear | null;
  /** Nobody is signed in to the account in use, so Claude can read nothing. */
  signed_out?: boolean;
  /** The panel uses the other account, not the one Claude Code uses in your terminal. */
  using_other?: boolean;
  /** The account not in use, if it is signed in. */
  other_account?: Account | null;
  /** A sign-in waits for you in the browser; `command` does the same in a terminal. */
  signing_in?: { command: string } | null;
  sign_in_note?: string | null;
};

type Account = { email: string; organization: string; plan: string };
type Unclear = { named: string; plan: string };
type Post = (path: string, body?: unknown) => unknown;

type Asked = { question: string; header: string; multiSelect: boolean; options: { label: string; description: string }[] };

/** Claude's own questions: pick its choices, write your own words, or both where several fit. */
function AskCard({ id, list, post }: { id: number; list: Asked[]; post: (path: string, body?: unknown) => unknown }) {
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  const [own, setOwn] = useState<Record<string, string>>({});
  const base = useId();
  const answer = (q: Asked) => {
    const words = (own[q.question] ?? "").trim();
    const chosen = picked[q.question] ?? [];
    return q.multiSelect ? [...chosen, ...(words ? [words] : [])].join(", ") : words || chosen[0] || "";
  };
  const ready = list.every((q) => answer(q) !== "");
  const pick = (q: Asked, label: string, on: boolean) => {
    const was = picked[q.question] ?? [];
    const now = !q.multiSelect ? [label] : on ? [...was, label] : was.filter((l) => l !== label);
    setPicked({ ...picked, [q.question]: q.options.map((o) => o.label).filter((l) => now.includes(l)) });
    if (!q.multiSelect) setOwn({ ...own, [q.question]: "" });
  };
  const write = (q: Asked, text: string) => {
    setOwn({ ...own, [q.question]: text });
    if (!q.multiSelect && text.trim()) setPicked({ ...picked, [q.question]: [] });
  };
  return (
    <form
      className="agent-approval agent-ask"
      role="group"
      aria-label="Claude asks"
      data-approval={id}
      onSubmit={(e) => {
        e.preventDefault();
        if (ready) void post(`/agent/approvals/${id}`, { allow: true, answers: Object.fromEntries(list.map((q) => [q.question, answer(q)])) });
      }}
    >
      <p>Claude asks</p>
      {list.map((q, n) => (
        <fieldset key={q.question}>
          <legend>
            {q.header && <small className="agent-tag">{q.header}</small>} {q.question}
          </legend>
          {q.options.map((o) => (
            <label key={o.label} className="check">
              <input
                type={q.multiSelect ? "checkbox" : "radio"}
                name={`${base}-${n}`}
                checked={(picked[q.question] ?? []).includes(o.label)}
                onChange={(e) => pick(q, o.label, e.target.checked)}
              />
              <span>
                {o.label}
                {o.description && <small>{o.description}</small>}
              </span>
            </label>
          ))}
          <input
            type="text"
            aria-label="Your own answer"
            placeholder={q.options.length ? (q.multiSelect ? "And in your words" : "Or in your words") : "Your answer"}
            maxLength={2000}
            value={own[q.question] ?? ""}
            onChange={(e) => write(q, e.target.value)}
          />
        </fieldset>
      ))}
      <div className="agent-actions">
        <button type="submit" className="btn btn-p btn-s" disabled={!ready}>
          Send answers
        </button>
        <button type="button" className="btn btn-s" onClick={() => post(`/agent/approvals/${id}`, { allow: false })}>
          Skip
        </button>
      </div>
    </form>
  );
}

/** One service, however many connectors it has: the one shown is connected, or the one to sign in to. */
type Source = { name: string; kind: string; via: "claude.ai" | "Claude Code"; status: string; connector?: string | null };

/**
 * Where a claude.ai connector is added or signed in to. The page links here and to no
 * address a model wrote.
 */
const CONNECTORS = "https://claude.ai/customize/connectors";
const SOURCE: Record<string, string> = {
  connected: "Connected",
  "needs-auth": "Needs sign-in",
  missing: "Not added",
  pending: "Connecting",
  failed: "Failed",
  disabled: "Turned off",
};
const needsYou = (s: Source) => s.status === "missing" || s.status === "needs-auth" || s.status === "failed";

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

/** Words from another screen, until the panel puts them in its message box. */
let words = "";
const takers = new Set<() => void>();

/** Show the panel with `text` in its message box. It goes to Claude when you press Send. */
export function fillAgent(text: string): void {
  words = text;
  setOpen(true);
  takers.forEach((take) => take());
}

/** Ask Claude to read what is new in these sources, which the app cannot read by itself. */
export const askToRead = (sources: string[]) =>
  fillAgent(
    "Read what is new in " + new Intl.ListFormat("en").format(sources) + " with my connectors, and hand it in to Rehearsal. " +
      "get_scope says how. Then tell me in a line for each what came in.",
  );

/** Ask Claude to find what a person does, or what is done on a thing, in every tool it can read. */
export const askToLookUp = (name: string, person: boolean) =>
  fillAgent(
    `Find out what ${person ? name + " works on" : "is being done on " + name}, beyond messages with me. Look in each tool you can read: ` +
      (person ? "the directory for their role and manager, " : "") +
      "code hosts for changes, document and company search for pages, trackers for tickets, and shared channels in chat. " +
      "Start with the last 60 days. get_scope says how to hand each one in. Show me what you found and ask before you hand it in. " +
      `Then hand in what it adds up to as insights: ${person ? "their role, what they are after now, how they work, what they care about and how they are with me" : "what it is for, where it stands, what could stop it and what it means for me"}. No list of items. ` +
      "If a tool is missing or needs a sign-in, say which.",
  );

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

/** What Ask again sends: every card that ran out since your last message is meant. */
const ASK_AGAIN = "I did not answer in time. Ask me again for what you still need, then carry on.";

/** The last card that ran out, while you have written nothing since: Ask again shows there. */
function ranOut(items: Item[]): number | undefined {
  const last = items.filter((i) => i.state === "ran_out" || i.who === "you").at(-1);
  return last?.state === "ran_out" ? last.id : undefined;
}

/** Claude Code's own look for its tools. It says nothing of what was read or done. */
const inner = (i: Item) => i.who === "tool" && i.text.startsWith("ToolSearch");

/**
 * What Claude did, in a line: one of Rehearsal's own tools by its name in words, and any
 * other as the server names it. What it was given opens below, when that is a list of fields.
 */
export function Step({ item }: { item: Item }) {
  const [, tool, given] = /^(.*?)(?:: ([\s\S]*))?$/.exec(item.text)!;
  const own = /^rehearsal · (.*)$/.exec(tool)?.[1].replaceAll("_", " ");
  const name = own ? "Rehearsal · " + own : tool;
  const state = item.state && item.state !== "done" && <span className="agent-tag"> · {item.state}</span>;
  if (!given?.startsWith("{")) {
    return (
      <p className="agent-tool" data-state={item.state ?? undefined}>
        {given ? name + ": " + given : name}
        {state}
      </p>
    );
  }
  return (
    <details className="agent-tool" data-state={item.state ?? undefined}>
      <summary>
        {name}
        {state}
      </summary>
      <code>{given}</code>
    </details>
  );
}

function Line({ item, again }: { item: Item; again?: ReactNode }) {
  if (item.who === "tool") return <Step item={item} />;
  const label = { you: "You", claude: "Claude", note: "Note", error: "Error" }[item.who];
  return (
    <div className={`agent-${item.who}`} data-who={item.who}>
      <span className="sr-only">{label}: </span>
      {item.who === "claude" ? <Said text={item.text} /> : item.text}
      {again}
    </div>
  );
}

const busyWhile = (v: AgentView) => v.state === "working" || v.connecting || !!v.signing_in || v.approvals.length > 0 || v.questions.length > 0;

/** One person's organization is named after the email on claude.ai, which says nothing more. */
const accountName = (a: Account) => (a.organization && !a.organization.startsWith(a.email) ? `${a.email}, ${a.organization}` : a.email);

const PLAN: Record<string, string> = { enterprise: "Enterprise", team: "Team", max: "Max", pro: "Pro" };

/** What is known of the sign-in when the name Claude Code gives is another account's. */
function OtherName({ unclear }: { unclear: Unclear }) {
  return (
    <>
      Claude Code shows the name <b>{unclear.named}</b>, but it is signed in to a different account
      {PLAN[unclear.plan] && <> on the <b>{PLAN[unclear.plan]}</b> plan</>}.
    </>
  );
}

const NAMES = new Intl.ListFormat("en-GB");

/** When the page last checked the sources on your return, from the panel or from Today. */
let checked = 0;

/** While `away`, coming back to the page checks the sources again, at most every ten seconds. */
function useCheckOnReturn(away: boolean, check: () => void) {
  const latest = useRef(check);
  useEffect(() => {
    latest.current = check;
  });
  useEffect(() => {
    if (!away) return;
    const back = () => {
      if (Date.now() - checked < 10_000) return;
      checked = Date.now();
      latest.current();
    };
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  }, [away]);
}

/**
 * Which Claude account the panel uses: move to another one, or back. The other signs in on
 * claude.ai's page, which Claude Code opens in your browser; no password comes here. The
 * one Claude Code uses in your terminal stays signed in.
 */
function AccountChoice({ view, post, busy }: { view: AgentView; post: Post; busy: boolean }) {
  const use = (which: "usual" | "other", again = false) => void post("/agent/account", { use: which, sign_in: again });
  if (view.signing_in) {
    return (
      <div className="account-choice">
        <p>
          <b>Sign in on the page that opened in your browser.</b> Your browser may already be signed in to claude.ai with a
          different account: choose the one you want. Then come back here, and this page names the account you signed in to.
        </p>
        <details>
          <summary>No page opened?</summary>
          <p>
            Run this in a terminal and come back here: <code className="agent-resume">{view.signing_in.command}</code>
          </p>
        </details>
        <button type="button" className="btn btn-s" onClick={() => void post("/agent/account", { cancel: true })}>
          Cancel sign-in
        </button>
      </div>
    );
  }
  const beside = view.other_account?.email;
  return (
    <div className="account-choice">
      {view.signed_out && <p><b>Claude Code is signed out</b>, so Claude cannot answer or read a source.</p>}
      {view.sign_in_note && <p>{view.sign_in_note}</p>}
      {view.signed_out && (
        <button type="button" className="btn btn-s" disabled={busy} onClick={() => use(view.using_other ? "other" : "usual")}>
          Sign in to Claude
        </button>
      )}
      <button type="button" className="btn btn-s" disabled={busy} onClick={() => use(view.using_other ? "usual" : "other")}>
        {beside ? `Use ${beside}` : view.using_other ? "Use your usual account" : "Use another Claude account"}
      </button>
      {view.using_other && !view.signed_out && (
        <button type="button" className="btn btn-s" disabled={busy} onClick={() => use("other", true)}>
          Sign in to a different account
        </button>
      )}
    </div>
  );
}

/**
 * How to connect a claude.ai source, in order: which account to use, where to go and what
 * to press, in the words of claude.ai's own pages. On a team's account an owner may have
 * to turn the source on first. `checks` is whether this page looks again on your return.
 */
function ConnectSteps({ source, account, unclear, finding, checks = true, children }: { source: string; account?: Account | null; unclear?: Unclear | null; finding?: boolean; checks?: boolean; children?: ReactNode }) {
  const team = ["team", "enterprise"].includes((account ?? unclear)?.plan ?? "");
  return (
    <div className="connect-steps">
      <ol aria-label={"How to connect " + source}>
        <li>
          {account ? <>Use the account Claude Code uses here: <b>{accountName(account)}</b>.</>
            : unclear ? <><OtherName unclear={unclear} /> {source} has to be on that account.</>
            : finding ? "Finding the account Claude Code uses…" : "Use the account Claude Code is signed in to."}{" "}
          <a className="btn btn-s" href={CONNECTORS} target="_blank" rel="noreferrer">
            Open claude.ai connectors
          </a>
          {children}
        </li>
        <li>
          Choose <b>{source}</b>, then <b>Connect</b>. The button may say Connect to Claude or Add.
        </li>
        <li>Sign in to {/gmail|google/i.test(source) ? "Google" : source} and allow access.</li>
        {checks && <li>Come back to this page. It checks by itself.</li>}
      </ol>
      {team && (
        <p>
          If {source} shows <b>Request</b> or is not listed, an owner of {account?.organization || "the organization"} has to turn it on first.
        </p>
      )}
    </div>
  );
}

/**
 * Today's one way to connect a source: Connect Gmail opens the steps on the page. Today
 * reads nothing more until you press it; then it asks Claude Code which account it uses,
 * says which sources Claude can read already, checks again on your return, and says when
 * Gmail is connected.
 */
export function ConnectGmail() {
  const [open, show] = useState(false);
  const [asked, ask] = useState(false);
  const [done, finish] = useState(false);
  const live = isLive() && agentServed();
  return (
    <div className="connect-source">
      {!done && (
        <button type="button" className="btn btn-s" aria-expanded={open} onClick={() => { show(!open); ask(true); }}>
          Connect Gmail
        </button>
      )}
      {live ? asked && <GmailSteps open={open} finish={finish} /> : open && <ConnectSteps source="Gmail" checks={false} />}
    </div>
  );
}

function GmailSteps({ open, finish }: { open: boolean; finish: (done: boolean) => void }) {
  const { data, refresh, post, busy, notice } = useRemote<AgentView>("/view/agent", true, busyWhile);
  useEffect(() => onEvent("agent", () => refresh()), [refresh]);
  const [tried, tryAgain] = useState(false);
  const started = useRef(false);
  const gmail = data?.sources.find((s) => s.name === "Gmail");
  const connected = gmail?.status === "connected";
  const checking = busy || !data || data.connecting;
  const signing = !!data?.signing_in;
  const out = !!data?.signed_out;
  const look = () => void post("/agent/sources");
  const again = () => {
    tryAgain(true);
    look();
  };
  useCheckOnReturn(!connected, again);
  useEffect(() => {
    if (!data || started.current) return;
    started.current = true;
    if (data.state !== "missing" && !data.connecting) look();
  });
  useEffect(() => finish(connected), [connected, finish]);
  const where = data?.account ? accountName(data.account) : "the account Claude Code uses";
  // What Claude can read already, so nobody waits for Gmail to begin.
  const ready = (data?.sources ?? []).filter((s) => s.status === "connected").map((s) => s.name);
  const begin = ready.length > 0 && `Claude can already read ${NAMES.format(ready)}. To use ${ready.length > 1 ? "them" : "it"} now, open Start with an agent and choose Ask Claude here.`;
  const checkedGmail = tried && (gmail?.status === "needs-auth" ? `Checked. Gmail is on ${where} but still needs its Google sign-in.` : `Checked. Gmail is not on ${where} yet.`);
  const said = signing ? "Waiting for your sign-in."
    : connected ? "Gmail connected. Next, open Start with an agent and choose Ask Claude here."
    : checking ? "Checking Gmail…"
    : out ? ""
    : [checkedGmail, begin].filter(Boolean).join(" ");
  const own = gmail?.via === "Claude Code" && gmail.status === "needs-auth";
  return (
    <>
      {open && !connected && (data?.state === "missing" ? <p>{data.reason}</p>
        : own ? <p>Sign in to Gmail with /mcp in Claude Code.</p>
        : data && (signing || out) ? <AccountChoice view={data} post={post} busy={checking} />
        : <ConnectSteps source="Gmail" account={data?.account} unclear={data?.unclear} finding={checking}>
            {data && !data.connecting && <AccountChoice view={data} post={post} busy={busy} />}
          </ConnectSteps>)}
      <p role="status">{said}</p>
      {open && !connected && !signing && data?.state !== "missing" && (
        <button type="button" className="btn btn-s" disabled={checking} onClick={again}>
          Check again
        </button>
      )}
      {notice}
    </>
  );
}

/**
 * Which sources Claude can read: a row for each that needs you, with one status and at most
 * one thing to do, and the connected ones on one line. Connect opens a claude.ai one's
 * steps under its row; coming back to the page checks again.
 */
function Sources({ view, post, check, busy }: { view: AgentView; post: Post; check: () => void; busy: boolean }) {
  const { sources: list, account, connecting } = view;
  // Without a sign-in no source can be read, and each would look as if it were not added.
  const halted = !!view.signing_in || !!view.signed_out;
  const [shown, show] = useState("");
  useCheckOnReturn(halted || list.some((s) => s.via === "claude.ai" && needsYou(s)), check);
  if (halted) {
    return (
      <div className="agent-sources">
        <AccountChoice view={view} post={post} busy={busy || connecting} />
      </div>
    );
  }
  if (!list.length) return null;
  const needs = list.filter(needsYou).length;
  const connected = list.filter((s) => s.status === "connected").length;
  const rows = list.filter((s) => s.status !== "connected");
  return (
    <details className="agent-sources" open={needs > 0 || undefined}>
      <summary>
        Sources Claude can read · {connecting ? "checking" : `${connected} connected${needs ? `, ${needs} ${needs === 1 ? "needs" : "need"} you` : ""}`}
      </summary>
      {rows.length > 0 && <ul aria-label="Sources Claude can read">
        {rows.map((s) => (
          <li key={s.name} data-status={s.status}>
            <span>
              <b>{s.name}</b> <small>{s.kind}{s.connector && " · " + s.connector}</small>
            </span>
            <span className="agent-tag">{SOURCE[s.status] ?? s.status}</span>
            {s.via === "claude.ai" && (s.status === "missing" || s.status === "needs-auth") ? (
              <button type="button" className="btn btn-s" aria-label={"Connect " + s.name} aria-expanded={shown === s.name} onClick={() => show(shown === s.name ? "" : s.name)}>
                Connect
              </button>
            ) : (
              s.status === "needs-auth" && <small>Sign in with /mcp in Claude Code</small>
            )}
            {shown === s.name && <ConnectSteps source={s.connector?.replace(/^claude\.ai /, "") ?? s.name} account={account} unclear={view.unclear} finding={connecting}>
              {!connecting && <AccountChoice view={view} post={post} busy={busy} />}
            </ConnectSteps>}
          </li>
        ))}
      </ul>}
      {connected > 0 && (
        <p className="agent-connected">
          Connected: {list.filter((s) => s.status === "connected").map((s) => s.name).join(", ")}
        </p>
      )}
      <p>
        Coming back to this page checks the list again.{" "}
        <button type="button" className="btn btn-s" disabled={busy || connecting} onClick={check}>
          Check again
        </button>
      </p>
    </details>
  );
}

function Panel() {
  const { data, refresh, post, busy, notice } = useRemote<AgentView>("/view/agent", true, busyWhile);
  const [text, setText] = useState("");
  // Whether another screen put words in the box, until you send or remove them.
  const [given, give] = useState(false);
  const log = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const field = useId();
  useEffect(() => onEvent("agent", () => refresh()), [refresh]);
  useEffect(() => input.current?.focus(), []);
  useEffect(() => {
    const take = () => {
      const put = words;
      words = "";
      if (!put) return;
      // What you typed stays, and the same words are not put twice.
      setText((typed) => (typed.includes(put) ? typed : typed.trim() ? typed.trimEnd() + "\n\n" + put : put));
      give(true);
      input.current?.focus();
    };
    take();
    takers.add(take);
    return () => {
      takers.delete(take);
    };
  }, []);
  const size =
    (data?.items.length ?? 0) + (data?.approvals.length ?? 0) + (data?.questions.length ?? 0) + (data?.items.at(-1)?.text.length ?? 0);
  useEffect(() => {
    const el = log.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [size]);
  const missing = data?.state === "missing";
  const unanswered = data && ranOut(data.items);
  const check = () => void post("/agent/sources");
  async function send() {
    const words = text.trim();
    if (!words) return;
    const sent = await post("/agent/say", { text: words, page: window.location.pathname });
    if (sent) setText("");
    if (sent) give(false);
  }
  return (
    <aside id="agent" className="agent" aria-label="Claude">
      <div className="agent-head">
        <p>
          <b>Claude</b>{" "}
          <span className="agent-state" role="status">
            {!data ? "Loading" : data.signing_in ? "Waiting for your sign-in" : data.connecting ? "Connecting your sources" : data.signed_out ? "Signed out" : STATE[data.state]}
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
      {data && <Sources view={data} post={post} check={check} busy={busy} />}
      <div className="agent-log" ref={log} role="log" aria-label="Conversation with Claude">
        {data && data.items.length === 0 && !missing && (
          <p className="agent-empty">
            Ask about your decisions, people or sources, or ask Claude to set Rehearsal up. It is one Claude Code session on this
            computer, with your sign-in and Rehearsal&rsquo;s tools, and it sees which screen you have open.
          </p>
        )}
        {data?.items.filter((i) => !inner(i)).map((i) => (
          <Line
            key={i.id}
            item={i}
            again={i.id === unanswered && (
              <button type="button" className="btn btn-s" disabled={busy || missing} onClick={() => post("/agent/say", { text: ASK_AGAIN, page: window.location.pathname })}>
                Ask again
              </button>
            )}
          />
        ))}
        {data?.approvals.map((a) => a.questions ? <AskCard key={a.id} id={a.id} list={a.questions} post={post} /> : (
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
              {a.until_reply_ends && (
                <button type="button" className="btn btn-s agent-until" onClick={() => post(`/agent/approvals/${a.id}`, { allow: true, until_reply_ends: true })}>
                  Allow {a.until_reply_ends.tool} from {a.until_reply_ends.source} until this reply ends
                </button>
              )}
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
          rows={given ? 8 : 3}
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
        {given && !!text.trim() && <small className="src">Written from this page. It goes to Claude when you press Send.</small>}
        <button type="submit" className="btn btn-p" disabled={busy || missing || !text.trim()}>
          Send
        </button>
      </form>
      <details className="agent-more">
        <summary>About this session</summary>
        <p>
          Claude Code runs on this computer with your sign-in, settings and connectors, and with Rehearsal&rsquo;s own tools. Those
          that only read run without asking. Any other step that needs your permission, and any yes a tool asks you, waits here for your answer. Claude is told never to send a message, post or move money.
        </p>
        {data && !data.signing_in && !data.signed_out && !missing && (
          <>
            {data.account && <p>Claude account: <b>{accountName(data.account)}</b></p>}
            {data.unclear && <p><OtherName unclear={data.unclear} /></p>}
            <AccountChoice view={data} post={post} busy={busy || data.connecting} />
          </>
        )}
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
