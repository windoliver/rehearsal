import { useEffect, useState } from "react";
import { request, Section } from "./decision/shared";

/** What `local-model.json` allows now, as `GET /local-model` reads it. */
export type LocalModelState =
  | { state: "off" }
  | { state: "on"; model: string; port: number; allow_records: boolean; evaluate_voice: boolean }
  | { state: "invalid"; error: string };
type Found = { port: number; models: string[] };

/** Local chat servers people already run, at the port each listens on by default. */
const KNOWN: Record<number, string> = { 11434: "Ollama", 1234: "LM Studio", 8080: "llama.cpp" };

/** Where Rehearse sends you to set one up. */
export const SET_UP = "/sources?model=set-up";

const get = <T,>(path: string) => request<T>(path, { method: "GET" });
const send = <T,>(path: string, body: object) => request<T>(path, { method: "POST", body: JSON.stringify(body) });

function stateLine(s: LocalModelState) {
  if (s.state === "off") return "Off. Rehearse is timing practice only: it shows when someone usually replies and writes no reply or draft.";
  if (s.state === "invalid") return "local-model.json cannot be used: " + s.error + " Saving a model here replaces it.";
  return (
    "On · " + s.model + ", port " + s.port + ". " +
    (s.allow_records ? "Reads your records for suggested drafts." : "Does not read your records, so Rehearse suggests no draft.") +
    (s.evaluate_voice ? " Checks simulated replies against past messages." : "")
  );
}

/**
 * Issue 269: find a model server already running on this machine and write
 * `local-model.json` for it, with the same two opt-ins a file written by hand has. Nothing
 * is installed or started, and finding a server sends it no prompt.
 */
export function LocalModel({ open }: { open: boolean }) {
  const [now, set] = useState<LocalModelState>();
  const [found, setFound] = useState<Found[]>();
  const [port, setPort] = useState("");
  const [picked, pick] = useState<{ port: number; model: string }>();
  const [records, allowRecords] = useState(false);
  const [voice, allowVoice] = useState(false);
  const [busy, mark] = useState(false);
  const [note, say] = useState("");
  const show = (s: LocalModelState) => {
    set(s);
    if (s.state !== "on") return;
    setFound((list) => list ?? [{ port: s.port, models: [s.model] }]);
    pick({ port: s.port, model: s.model });
    allowRecords(s.allow_records);
    allowVoice(s.evaluate_voice);
  };
  useEffect(() => {
    get<LocalModelState>("/local-model").then(show, (e: Error) => say(e.message));
  }, []);
  useEffect(() => {
    if (open) document.querySelector('[data-panel="sources.model"]')?.scrollIntoView({ block: "start" });
  }, [open]);
  async function act(work: () => Promise<string>) {
    mark(true);
    say("");
    try {
      say(await work());
    } catch (e) {
      say(e instanceof Error ? e.message : String(e));
    } finally {
      mark(false);
    }
  }
  const find = () =>
    act(async () => {
      const typed = Number(port);
      const ports = [...Object.keys(KNOWN).map(Number), ...(Number.isInteger(typed) && typed > 0 && typed < 65536 ? [typed] : [])];
      const { found } = await get<{ found: Found[] }>("/local-model/found?ports=" + [...new Set(ports)].join(","));
      setFound(found);
      if (picked && !found.some((f) => f.port === picked.port && f.models.includes(picked.model))) pick(undefined);
      if (found.length === 0) {
        return "No model server answered on this machine. Install a local model app such as Ollama or LM Studio, load a model and start its server, then choose Find a model again. If it listens on another port, enter that port first.";
      }
      return "";
    });
  const save = () =>
    act(async () => {
      if (!picked) return "Choose a model first.";
      const saved = await send<LocalModelState>("/local-model", { ...picked, allow_records: records, evaluate_voice: records && voice });
      show(saved);
      return records ? "Saved. Rehearse can now suggest a draft." : "Saved. Rehearse still suggests no draft until the model may read your records.";
    });
  const off = () =>
    act(async () => {
      show(await send<LocalModelState>("/local-model/off", {}));
      setFound(undefined);
      pick(undefined);
      return "Turned off. Nothing reads your records with a model now.";
    });
  return (
    <Section id="sources.model" title="Local model" note="Optional">
      <div className="interview live-source">
        <p role="status">{now ? stateLine(now) : "Loading…"}</p>
        <p className="src">
          A model that runs on this machine lets Rehearse suggest a draft and, once a person passes the check, show simulated replies. Rehearsal does
          not install or start one. Finding one only reads its list of models.
        </p>
        <div className="actions">
          <label>
            Another port
            <input inputMode="numeric" pattern="[0-9]*" maxLength={5} value={port} disabled={busy} placeholder="e.g. 8000"
              onChange={(e) => setPort(e.target.value.replace(/\D/g, ""))} />
          </label>
          <button className="btn" type="button" disabled={busy} onClick={find}>
            Find a model
          </button>
          {now?.state === "on" && (
            <button className="btn" type="button" disabled={busy} onClick={off}>
              Turn off
            </button>
          )}
        </div>
        {!!found?.length && (
          <form onSubmit={(e) => { e.preventDefault(); void save(); }} aria-label="Use a local model">
            <fieldset className="interview-fields" disabled={busy}>
              <legend>Model</legend>
              {found.flatMap((f) =>
                f.models.map((model) => (
                  <label className="check" key={f.port + " " + model}>
                    <input type="radio" name="model" checked={picked?.port === f.port && picked.model === model}
                      onChange={() => pick({ port: f.port, model })} />
                    {model} · {KNOWN[f.port] ? KNOWN[f.port] + ", port " : "port "}{f.port}
                  </label>
                )),
              )}
            </fieldset>
            <label className="check">
              <input type="checkbox" checked={records} disabled={busy}
                onChange={(e) => { allowRecords(e.target.checked); if (!e.target.checked) allowVoice(false); }} />
              Let it read my records
            </label>
            <p className="src">
              Suggested drafts in Rehearse, and drafts of the people, projects and teams your records name, including work records. Use only a model
              that keeps your data on this machine.
            </p>
            <label className="check">
              <input type="checkbox" checked={voice} disabled={busy || !records} onChange={(e) => allowVoice(e.target.checked)} />
              Check replies against past messages
            </label>
            <p className="src">Simulated replies in Rehearse, for a person who passes the check. Needs your records and can take thousands of model calls.</p>
            <div className="actions">
              <button className="btn" disabled={busy || !picked}>
                Use this model
              </button>
            </div>
          </form>
        )}
        {note && <p role="status" className="intake-note">{note}</p>}
      </div>
    </Section>
  );
}
