import { useEffect, useRef, useState, type DragEvent } from "react";
import type { AutomatedSenders, DataHome, InboxAnswers, InboxItem, InboxRoute, Panel as PanelState, SourceList, SourcesView } from "../view";
import { isLive, pick, served, useView } from "../data/source";
import { Frame } from "../app/App";
import { Link } from "../app/Link";
import { askToRead } from "../app/Agent";
import { Btn, Head } from "../app/common";
import { Panel } from "../parts/Panel";
import { StateBadge } from "../parts/Badge";
import { Table } from "../parts/Table";
import { connectors, LiveSource } from "./LiveSource";
import { Figures } from "../parts/Lists";
import { Rich } from "../parts/Rich";
import { AskTwice, post, useErase, type Asked } from "./erase";
import { key, Section, useRemote } from "./decision/shared";
import { sourceLabel, type Source } from "./decision/Citation";
import { useLocation } from "../app/router";
import { AgentRequest } from "../parts/AgentRequest";
import { LocalModel } from "./LocalModel";

/**
 * Served live (package 6.3): export and a snapshot are one click each. Delete asks the
 * server what would go, shows it, and deletes only on the second press; the server then
 * stops and deletes the folder and its key.
 */
/** `say` is the screen's own note, which stays once the server has stopped and the panels cannot be read. */
function LiveHome({ d, say }: { d: DataHome; say: (line: string) => void }) {
  const { busy, run, note } = useErase();
  const [asked, setAsked] = useState<Asked | null>(null);
  const del = useRef<HTMLButtonElement>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const close = () => {
    setAsked(null);
    setTimeout(() => del.current?.focus());
  };
  return (
    <>
      <Figures figures={d.figures} />
      <div className="hr" />
      <div className="actions">
        <button className="btn btn-s" type="button" disabled={busy} onClick={() => run(async () => (await post<{ line: string }>("/privacy/export")).line)}>
          Export everything
        </button>
        <button className="btn btn-s" type="button" disabled={busy} onClick={() => run(async () => (await post<{ line: string }>("/privacy/snapshot")).line)}>
          Take a snapshot
        </button>
        <button
          ref={del}
          className="btn btn-s"
          type="button"
          disabled={busy}
          aria-expanded={asked !== null}
          onClick={() =>
            run(async () => {
              setAsked(await post<Asked>("/privacy/wipe/plan"));
              return null;
            })
          }
        >
          Delete everything
        </button>
      </div>
      {asked && (
        <AskTwice
          id="del"
          question="This deletes, with no way back:"
          lines={asked.lines}
          keep="Keep everything"
          go="Delete everything for good"
          keepRef={keep}
          busy={busy}
          onKeep={close}
          onGo={() =>
            run(async () => {
              const done = await post<{ lines: string[] }>("/privacy/wipe", { token: asked.token });
              setAsked(null);
              say(done.lines.join(" "));
              return null;
            })
          }
        />
      )}
      {note}
    </>
  );
}

/** Export is one click. Delete asks twice and shows what will go. */
function Home({ d, live, say }: { d: DataHome; live: boolean; say: (line: string) => void }) {
  const [asking, setAsking] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const del = useRef<HTMLButtonElement>(null);
  const keep = useRef<HTMLButtonElement>(null);
  const close = () => {
    setAsking(false);
    setTimeout(() => del.current?.focus());
  };
  if (live) return <LiveHome d={d} say={say} />;
  return (
    <>
      <Figures figures={d.figures} />
      <div className="hr" />
      <div className="actions">
        <button className="btn btn-s" type="button">
          Export everything
        </button>
        <button
          ref={del}
          className="btn btn-s"
          type="button"
          aria-expanded={asking}
          onClick={() => {
            setNote(null);
            setAsking(true);
            setTimeout(() => keep.current?.focus());
          }}
        >
          Delete everything
        </button>
      </div>
      {asking && (
        <div className="ask-twice" role="alertdialog" aria-labelledby="del-q" aria-describedby="del-what">
          <p id="del-q" style={{ margin: 0 }}>
            <b>This deletes, with no way back:</b>
          </p>
          <ul id="del-what">
            {d.deletes.map((x) => (
              <li key={x}>{x}</li>
            ))}
          </ul>
          <div className="actions">
            <button ref={keep} className="btn btn-s" type="button" onClick={close}>
              Keep everything
            </button>
            <button
              className="btn btn-s"
              type="button"
              onClick={() => {
                setNote("Nothing was deleted: this build shows example data only.");
                close();
              }}
            >
              Delete everything for good
            </button>
          </div>
        </div>
      )}
      {note && (
        <p className="done-note" role="status">
          {note}
        </p>
      )}
    </>
  );
}

/** What the server said, in words: its `error`, or the status. */
async function refusal(res: Response): Promise<string> {
  const said = await res.json().then(
    (b: { error?: unknown }) => (typeof b?.error === "string" ? b.error : null),
    () => null,
  );
  return said ?? `the server answered ${res.status}`;
}

type Count = { added?: number };

/** "Sync now": one sync of every source the app reads by itself. The view follows by itself.
 * Claude is asked for the others, in its panel. */
async function syncNow(): Promise<string> {
  const res = await fetch("/sync", { method: "POST", headers: { "content-type": "application/json" }, body: "{}" });
  if (!res.ok) return `Sync failed: ${await refusal(res)}.`;
  const r = (await res.json()) as { sources?: { source: string; counts: Count }[]; failed?: [string, string][]; handoff?: string[]; handed?: string[] };
  if (r.handed) askToRead(r.handed);
  const read = r.sources ?? [];
  const failed = r.failed ?? [];
  const added = read.reduce((n, s) => n + (s.counts.added ?? 0), 0);
  if (failed.length > 0) return `Sync failed for ${failed.map(([s]) => s).join(", ")}.`;
  if (r.handoff?.length) return `Hand-off ran for ${r.handoff.join(", ")}. Check each source for its result.`;
  if (read.length === 0)
    return r.handed
      ? `Claude reads ${new Intl.ListFormat("en").format(r.handed)} for the app. Press Send in its panel to read what is new.`
      : "Sync finished. No sources were due or enabled.";
  return `Synced ${read.length} ${read.length === 1 ? "source" : "sources"}: ${added} new ${added === 1 ? "record" : "records"}.`;
}

function isMail(file: File) {
  return /\.(mbox|pst)$/i.test(file.name);
}

// The Export file picker uses /drop (server::screens::importer_for).
// Files dropped on the Inbox use /inbox/file, which reads their contents.
const exportsByName = [".mbox", ".pst", ".ics", ".ofx", ".qfx", ".beancount", ".journal", ".hledger", ".ledger", ".pdf"];

async function dropFile(f: File, addresses: string): Promise<string> {
  if (/\.(txt|md)$/i.test(f.name)) return toInbox(f);
  if (!exportsByName.some((ext) => f.name.toLowerCase().endsWith(ext))) {
    return `${f.name} was not imported. Drop it in the Inbox to check its contents and review the receipt.`;
  }
  const headers = new Headers();
  if (addresses && isMail(f)) headers.set("X-Rehearsal-Me", addresses);
  const res = await fetch(`/drop?name=${encodeURIComponent(f.name)}`, { method: "POST", headers, body: f });
  if (!res.ok) return `${f.name} was not read: ${await refusal(res)}.`;
  const r = (await res.json()) as { source: string; counts: Count };
  const added = r.counts.added ?? 0;
  return `Read ${f.name} into ${r.source}: ${added} new ${added === 1 ? "record" : "records"}.`;
}

/** What the inbox made of something you handed it: its receipt. */
async function receipt(res: Response, what: string): Promise<string> {
  if (!res.ok) return `${what} was not taken: ${await refusal(res)}.`;
  const item = await res.json() as { screen_receipt: string };
  return item.screen_receipt + ".";
}

/** A file dropped on the inbox. It is recognised by its content, not its name. */
async function toInbox(f: File): Promise<string> {
  return receipt(await fetch(`/inbox/file?name=${encodeURIComponent(f.name)}`, { method: "POST", body: f }), f.name);
}

/** Pasted text, or a pasted link, which is read once. */
async function pasteToInbox(text: string): Promise<string> {
  const t = text.trim();
  const body = /^https?:\/\/\S+$/.test(t) ? { link: t } : { text };
  const res = await fetch("/inbox/add", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  return receipt(res, "The pasted text");
}

/** Your answer to one inbox item. */
async function answer(id: string, what: string, body: object = {}): Promise<string> {
  const res = await fetch(`/inbox/${encodeURIComponent(id)}/${what}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  return res.ok ? receipt(res, "It") : `Not done: ${await refusal(res)}.`;
}

const ROUTES: InboxRoute[] = ["record", "method", "reference", "definition"];

/** What an inbox item waits for: a yes to its route, a route you name, the audio, the voices. */
function Answers({ id, name, a, busy, run }: { id: string; name: string; a: InboxAnswers; busy: boolean; run: (w: () => Promise<string>) => void }) {
  return (
    <div className="actions">
      {a.confirm && (
        <button className="btn btn-s btn-p" type="button" disabled={busy} onClick={() => run(() => answer(id, "confirm"))}>
          Confirm {a.confirm}
        </button>
      )}
      {a.place && (
        <select className="btn btn-s" aria-label={`Place ${name} as`} disabled={busy} value=""
          onChange={(e) => run(() => answer(id, "confirm", { route: e.target.value }))}>
          <option value="" disabled>Place as…</option>
          {ROUTES.map((r) => <option key={r} value={r}>{r}</option>)}
        </select>
      )}
      {a.discard && (
        <button className="btn btn-s" type="button" disabled={busy} onClick={() => run(() => answer(id, "discard"))}>Discard</button>
      )}
      {a.audio && (
        <>
          <small>{a.audio}</small>
          <button className="btn btn-s" type="button" disabled={busy} onClick={() => run(() => answer(id, "audio", { keep: true }))}>Keep the audio</button>
          <button className="btn btn-s" type="button" disabled={busy} onClick={() => run(() => answer(id, "audio", { keep: false }))}>Delete the audio</button>
        </>
      )}
      {a.speakers?.filter((s) => s.suggestions.length > 0).map((s) => (
        <select key={s.speaker} className="btn btn-s" aria-label={`Name ${s.label} in ${name}`} disabled={busy} value=""
          onChange={(e) => run(() => answer(id, "speaker", { speaker: s.speaker, entity: e.target.value }))}>
          <option value="" disabled>Name {s.label}…</option>
          {s.suggestions.map((g) => <option key={g.attendee} value={g.entity}>{g.attendee}</option>)}
        </select>
      ))}
    </div>
  );
}

/** Your word on a sender (issue #128): a machine, a person, or as its records were marked. */
async function readSenderAs(sender: string, as: "automated" | "person" | "detected"): Promise<string> {
  const res = await fetch("/senders", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ sender, as }) });
  return res.ok ? ((await res.json()) as { line: string }).line : `Not done: ${await refusal(res)}.`;
}

/** Records a machine sent, by sender and why. Live, each sender can be overruled either way. */
function Automated({ d, live, busy, run }: { d: AutomatedSenders; live: boolean; busy: boolean; run: (w: () => Promise<string>) => void }) {
  const [sender, setSender] = useState("");
  return (
    <>
      {d.rows.length > 0 ? (
        <div className="klist">
          {d.rows.map((r) => (
            <div key={r.sender}>
              <b>
                {r.sender} <span>{r.records} {r.records === "1" ? "record" : "records"}</span>
              </b>
              <small>{r.why}</small>
              <StateBadge badge={{ text: r.readsAs === "person" ? "A person" : "Automated", tone: "neutral" }} />
              {live && (
                <div className="actions">
                  <button className="btn btn-s" type="button" disabled={busy}
                    onClick={() => run(() => readSenderAs(r.sender, r.yours ? "detected" : "person"))}>
                    {r.yours ? "Undo" : "Treat as a person"}
                  </button>
                </div>
              )}
            </div>
          ))}
        </div>
      ) : (
        <p className="state-empty">No record is marked automated yet.</p>
      )}
      {live && (
        <form className="inbox-import" onSubmit={(e) => {
          e.preventDefault();
          const who = sender.trim();
          if (!who) return;
          setSender("");
          run(() => readSenderAs(who, "automated"));
        }}>
          <div className="actions">
            <label htmlFor="automated-sender">Mark a sender as automated</label>
            <input id="automated-sender" value={sender} disabled={busy} autoComplete="off"
              placeholder="notices@example.org" onChange={(e) => setSender(e.target.value)} />
            <button className="btn btn-s" type="submit" disabled={busy || !sender.trim()}>Mark</button>
          </div>
        </form>
      )}
      <p className="src">{d.footnote}</p>
    </>
  );
}

const watching = (v:{state:string})=>v.state!=="stopped";
function WatchStatus() {
  const {data, post, busy, notice} = useRemote<{state:string; snapshots:number}>("/agent-watch",true,watching);
  if (!data || data.state==="stopped") return null;
  const info: Record<string,string> = {
    watching: "Watching one approved file",
    waiting: "Waiting for the first export",
    starting: "Starting local file watch",
    stopping: "Stopping local file watch",
    error: "Could not read the snapshot. Check its format, account and source.",
    paused: "Paused. Check whether the source is enabled and in scope.",
  };
  return <section aria-label="Agent updates" className="review-next">
    <div>
      <b>{info[data.state]}</b>
      <p>{data.snapshots} {data.snapshots===1 ? "snapshot" : "snapshots"} processed. The agent controls when the file refreshes.</p>
      <small>Stopping here stops the local reader. Cancel any scheduled exports with your agent.</small>
      {notice}
    </div>
    <button type="button" className="btn" disabled={busy || data.state==="stopping"} onClick={()=>void post("/agent-watch/stop")}>Stop watching</button>
  </section>
}

function CitedRecord({ record }: { record: string }) {
  const { data, vs } = useRemote<(Source & { text: string }) | null>("/view/sources/record/" + key(record));
  return (
    <Section id="sources.record" title="Cited record">
      {data ? (
        <>
          <p className="src">{sourceLabel(data)}</p>
          <q className="ev">{data.text}</q>
        </>
      ) : (
        <p role="status">{vs.status === "loading" ? "Loading record…" : "This record is no longer available."}</p>
      )}
    </Section>
  );
}

/** What needs you here, or that nothing does. */
function Now({ list, inbox }: { list: SourceList; inbox: InboxItem[] }) {
  const asks = inbox.filter((i) => i.answers);
  const stuck = list.rows.filter((r) => ["warn", "serious", "crit"].includes(r.state.tone));
  if (!list.rows.length) return null;
  return (
    <div className="now" role="status">
      {asks.length + stuck.length === 0 && (
        <p><b>Nothing here needs you.</b> {list.rows.length === 1 ? "Your source is" : `Your ${list.rows.length} sources are`} listed below.</p>
      )}
      {stuck.map((r) => <p key={r.name}><b>{r.name} needs a look.</b> <Rich value={r.state.text} />{r.stateNote && <> · <Rich value={r.stateNote} /></>}</p>)}
      {asks.length > 0 && <p><b>{asks.length === 1 ? "1 item in the inbox needs" : asks.length + " items in the inbox need"} your answer.</b></p>}
    </div>
  );
}

export function Sources({ which }: { which: string }) {
  const vs = useView<SourcesView>("sources", undefined, which);
  const p = <T,>(f: (v: SourcesView) => PanelState<T>) => pick(vs, f);
  const live = isLive();
  const sources = live && vs.status === "ready" && vs.view.panels.sources.status === "ready" ? vs.view.panels.sources.data : undefined;
  // Once everyone they suggest is added or ignored, there is nothing left to offer.
  const review = !!(sources?.once || sources?.people) && served("world");
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [over, setOver] = useState(false);
  const params = new URLSearchParams(useLocation().search);
  const record = params.get("record");
  const requested = params.get("need");
  const connect = params.get("connect");
  const initial = connect === "gmail" || connect === "graph_mail" || connect === "slack" ? connect : "file";
  const need = requested === "conversation" || requested === "measurement" || requested === "evidence" ? requested : undefined;
  const [frequency, setFrequency] = useState<"import" | "monitor">("import");
  const [kind, choose] = useState<keyof typeof connectors>(initial);
  const provider = kind === "gmail" ? "Gmail" : kind === "graph_mail" ? "Outlook" : kind === "slack" ? "Slack" : undefined;
  const [adding, add] = useState(false);
  const chooser = useRef<HTMLInputElement>(null);
  const email = useRef<HTMLInputElement>(null);
  const run = async (work: () => Promise<string>) => {
    setBusy(true);
    setNote(null);
    try {
      setNote(await work());
    } catch (e) {
      setNote(`The server did not answer: ${e instanceof Error ? e.message : String(e)}.`);
    } finally {
      setBusy(false);
    }
  };
  const files = (list: FileList | null) => {
    const all = Array.from(list ?? []);
    if (all.some(isMail) && email.current && !email.current.reportValidity()) return;
    const addresses = email.current?.value.trim() ?? "";
    if (all.length > 0) run(async () => (await Promise.all(all.map((file) => dropFile(file, addresses)))).join(" "));
  };
  const drop = live
    ? {
        onDragOver: (e: DragEvent) => {
          e.preventDefault();
          setOver(true);
        },
        onDragLeave: () => setOver(false),
        onDrop: (e: DragEvent) => {
          e.preventDefault();
          setOver(false);
          // 6.2: whatever is dropped on the inbox goes through the inbox.
          const all = Array.from(e.dataTransfer.files);
          const text = e.dataTransfer.getData("text/plain");
          if (all.length > 0) run(async () => (await Promise.all(all.map(toInbox))).join(" "));
          else if (text.trim()) run(() => pasteToInbox(text));
        },
      }
    : {};
  // A link or text pasted anywhere on the screen but a field goes to the inbox.
  useEffect(() => {
    if (!live) return;
    const paste = (e: ClipboardEvent) => {
      const at = e.target as HTMLElement | null;
      if (at?.closest("input, textarea, select, [contenteditable]")) return;
      const all = Array.from(e.clipboardData?.files ?? []);
      const text = e.clipboardData?.getData("text/plain") ?? "";
      if (all.length > 0) run(async () => (await Promise.all(all.map(toInbox))).join(" "));
      else if (text.trim()) run(() => pasteToInbox(text));
    };
    document.addEventListener("paste", paste);
    return () => document.removeEventListener("paste", paste);
  });
  return (
    <Frame vs={vs} title="Sources" settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <Head
        title="Sources"
        summary={vs.status === "failed" ? `Could not load this screen. ${vs.error}` : live
          ? "Use your coding agent, connect a read-only source or import a file."
          : "Read-only. Each source lists exactly which people and channels it may read."}
        actions={
          <>
            <button
              className="btn"
              type="button"
              disabled={busy}
              onClick={() => (live ? run(syncNow) : setNote("Nothing was synced: this build shows example data only."))}
            >
              Sync now
            </button>
            {live ? (
              <>
                <select className="btn source-type" aria-label="Source type" disabled={busy}
                  value={kind} onChange={(e) => { choose(e.target.value as keyof typeof connectors); add(false); }}>
                  {Object.entries(connectors).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
                </select>
                <button className={review ? "btn" : "btn btn-p"} type="button" disabled={busy}
                  onClick={() => kind === "file" ? chooser.current?.click() : add(true)}>
                  Add a source
                </button>
                <input
                  ref={chooser}
                  type="file"
                  hidden
                  multiple
                  accept={[...exportsByName, ".txt", ".md"].join(",")}
                  aria-label="An export file to add"
                  onChange={(e) => {
                    files(e.currentTarget.files);
                    e.currentTarget.value = "";
                  }}
                />
              </>
            ) : (
              <Btn action={{ label: "Add a source" }} />
            )}
          </>
        }
      />
      {note && (
        <p className="done-note" role="status" data-note="">
          {note}
        </p>
      )}
      <div className="stack">
        {live && record && <CitedRecord key={record} record={record} />}
        {review && (
          <div className="review-next">
            {sources?.once
              ? <div><b>No one to review yet</b><p>{sources.once}, and a person is suggested from the second message. You can still choose who to add.</p></div>
              : <div><b>What did the import reveal?</b><p>Review recurring contacts and see how your conversations connect. You decide who to add.</p></div>}
            <Link className="btn btn-p" href="/world">{sources?.once ? "Choose in World" : "Review in World"}</Link>
          </div>
        )}
        {sources && !review && <Now list={sources} inbox={vs.status === "ready" && vs.view.panels.inbox.status === "ready" ? vs.view.panels.inbox.data.items : []} />}
        {live && <WatchStatus />}
        {live && (
          <details className="agent-import" open={!!need || initial !== "file"}>
            <summary>Use a connector in Claude Code or Codex</summary>
            <label>Import frequency
              <select className="btn" value={frequency} onChange={e=>setFrequency(e.target.value === "monitor" ? "monitor" : "import")}>
                <option value="import">Once</option><option value="monitor">Keep updated</option>
              </select>
            </label>
            <p>{frequency === "monitor"
              ? "Rehearsal watches one local file. Your agent needs permission and a scheduler to refresh it automatically."
              : need === "conversation"
                ? "Choose one thread. Use an existing connector or connect Gmail, Outlook or Slack with Add a source. A transcript also works."
                : need === "measurement"
                  ? "Use one log entry with its date and units. You can also paste it below as a record."
                  : need === "evidence"
                    ? "Use one dated example or an excerpt with a page reference. Keep the interpretation separate from the original."
                    : "Your agent reads the approved records through its connector. Your sign-in stays with the agent."}</p>
            <AgentRequest task={frequency === "monitor" ? frequency : need ?? "import"} provider={provider} />
            <p>After import, review suggestions in <b>World</b>. Sensitive sources block agent hand-off.</p>
          </details>
        )}
        <Panel id="sources.sources" title="Sources" headless flush panel={p((v) => v.panels.sources)} isEmpty={(d) => d.rows.length === 0} empty={live ? "No source yet. Choose Add a source to connect an account or import an export file." : "No source is connected. Add one, or drop an export into the inbox."}>
          {(d) => (
            <>
              <Table className="srcs" label="Sources" head={["Source", "How it connects", "Scope", { label: "Records", className: "num" }, "Last sync", "State"]}>
                {d.rows.map((r) => (
                  <tr key={r.name}>
                    <td className="k">
                      {r.name}
                      {r.area && <small>{r.area}</small>}
                    </td>
                    <td>
                      {r.how}
                      {r.howNote && <small>{r.howNote}</small>}
                    </td>
                    <td>{r.scope}</td>
                    <td className="num">
                      {r.records}
                      {r.recordsNote && <small>{r.recordsNote}</small>}
                    </td>
                    <td>{r.lastSync}</td>
                    <td>
                      <StateBadge badge={r.state} />
                      {r.stateNote && <small><Rich value={r.stateNote} /></small>}
                      {live && Object.values(connectors).includes(r.how) && !(r.how === "Hand-off" && r.area?.includes("sensitive")) && (
                        <button className="btn btn-s" disabled={busy} onClick={() => run(async () => {
                          const action = r.state.text === "Off" ? "enable" : "disable";
                          const res = await fetch("/scope", { method: "POST", headers: { "Content-Type": "application/json" },
                            body: JSON.stringify({ action, source: r.name }) });
                          return res.ok ? `${r.name} turned ${action === "enable" ? "on" : "off"}.` : refusal(res);
                        })}>{r.state.text === "Off" ? "Turn on" : "Turn off"}</button>
                      )}
                    </td>
                  </tr>
                ))}
              </Table>
              <div className="panel-f">
                <p className="src" style={{ margin: 0 }}>
                  {d.footnote}
                </p>
              </div>
            </>
          )}
        </Panel>
        <div className={over ? "drop over" : "drop"} data-drop={live ? "" : undefined} {...drop}>
          <Panel
            id="sources.inbox"
            title="Inbox"
            note={live ? (adding ? "add a read-only connection" : "Drop a file or paste text or a link") : "drop a file, paste a link, or let a coding agent push records"}
            panel={p((v) => v.panels.inbox)}
            isEmpty={(d) => !live && d.items.length === 0}
            empty="The inbox is empty. Drop a file into ~/Rehearsal/inbox."
          >
            {(d) => live && adding ? (
              <LiveSource key={kind} kind={kind} close={(message) => { add(false); setNote(message ?? null); }} />
            ) : live ? (
              <>
                <div className="inbox-import">
                  <p>Choose a text file, drop it here or paste a transcript. Select <b>record</b> if asked. Repeated speaker labels like “Maya: …” can suggest people. Pasting a public link fetches it once.</p>
                  <p><b>Export file</b> imports {exportsByName.join(", ")} directly. Only unrestricted sources keep a copy in the inbox folder.</p>
                  <div className="actions">
                    <label htmlFor="mail-addresses">Your email addresses</label>
                    <input id="mail-addresses" ref={email} type="email" multiple disabled={busy}
                      autoComplete="off" placeholder="you@example.com" aria-describedby="mail-hint" />
                    <span id="mail-hint">To identify mail you sent, enter your addresses separated by commas, then choose Export file and Add a source.</span>
                  </div>
                </div>
                {d.items.length > 0 && (
                  <div className="klist inbox-items">
                    {d.items.map((it) => (
                      <div key={it.id ?? it.name}>
                        <b>
                          {it.name} <span>{it.type}</span>
                        </b>
                        <small>{it.detail}</small>
                        <StateBadge badge={it.badge} />
                        {it.id && it.answers && <Answers id={it.id} name={it.name} a={it.answers} busy={busy} run={run} />}
                      </div>
                    ))}
                  </div>
                )}
              </>
            ) : (
              <div className="klist">
                {d.items.map((it) => (
                  <div key={it.name}>
                    <b>
                      {it.name} <span>{it.type}</span>
                    </b>
                    <small>{it.detail}</small>
                    <StateBadge badge={it.badge} />
                  </div>
                ))}
              </div>
            )}
          </Panel>
        </div>
        <details className="history" open={!live || params.get("model") === "set-up"}>
        <summary>Automated senders, storage, privacy and local model</summary>
        <div className="stack">
        <Panel id="sources.automated" title="Automated senders" panel={p((v) => v.panels.automated)}
          heading={(d) => ({ note: d.rows.length > 0 ? d.summary : undefined })}
          isEmpty={(d) => !live && d.rows.length === 0}
          empty="No record is marked automated. Mail with an Auto-Submitted, List-Id, List-Unsubscribe or Precedence: bulk header, a no-reply or bot sender, or a bot's chat message is marked as it arrives.">
          {(d) => <Automated d={d} live={live} busy={busy} run={run} />}
        </Panel>
        <div className="two">
          <Panel id="sources.home" title="Where data lives" panel={p((v) => v.panels.home)} isEmpty={(d) => d.figures.length === 0} empty="No data is stored yet.">
            {(d) => <Home d={d} live={live} say={setNote} />}
          </Panel>
          <Panel id="sources.never" title="Never read" panel={p((v) => v.panels.never)} isEmpty={(d) => d.items.length === 0} empty="Nothing is excluded. Every source reads only the scope listed above.">
            {(d) => <p style={{ fontSize: "var(--t-sm)", margin: 0 }}>{d.items.join(" · ")}</p>}
          </Panel>
        </div>
        {/* Rehearse links here; brought into view once the panels above have their height. */}
        {live && <LocalModel open={params.get("model") === "set-up" && vs.status === "ready"} />}
        </div>
        </details>
      </div>
    </Frame>
  );
}
