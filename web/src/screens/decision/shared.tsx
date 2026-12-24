import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Frame } from "../../app/App";
import { Head } from "../../app/common";
import { Link } from "../../app/Link";
import { onChange, type ViewState } from "../../data/source";
import { Panel } from "../../parts/Panel";
import { date as when } from "../../time";
import type { SettingLine, Series } from "../../view";

export type Base = { settings: SettingLine[] };
export type Choice = {
  choice: string;
  about: string;
  /** Your words for it, when the decision you described named it as an option. */
  said?: string;
  why: string;
  role: string;
  opens: { template: string; forecast: boolean; why_not?: string }[];
  not_forecast: string[];
  /** The person this choice asks, when the choices ask different people. */
  candidate?: { subject: string; asks: number; replied: number; held_back?: string };
  /** How hard it is to take back, when its pack says (issue 255). The ranking does not read it. */
  undo?: "easy" | "hard";
};
export type Verdict = { shown: string; choice?: string; why: string };
export const percent = (value: number) => Math.round(value * 1000) / 10;
/** Compare draws two to four choices, each in its own colour. */
export const series = (n: number) => (1 + (n % 4)) as Series;
export const pretty = (s: string) =>
  s
    .split("/")
    .pop()!
    .replace(/@.*$/, "")
    .replace(/-v\d+$/, "")
    .replaceAll("_", " ");
export const sentence = (s: string) => s.charAt(0).toLocaleUpperCase() + s.slice(1);
/** A note from the server, such as what would change the ranking, as a whole sentence. */
export const said = (s: string) => sentence(s) + (/[.!?]$/.test(s) ? "" : ".");
/** Puts words in place of each id in a note. An estimate's name stays as written, even one like "km/h". */
export function worded(text: string, name: (id: string) => string, measure?: string | null) {
  const kept = measure ? measure.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + "|" : "";
  return text
    .replace(/^[Uu]ntested: /, "")
    .replace(new RegExp(kept + "\\b[\\w-]+\\/[\\w-]+", "g"), (found) => (found === measure ? found : name(found)));
}
export function pathSummary(text: string, names: Record<string, string> = {}) {
  // Step names contain the participants followed by the pack's event ID.
  return text.replace(/([\w.-]+(?:, [\w.-]+)*) ([\w-]+\/[\w-]+)/g, (_, who: string, what: string) =>
    who.split(", ").map(id => Object.hasOwn(names, id) ? names[id] : sentence(id)).join(", ") + " " + pretty(what)
  );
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
/** The replies the check has counted, and why they are held back. With no model nothing has counted them. */
export const repliesChecked = ({ replies, why }: { replies: number; why: string }) =>
  (replies ? replies.toLocaleString("en") + (replies === 1 ? " reply · " : " replies · ") : "") + fidelityReason(why);
export function rationale(c: Choice) {
  if (c.role === "do_nothing") return "This becomes your choice if you take no action by the deadline.";
  if (c.role === "ask_first") return "Check your assumptions before you decide.";
  // That a pack lists a choice for this kind of decision says nothing about it.
  return c.why.startsWith("a move the pack lists for ") ? "" : sentence(c.why);
}
export { date } from "../../time";

/** An item's date, said as read from the message when an ask named it (issue 264); none when it has no date. */
export const due = (i: { due?: string | null; due_from_text?: boolean }) =>
  i.due ? "Due " + when(i.due) + (i.due_from_text ? ", read from the message" : "") : undefined;

const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
// Keep subunits on delivery times and interval endpoints. Rounding both
// endpoints to the same hour could hide a spread the simulation actually saw.
const SECONDS: Record<string, number> = {
  second: 1, seconds: 1, minute: 60, minutes: 60, hour: 3600, hours: 3600,
  day: 86400, days: 86400, week: 604800, weeks: 604800,
};
/** Whether `amount` and `range` write this unit in words. */
export const isTime = (unit: string) => Object.hasOwn(SECONDS, unit);
const count = (n: number, unit: string) => n + " " + unit + (n === 1 ? "" : "s");
export function duration(value: number, unit: string) {
  const days = SECONDS[unit] >= 86400;
  const scale = days ? 24 : 60;
  const total = Math.round(Math.abs(value) * SECONDS[unit] / (days ? 3600 : 60));
  const major = Math.floor(total / scale), minor = total % scale;
  if (!total && value !== 0) return days ? "under an hour" : "under a minute";
  const parts = [];
  if (major) parts.push(count(major, days ? "day" : "hour"));
  if (minor || !major) parts.push(count(minor, days ? "hour" : "minute"));
  return (value < 0 ? "−" : "") + parts.join(" ");
}

/** Reply medians follow span_words in advisor so practice and Compare agree. `amount` and
 * `range` have twins for the server and the terminal: `amount_words` and `range_words` in
 * crates/advisor/src/rehearse/timing.rs. Change them together. */
export function amount(value: number, unit: string) {
  if (!isTime(unit)) return number.format(value) + " " + unit;
  if (SECONDS[unit] >= 86400 || value < 0) return duration(value, unit);
  const s = Math.round(value * SECONDS[unit]);
  if (s < 90 * 60) return count(Math.max(1, Math.round(s / 60)), "minute");
  return "about " + (s < 36 * 3600 ? count(Math.round(s / 3600), "hour") : count(Math.round(s / 86400), "day"));
}

export function range(low: number, high: number, unit: string) {
  if (!isTime(unit)) return number.format(low) + "–" + number.format(high);
  const a = duration(low, unit), b = duration(high, unit);
  if (a === b) return a;
  const shared = /^(\d+) (\w+)$/.exec(a);
  return (shared && b.endsWith(" " + shared[2]) && b.split(" ").length === 2 ? shared[1] : a) + " to " + b;
}
/** How far one choice leads another: "1 point", "2 points". */
export const gapWords = (gap: number) => count(Number(percent(gap)), "point");
export const key = encodeURIComponent;

export async function request<T>(path: string, init: RequestInit): Promise<T> {
  const r = await fetch(path, { ...init, cache: "no-store", headers: { accept: "application/json", "Content-Type": "application/json" } });
  if (!r.ok) {
    const why = await r.json().catch(() => null);
    throw new Error(why?.error || "This request could not be completed (" + r.status + ").");
  }
  return r.json();
}

// Never restore a previous reply from history. A new path, a page shown again and, on a
// watched view, your own change drop it immediately, including during a slow read. A
// change the server announces keeps what is shown until the new read lands, so parts the
// reader opened stay open. A new read supersedes every earlier response.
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
      if (!watch || !document.hidden) refresh();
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
/** What a part says before its answer is in, or in place of one that could not be read. */
export const Unread = ({ vs }: { vs: ViewState<unknown> }) => <p>{vs.status === "failed" ? vs.error : "Loading…"}</p>;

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
    : why.includes("no candidate has a record of their own")
      ? "Not ranked. No ask of yours to any of them has had time for a reply yet. Go by who knows more about it."
      : why;
}

/** Whether a comparison has a lead. A wide gap can rest on too few asks to be one, so it is not called close. */
export const leadWord = (order: { low: number; rates?: boolean }) =>
  order.low > 0 ? "Clear lead" : order.rates ? "No clear lead" : "Too close to call";

export function verdictReason(why: string) {
  const reason =
    why === "no scored record under this set-up yet"
      ? "There are no past results to check this forecast against yet. You can still compare the options."
      : why === "the choices' 80% intervals overlap"
        ? "The results are too close to call. The estimated ranges overlap."
        : why;
  return simulationNote(reason);
}

// A completed job can be read before the advisor publishes its verdict.
// Explain known limits without choosing a winner or running a second gate.
export function missingVerdict(scored?: number) {
  if (scored === 0) return verdictReason("no scored record under this set-up yet");
  return "The recommendation check has no saved result yet. A simulated lead alone is insufficient.";
}

export function Pick({ verdict, choices, complete, scored }: {
  verdict?: Verdict; choices: Choice[]; complete?: boolean; scored?: number;
}) {
  if (!verdict) return <span>{complete ? "No recommendation. " + missingVerdict(scored) : "Waiting for simulation results."}</span>;
  const picked = choices.find((c) => c.choice === verdict.choice);
  return (
    <>
      <b>{picked ? "Pick · " + sentence(picked.said ?? picked.about) : verdict.shown === "held_back" ? "Recommendation held back" : "No recommendation"}</b> ·{" "}
      {verdictReason(verdict.why)}
    </>
  );
}
export function rehearsal(person: string, id: string) {
  return "/chat/" + key(person) + "?id=" + key(id);
}
export function practise(person: string, id: string, c: Choice) {
  return "/chat/" + key(person) + "?" + new URLSearchParams({ situation: id, choice: c.choice });
}
