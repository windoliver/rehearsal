// The one place the screens get their data. Built alone (package 1.5), every view model
// is a fixture file under /fixtures. Served by the app's own server (package 2.4), the
// page carries <meta name="rehearsal-data" content="live">: each view model is read from
// /view/<name>, and is read again when the server's event stream says something changed,
// or that something may have been missed. The page also names the views the server
// fills, <meta name="rehearsal-views" content="ledger sources">: a screen whose view is
// not among them is not asked for.
import { useEffect, useState } from "react";
import type { Panel } from "../view";

export type ViewState<V> = { status: "loading" } | { status: "failed"; error: string } | { status: "ready"; view: V };

/** Whether the page was served by the app's server, which fills the views from the store. */
export function isLive(): boolean {
  return typeof document !== "undefined" && document.querySelector('meta[name="rehearsal-data"]')?.getAttribute("content") === "live";
}

/** Whether there is a view model to read for `view`. Built alone, every view has its
 * fixture. Served by the app's server, only the views the page names. */
export function served(view: string): boolean {
  if (!isLive()) return true;
  const names = document.querySelector('meta[name="rehearsal-views"]')?.getAttribute("content") ?? "";
  return names.split(/\s+/).includes(view);
}

/** The events after which a view may read differently: records in, scope, settings, jobs, erasure and exports. */
const CHANGES = ["situations", "delivery", "fidelity", "commitments", "intake", "sync", "add", "ingest", "scope", "drop", "job", "settings", "inbox", "privacy"];
/**
 * The events after which a view may have missed a change: `hello`, sent each time the
 * stream connects or reconnects, because changes made before then were never sent to
 * it; and `lagged`, sent when the stream fell behind and skipped events.
 */
const MISSED = ["hello", "lagged"];

const changed = new Set<(kind: string) => void>();
let stream: EventSource | null = null;

function connect(): EventSource | null {
  if (!stream && typeof EventSource !== "undefined") {
    stream = new EventSource("/events");
    for (const kind of [...CHANGES, ...MISSED]) stream.addEventListener(kind, () => changed.forEach((g) => g(kind)));
  }
  return stream;
}

/** Call `f` whenever the server says something changed or may have been missed. Returns how to stop. */
export function onChange(f: (kind: string) => void): () => void {
  connect();
  changed.add(f);
  return () => {
    changed.delete(f);
  };
}

/** Call `f` on each event of one kind that changes no view, such as the Claude panel's
 * `agent`, and whenever events may have been missed. Returns how to stop. */
export function onEvent(kind: string, f: () => void): () => void {
  const s = connect();
  if (!s) return () => {};
  const kinds = [kind, ...MISSED];
  for (const k of kinds) s.addEventListener(k, f);
  return () => {
    for (const k of kinds) s.removeEventListener(k, f);
  };
}

/** Which fixture to show: ?fixture=empty, loading, failed, or another named variant. */
export function variant(search = window.location.search): string {
  const v = new URLSearchParams(search).get("fixture");
  return v && /^[\w-]+$/.test(v) ? v : "filled";
}

export function viewUrl(view: string, key: string | undefined, which: string, live = isLive()): string {
  if (live) return key ? `/view/${view}/${encodeURIComponent(key)}` : `/view/${view}`;
  return key ? `/fixtures/${view}/${key}.${which}.json` : `/fixtures/${view}/${which}.json`;
}

/** The link to one line of settings.toml. */
export function settingsHref(line: number, live = isLive()): string {
  return live ? `/settings.toml#L${line}` : `/fixtures/settings.toml#L${line}`;
}

export async function loadView<V>(view: string, key?: string, which = variant()): Promise<V> {
  const res = await fetch(viewUrl(view, key, which), { headers: { accept: "application/json" } });
  if (!res.ok) {
    const said = await res.json().then(
      (b: { error?: unknown }) => (typeof b?.error === "string" ? b.error : null),
      () => null,
    );
    throw new Error(said ? `${said[0].toUpperCase()}${said.slice(1)}.` : `The view model was not found: ${res.status} ${res.statusText || "error"}.`);
  }
  return (await res.json()) as V;
}

/**
 * The view model `view`, read when `wanted`; unwanted, nothing is asked and it stays
 * loading. A paged view can anchor its next live read to the last response.
 */
export function useView<V>(view: string, key?: string, which = variant(), query?: (last?: V) => string, wanted = true): ViewState<V> {
  const [state, setState] = useState<ViewState<V>>({ status: "loading" });
  useEffect(() => {
    if (!wanted) return;
    let current = true;
    // One read at a time. A change while one is out asks for one more after it, however
    // many changes came, so a burst costs at most two reads and ends on the latest. A
    // failure is shown only if no read follows it.
    let reading = false;
    let again = false;
    let last: V | undefined;
    const read = () => {
      if (reading) {
        again = true;
        return;
      }
      reading = true;
      again = false;
      const suffix = isLive() && query ? query(last) : "";
      loadView<V>(view + suffix, key, which)
        .then(
          (v) => {
            if (!current) return;
            last = v;
            setState({ status: "ready", view: v });
          },
          (e: unknown) => current && !again && setState({ status: "failed", error: e instanceof Error ? e.message : String(e) }),
        )
        .finally(() => {
          reading = false;
          if (current && again) read();
        });
    };
    // Keep the table and focused paging control mounted during page changes.
    if (!query) setState({ status: "loading" });
    read();
    // Read again when the server says something changed or may have been missed,
    // keeping what is shown until the new view arrives. Once the view is gone, it reads
    // no more.
    const stop = isLive() ? onChange(read) : () => {};
    return () => {
      current = false;
      stop();
    };
  }, [view, key, which, query, wanted]);
  return state;
}

/** One panel of a view, or the view's own loading or failed state. */
export function pick<V, T>(vs: ViewState<V>, f: (v: V) => Panel<T>): Panel<T> {
  if (vs.status === "loading") return { status: "loading" };
  if (vs.status === "failed") return { status: "failed", error: vs.error };
  return f(vs.view);
}
