import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Frame } from "../../app/App";
import { Head } from "../../app/common";
import { Link } from "../../app/Link";
import { onChange, type ViewState } from "../../data/source";
import { Panel } from "../../parts/Panel";
import type { SettingLine, Series } from "../../view";

export type Base = { settings: SettingLine[] };
export type Choice = {
  choice: string;
  about: string;
  why: string;
  role: string;
  opens: { template: string; forecast: boolean; why_not?: string }[];
  not_forecast: string[];
  /** The person this choice asks, when the choices ask different people. */
  candidate?: { subject: string; asks: number; replied: number; held_back?: string };
};
export type Verdict = { shown: string; choice?: string; why: string };
export const percent = (value: number) => Math.round(value * 1000) / 10;
export const series = (n: number) => (1 + (n % 3)) as Series;
export const pretty = (s: string) =>
  s
    .split("/")
    .pop()!
    .replace(/@.*$/, "")
    .replace(/-v\d+$/, "")
    .replaceAll("_", " ");
export const sentence = (s: string) => s.charAt(0).toLocaleUpperCase() + s.slice(1);
/** Puts words in place of each id in a note. An estimate's name stays as written, even one like "km/h". */
export function worded(text: string, name: (id: string) => string, measure?: string | null) {
  const kept = measure ? measure.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + "|" : "";
  return text
    .replace(/^[Uu]ntested: /, "")
    .replace(new RegExp(kept + "\\b[\\w-]+\\/[\\w-]+", "g"), (found) => (found === measure ? found : name(found)));
}
export function pathSummary(text: string) {
  // Step names contain the participants followed by the pack's event ID.
  return text.replace(/([\w.-]+) ([\w-]+\/[\w-]+)/g, (_, who, what) => sentence(who) + " " + pretty(what));
}
export function fidelityReason(why: string) {
  if (why === "no model and prompt set are wired yet") return "Personal replies are unavailable because no model is connected";
  if (why.startsWith("failed the fidelity test")) return "Simulated replies were not reliable enough when checked against past messages";
  if (why.startsWith("passed the fidelity test")) return "Passed the check against past messages";
  return sentence(
    why
      .replace(" under the set-up in effect", "")
      .replace("not tested yet: needs more history: ", "More history needed for the check · ")
      .replaceAll("_", " "),
  );
}
export function rationale(c: Choice) {
  if (c.role === "do_nothing") return "This becomes your choice if you take no action by the deadline.";
  if (c.role === "ask_first") return "Check your assumptions before you decide.";
  if (c.why.startsWith("a move the pack lists for ")) {
    const trigger = c.why.slice("a move the pack lists for ".length);
    return trigger === "advisor/described" ? "Suggested for the situation you described." : "Suggested by " + pretty(trigger) + ".";
  }
  return sentence(c.why);
}
/** A date and time. The year is said only when it is not this year. */
export const date = (s: string) => {
  const d = new Date(s);
  const year = d.getFullYear() === new Date().getFullYear() ? undefined : "numeric";
  return d.toLocaleString(undefined, { year, month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
};
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
const SECONDS: Record<string, number> = { seconds: 1, minutes: 60, hours: 3600, days: 86400, weeks: 604800 };
/** Minutes up to an hour and a half, hours up to a day and a half, then days:
 * the same steps as `span_words` in crates/advisor/src/rehearse/timing.rs. */
function rounded(value: number, unit: string) {
  const s = Math.round(value * SECONDS[unit]);
  const [size, name] = s < 90 * 60 ? [60, "minute"] : s < 36 * 3600 ? [3600, "hour"] : [86400, "day"];
  const n = Math.max(1, Math.round(s / size));
  return { n, name, text: n + " " + name + (n === 1 ? "" : "s") };
}
/** An amount with its unit. A time is in words: "37 minutes", "about 6 hours". */
export function amount(value: number, unit: string) {
  if (!SECONDS[unit]) return number.format(value) + " " + unit;
  const { name, text } = rounded(value, unit);
  return name === "minute" ? text : "about " + text;
}
/** A range of amounts. A time is in words: "20 minutes to 17 hours". */
export function range(low: number, high: number, unit: string) {
  if (!SECONDS[unit]) return number.format(low) + "–" + number.format(high);
  const [a, b] = [rounded(low, unit), rounded(high, unit)];
  if (a.text === b.text) return amount(low, unit);
  return (a.name === b.name ? a.n : a.text) + " to " + b.text;
}
export const key = encodeURIComponent;

export async function request<T>(path: string, init: RequestInit): Promise<T> {
  const r = await fetch(path, { ...init, cache: "no-store", headers: { accept: "application/json", "Content-Type": "application/json" } });
  if (!r.ok) {
    const why = await r.json().catch(() => null);
    throw new Error(why?.error || "This request could not be completed (" + r.status + ").");
  }
  return r.json();
}

// Never restore a previous reply from history. Invalidation drops it immediately,
// including during a slow read. A new read supersedes every earlier response.
export function useRemote<T>(path: string, watch = false, pollWhile?: (data:T)=>boolean) {
  const [vs, set] = useState<ViewState<T>>({ status: "loading" });
  const [busy, mark] = useState(false);
  const [error, report] = useState("");
  const pending = useRef<AbortController | null>(null);
  const pollActive = useRef(true);
  const refresh = useCallback(
    (clear = false) => {
      pending.current?.abort();
      const controller = new AbortController();
      pending.current = controller;
      if (clear) set({ status: "loading" });
      request<T>(path, { signal: controller.signal })
        .then(
          (view) => {
            if (!controller.signal.aborted) {
              pollActive.current = pollWhile?.(view) ?? true;
              set({ status: "ready", view });
            }
          },
          (e) => {
            if (!controller.signal.aborted) set({ status: "failed", error: e.message });
          },
        )
        .finally(() => {
          if (pending.current === controller) pending.current = null;
        });
    },
    [path, pollWhile],
  );
  useEffect(() => {
    refresh(true);
    const stop = onChange((kind) => {
      // A scheduler tick emits one job event per task. A completed comparison
      // or stopped file reader still listens for actual changes and reconnects.
      if (kind === "job" && !pollActive.current) return;
      if (!watch || !document.hidden) refresh(watch);
    });
    const hide = () => {
      pending.current?.abort();
      pending.current = null;
      set({ status: "loading" });
    };
    const show = () => refresh(true);
    const visible = () => (document.hidden ? hide() : show());
    const poll = watch
      ? window.setInterval(() => {
          if (pollActive.current && !document.hidden && !pending.current) refresh();
        }, 2000)
      : undefined;
    if (watch) {
      window.addEventListener("pagehide", hide);
      window.addEventListener("pageshow", show);
      document.addEventListener("visibilitychange", visible);
    }
    return () => {
      stop();
      pending.current?.abort();
      window.clearInterval(poll);
      window.removeEventListener("pagehide", hide);
      window.removeEventListener("pageshow", show);
      document.removeEventListener("visibilitychange", visible);
    };
  }, [refresh, watch]);
  async function post<R = object>(url: string, body: unknown = {}, reload = true) {
    if (busy) return;
    mark(true);
    report("");
    try {
      const answer = await request<R>(url, { method: "POST", body: JSON.stringify(body) });
      if (reload) refresh(watch);
      return answer;
    } catch (e) {
      report(e instanceof Error ? e.message : String(e));
      if (watch) refresh(true);
    } finally {
      mark(false);
    }
  }
  return {
    vs,
    data: vs.status === "ready" ? vs.view : undefined,
    post,
    busy,
    refresh,
    notice: error ? (
      <p role="alert" className="caveat">
        {error}
      </p>
    ) : null,
  };
}

export function Screen<T extends Base>({
  vs,
  title,
  summary,
  actions,
  children,
  notice,
}: {
  vs: ViewState<T>;
  title: string;
  summary?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  notice: ReactNode;
}) {
  return (
    <Frame vs={vs} title={title} settings={vs.status === "ready" ? vs.view.settings : undefined}>
      <div className="decision-screen">
        <Head title={title} summary={vs.status === "ready" ? summary : vs.status === "loading" ? "Loading…" : vs.error} actions={actions} />
        {notice}
        {vs.status === "failed" ? <Link href="/today">Return to Today</Link> : children}
      </div>
    </Frame>
  );
}
export function Section({
  id,
  title,
  note,
  empty,
  children,
  bare = false,
  flush = false,
}: {
  id: string;
  title: string;
  note?: ReactNode;
  empty?: string;
  children: ReactNode;
  bare?: boolean;
  flush?: boolean;
}) {
  return (
    <Panel
      id={id}
      title={title}
      panel={{ status: "ready", data: true }}
      note={note}
      bare={bare}
      flush={flush}
      className={bare ? "stack" : ""}
      isEmpty={() => !!empty}
      empty={empty ?? ""}
    >
      {() => children}
    </Panel>
  );
}
/** A set of choices can be valid even when its questions cannot be ranked together. */
export function simulationNote(why: string) {
  return why.includes("no question with outcomes is opened by every choice")
    ? "These choices have no shared outcome the simulator can rank. You can still review them and record your decision."
    : why;
}

export function Pick({ verdict, choices }: { verdict?: Verdict; choices: Choice[] }) {
  if (!verdict) return <span>Waiting for simulation results.</span>;
  const picked = choices.find((c) => c.choice === verdict.choice);
  const reason =
    verdict.why === "no scored record under this set-up yet"
      ? "There are no past results to check this forecast against yet. You can still compare the options."
      : verdict.why === "the choices' 80% intervals overlap"
        ? "The results are too close to call. The estimated ranges overlap."
        : verdict.why;
  return (
    <>
      <b>{picked ? "Pick · " + sentence(picked.about) : verdict.shown === "held_back" ? "Recommendation held back" : "No recommendation"}</b> ·{" "}
      {simulationNote(reason)}
    </>
  );
}
export function rehearsal(person: string, id: string) {
  return "/chat/" + key(person) + "?id=" + key(id);
}
export function practise(person: string, id: string, c: Choice) {
  return "/chat/" + key(person) + "?" + new URLSearchParams({ situation: id, choice: c.choice });
}
