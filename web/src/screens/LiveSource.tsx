import { useEffect, useState, type SubmitEvent } from "react";
import { request } from "./decision/shared";

export const connectors = {
  file: "Export file", handoff: "Hand-off", gmail: "Gmail", calendar: "Google Calendar",
  imessage: "iMessage", simplefin: "SimpleFIN", slack: "Slack", graph_mail: "Outlook",
  graph_calendar: "Microsoft Calendar", teams: "Teams", mcp: "MCP", whatsapp: "WhatsApp bridge",
  agent_sessions: "Coding-agent sessions",
};

const containers: Record<string, [string, string]> = {
  calendar: ["Calendar ID", "primary"], slack: ["Channel ID, direct or mentions", ""], graph_mail: ["Folder ID", "inbox"],
  graph_calendar: ["Calendar ID", ""], teams: ["Chat ID", ""], whatsapp: ["Chat ID", ""],
  agent_sessions: ["Project folder", ""],
};
const handoffTools = {
  mcp__gmail__get_message: "Gmail · read a message",
  mcp__gmail__list_messages: "Gmail · list messages",
  mcp__claude_ai_Gmail__search_threads: "Gmail · connected on claude.ai",
  mcp__slack__slack_get_channel_history: "Slack · read channel history",
  mcp__slack__conversations_history: "Slack · read conversations",
  mcp__outlook__list_messages: "Outlook · list messages",
  mcp__teams__list_chat_messages: "Teams · list messages",
};

/** The Claude accounts a hand-off can read with, and which one the panel and each source use. */
type Accounts = {
  panel: string;
  accounts: { use: string; name: string; signed_out: boolean }[];
  sources: Record<string, string>;
};

/** Starts at the account this source already has, or else at the panel's. */
function ClaudeAccount({ source }: { source: string }) {
  const [found, find] = useState<Accounts | "unknown" | null>(null);
  const [picked, pick] = useState("");
  useEffect(() => {
    const gone = new AbortController();
    request<Accounts>("/live/accounts", { signal: gone.signal }).then(find, () => gone.signal.aborted || find("unknown"));
    return () => gone.abort();
  }, []);
  const known = found && found !== "unknown" ? found : null;
  const own = known && Object.hasOwn(known.sources, source) ? known.sources[source] : known?.panel;
  return (
    <label>Claude account<select name="claude" value={picked || own || ""} onChange={(e) => pick(e.target.value)}>
      {known ? known.accounts.map((a) => <option key={a.use} value={a.use}>{a.name}{a.signed_out && " · signed out"}</option>)
        : <option value="">{found ? "The one the Claude panel uses" : "Finding your Claude accounts…"}</option>}
    </select></label>
  );
}

export function LiveSource({ kind, close }: { kind: keyof typeof connectors; close: (note?: string) => void }) {
  const graph = ["graph_mail", "graph_calendar", "teams"].includes(kind);
  const google = ["gmail", "calendar"].includes(kind);
  const corporate = graph || kind === "handoff" || kind === "slack" || kind === "agent_sessions";
  const [work, mark] = useState(corporate);
  const [on, allow] = useState("all");
  const [error, report] = useState("");
  const [busy, wait] = useState(false);
  const [authorize, signIn] = useState("");
  const [name, call] = useState("");
  const container = containers[kind];
  async function save(e: SubmitEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = new FormData(e.currentTarget);
    const value = (name: string) => String(form.get(name) ?? "").trim();
    const source = value("source");
    const config = {
      kind, account: value("account"), container: value("container"), address: value("address"),
      token: value("token"), client_id: value("client_id"), client_secret: value("client_secret"),
      tool: value("tool"), opt_in: form.has("opt_in"),
    };
    wait(true);
    report("");
    try {
      const res = await fetch("/live/connect", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ source, config, work, sensitive: form.has("sensitive"), claude: value("claude") || undefined, endpoint: value("endpoint"), on, value: value("value") }),
      });
      const data = await res.json();
      if (!res.ok) report(data.error || "Check the account details and try again.");
      else if (data.authorize) signIn(data.authorize);
      else if (kind === "handoff" && form.has("sensitive")) close(`${source} saved. Hand-off is blocked for sensitive sources.`);
      else close(data.enabled ? `${source} saved. Choose Sync now to read it.` : `${source} saved. Check its scope and status in Sources.`);
    } catch {
      report("Could not save the connection. Check that Rehearsal is running.");
    } finally {
      wait(false);
    }
  }
  if (authorize) return (
    <div className="actions">
      <a className="btn btn-p" href={authorize} target="_blank" rel="noreferrer">Sign in to {connectors[kind]}</a>
      <span className="src">Allow read access, then check the source above. The link expires in five minutes.</span>
      <button className="btn" onClick={() => close()}>Done</button>
    </div>
  );
  return (
    <form className="interview live-source" onSubmit={save} autoComplete="off" aria-label={`Add ${connectors[kind]}`}>
      <b>{connectors[kind]}</b>
      <div className="interview-fields">
        <label>Source name<input name="source" onChange={(e) => call(e.target.value.trim())} autoFocus required pattern="[a-z0-9_\-]+" maxLength={64} placeholder="e.g. office" /></label>
        <label>Account<input name="account" required placeholder={kind === "slack" || kind === "teams" ? "Your user ID" : "Your email or account ID"} /></label>
        {container && <label>{container[0]}<input name="container" required defaultValue={container[1]} /></label>}
        {kind === "handoff" && <label>Agent read tool<select name="tool">
          {Object.entries(handoffTools).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select></label>}
        {kind === "handoff" && <ClaudeAccount source={name} />}
        {kind === "mcp" && <label>Read-only tool<select name="tool">
          {["list_issues", "list_notes", "list_tasks", "list_projects", "list_pages", "list_documents"].map((id) => <option key={id}>{id}</option>)}
        </select></label>}
      </div>
      <div className="interview-fields">
        {google || graph ? (
          <>
            <label>{google ? "Cloud project" : "Entra"} client ID<input name="client_id" required /></label>
            {google && <label>Client secret<input name="client_secret" type="password" required /></label>}
          </>
        ) : null}
        {kind === "simplefin" && <label>SimpleFIN access URL<input name="address" required type="password" /></label>}
        {(kind === "whatsapp" || kind === "mcp") && <label>Server URL<input type="url" name="address" required /></label>}
        {["slack", "whatsapp", "mcp"].includes(kind) && (
          <label>{kind === "slack" ? "History-only user token" : "Read token (optional)"}<input name="token" type="password" required={kind === "slack"} /></label>
        )}
      </div>
      {kind === "handoff" && <span className="src">This form sets up Sync now through Claude Code. It needs the Rehearsal sync plugin and a signed-in connector on the Claude account you choose. The source keeps that account when the Claude panel changes to another. It uses your plan at most once per source every 30 minutes. For a one-time import with Claude Code or Codex, use the instructions above.</span>}
      {kind === "imessage" && <span className="src">Allow Full Disk Access on this Mac to read the local Messages database.</span>}
      {kind === "agent_sessions" && <span className="src">Enter the full path of one project folder. Rehearsal reads the Claude Code and Codex logs for it and keeps what you typed and the question a session waits on. A session waiting for your answer is listed under You owe. Nothing else the agent writes, no tool call and no output is kept. The logs do not show when an agent waits for permission to run a tool, so Rehearsal cannot tell you.</span>}
      {kind === "slack" && <span className="src">Use your workspace’s internal app with read scopes only: channels, groups, im and mpim history, im:read and search:read. Enter one channel ID, direct for your direct messages, or mentions for messages that mention you.</span>}
      {kind === "whatsapp" && <label className="check"><input type="checkbox" name="opt_in" required />I understand an unofficial bridge violates WhatsApp’s terms and may get my account banned.</label>}
      <div className="interview-fields">
        <label>Read access<select name="on" value={on} onChange={(e) => allow(e.target.value)}>
          <option value="all">Entire source</option>
          {!["simplefin", "mcp", "agent_sessions"].includes(kind) && <option value="person">One person</option>}
          {!["calendar", "graph_calendar", "mcp", "agent_sessions"].includes(kind) && <option value="channel">{kind === "simplefin" ? "One account" : "One channel or thread"}</option>}
        </select></label>
        {on !== "all" && <label>{on === "person" ? "Allowed person" : "Allowed channel or account ID"}<input name="value" required /></label>}
        <label>Model endpoint<select name="endpoint" key={String(work)}>
          <option value="local">Local only</option>
          {work ? <option value="work">Employer-approved work endpoint</option> : <option value="default">Default endpoint</option>}
        </select></label>
      </div>
      <div className="actions">
        <label className="check"><input type="checkbox" checked={work} disabled={corporate} onChange={(e) => mark(e.target.checked)} />Work (starts off)</label>
        <label className="check"><input type="checkbox" name="sensitive" />Sensitive (blocks hand-off)</label>
      </div>
      <span className="src">To reconnect, use the same name and account. Your existing scope and endpoint stay in place.</span>
      {error && <span className="intake-note" role="alert">{error}</span>}
      <div className="actions">
        <button className="btn btn-p" disabled={busy}>{google || graph ? "Continue to sign-in" : "Save source"}</button>
        <button className="btn" type="button" disabled={busy} onClick={() => close()}>Cancel</button>
      </div>
    </form>
  );
}
