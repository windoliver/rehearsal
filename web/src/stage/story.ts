/// <reference types="vite/client" />
/// <reference lib="es2023.intl" />
import type { Comparison } from "../screens/decision/Compare";
import type { LedgerRow, Said } from "../view";
import { date, plain } from "../time";
import { countedIn, startsFrom } from "../view/estimate";
import { isTime, missingVerdict, percent, pretty, range, sentence, verdictReason } from "../screens/decision/shared";

export const names = {
  record: "Record",
  options: "Options",
  rehearsal: "Rehearsal",
  comparison: "Comparison",
  assumption: "Assumption",
  choice: "Choice",
  real: "Real life",
  score: "Score",
};
export type SceneKind = keyof typeof names;
export type Skin = "kingdom" | "office";
export type Expression = "neutral" | "yes" | "no" | "waiting" | "unknown";
const props = ["bird", "letter", "lantern", "clock", "table"] as const;
type Prop = (typeof props)[number];
export type Bar = { label: string; share: number; low: number; high: number; n: number };
export type Scene = {
  kind: SceneKind;
  title: string;
  caption: string;
  simulated: boolean;
  bars?: Bar[];
  left?: string;
  right?: string;
  expression?: Expression;
  prop?: Prop;
};
export type Story = { source: string; initials: string; scenes: Scene[]; skin: Skin };
export type Plan = { version: 1; revision: string; scenes: SceneKind[]; skin: Skin };
type Pack = { defaultSkin: Skin; scenes: SceneKind[]; props: Record<string, Prop> };
// Packs opt in at build time. Their files can only choose built-in pictures and scene IDs.
const packs = import.meta.glob<Pack>("../../../packs/*/storyboard.json", { eager: true, import: "default" });
const order: SceneKind[] = ["record", "options", "rehearsal", "comparison", "assumption", "choice"];
const skinOK = (s: unknown): s is Skin => s === "kingdom" || s === "office";
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const allowed = (sequence: SceneKind[]) => same(sequence, order) || same(sequence, order.slice(1));
const pct = (p: number) => percent(p) + "%";
export const interval = (b: Bar) => pct(b.low) + "–" + pct(b.high);
// Pass exact decimal strings straight to Intl. Converting through Number can
// change a balance by a cent or more. The ledger and CSV keep full precision.
const usd = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
const dollars = (value: string) => usd.format(value as `${number}`);

export function formatSaid(s: Said) {
  if (s.shape === "outcomes") return s.p + "%";
  if (s.shape === "decimal" && s.unit === "USD") {
    const lo = dollars(s.lo), hi = dollars(s.hi);
    return lo === hi ? lo : lo + " to " + hi;
  }
  if (s.shape === "number" && isTime(s.unit)) return range(s.lo, s.hi, s.unit);
  return (s.lo === s.hi ? s.lo : s.lo + " to " + s.hi) + " " + s.unit;
}

/** Settled amounts and the amount inside a baseline label include their unit. */
export function ledgerValue(s: Said, text: string) {
  if (s.shape !== "decimal" || s.unit !== "USD") return text;
  return text.replace(/(^|\s)(-?\d+(?:\.\d+)?) USD\b/g, (_, space, amount) => space + dollars(amount));
}

export function comparisonStory(v: Comparison, explore?: string): Story | null {
  const s = v.shown;
  if (
    !s ||
    v.withheld ||
    !v.job ||
    v.progress?.state !== "done" ||
    v.progress.partial ||
    v.progress.runs.failed ||
    s.choices.length < 2 ||
    s.choices.length > 4 ||
    s.choices.length !== v.choices.length
  )
    return null;
  const key = s.lead.question.split("/")[0];
  const pack = packs["../../../packs/" + key + "/storyboard.json"];
  if (!pack || !skinOK(pack.defaultSkin) || !allowed(pack.scenes) || !pack.props) return null;
  const labels = new Map(v.choices.map((c) => [c.choice, sentence(c.said ?? c.about)]));
  const bars: Bar[] = [];
  for (const c of s.choices) {
    const label = labels.get(c.choice);
    const { share, low, high } = c.lead;
    if (
      !label ||
      !props.includes(pack.props[c.choice]) ||
      !c.done ||
      c.failed ||
      ![share, low, high].every((p) => Number.isFinite(p) && p >= 0 && p <= 1) ||
      low > high
    )
      return null;
    bars.push({ label, share, low, high, n: c.done });
  }
  const index = explore ? s.choices.findIndex((c) => c.choice === explore) : 0;
  if (index < 0) return null;
  const selected = s.choices[index];
  const prop = pack.props[selected.choice];
  const bar = bars[index];
  const basis = v.basis?.classes?.join(", ") || "simulation";
  const question =
    sentence(v.questionText?.[s.lead.question] || pretty(s.lead.question)) + " · " + pretty(s.lead.outcome);
  // One stated chance alone decides every figure: your starting estimate, or their own
  // answers to you, worked out (#267).
  const worked = s.choices.every((c) => c.lead.stated);
  const measure =
    (worked
      ? s.anchor?.scored ? "Adjusted starting estimate" : sentence(startsFrom(countedIn(s.choices)))
      : s.anchor?.scored ? "Adjusted share" : "Share of runs") +
    " · " + basis + " · 80% interval";
  const choice = v.taken?.choice && labels.get(v.taken.choice);
  const pick = v.verdict?.shown === "recommended" && v.verdict.choice && labels.get(v.verdict.choice);
  const status = choice
    ? v.taken?.by === "deadline"
      ? "Default at deadline"
      : v.taken?.by === "message"
        ? "Matched from message"
        : "Your choice"
    : pick
      ? "Recommendation"
      : v.verdict?.shown === "held_back"
        ? "Recommendation held back"
        : "No recommendation";
  const tie = s.order?.identical
    ? "The two leading choices scored the same in all " + s.order.pairs + " paired runs."
    : "";
  const reason =
    [tie, v.verdict ? verdictReason(v.verdict.why) : missingVerdict(v.record?.scored)].filter(Boolean).join(" ");
  const scenes: Scene[] = [
    { kind: "record", title: v.text, caption: "Decision · " + question, simulated: false },
    {
      kind: "options",
      title: "Options for this decision",
      caption: "These are alternatives. Nothing is sent.",
      bars,
      simulated: false,
    },
    {
      kind: "rehearsal",
      title: bar.label,
      caption: question + " · " + pct(bar.share) + " · " + measure + " " + interval(bar) + " · " + bar.n + " runs",
      prop,
      simulated: true,
      expression: "waiting",
    },
    { kind: "comparison", title: question, caption: measure, bars, simulated: true },
    {
      kind: "assumption",
      title: "What the model assumes",
      caption: v.basis?.sharedReply
        ? "Both ways of asking use the same reply model. A reply can still be a refusal."
        : "The starting conditions and rules hold for this period. Basis · " + basis + ".",
      simulated: true,
      expression: "unknown",
    },
    { kind: "choice", title: status, caption: choice || (pick ? pick + " · " + reason : reason), simulated: !choice },
  ];
  const initials = (v.subjectName || (/^[a-z]+(-[a-z]+)?$/i.test(v.subject) ? v.subject.replace("-", " ") : ""))
    .trim()
    .split(/\s+/)
    .slice(0, 2)
    .map((w) => Array.from(w)[0])
    .join("")
    .toUpperCase();
  return {
    source: JSON.stringify([v.id, v.job, selected.choice, s.lead]),
    initials: initials || "?",
    skin: pack.defaultSkin,
    scenes: scenes.filter((scene) => pack.scenes.includes(scene.kind)),
  };
}

export function ledgerStory(row: LedgerRow): Story | null {
  if (row.result === "void" || row.result === "open" || row.superseded || !row.score) return null;
  const forecast = formatSaid(row.said);
  const result = ledgerValue(row.said, row.outcome);
  const expression =
    row.result === "yes" || row.result === "no" ? row.result : row.result === "silent" ? "waiting" : "neutral";
  const scenes: Scene[] = [
    {
      kind: "record",
      title: row.text,
      caption: "Due · " + date(row.due) + (row.context ? " · " + row.context : ""),
      simulated: false,
    },
    { kind: "rehearsal", title: "Forecast · " + forecast, caption: row.text, simulated: true, prop: "clock" },
    {
      kind: "real",
      title: row.correction ? "Corrected outcome" : "What happened",
      caption: result + (row.outcomeNote ? " · " + plain(row.outcomeNote) : ""),
      left: forecast,
      right: result,
      simulated: false,
      expression,
    },
    {
      kind: "score",
      title: "Score · " + ledgerValue(row.said, row.score),
      caption:
        [row.baseline && ledgerValue(row.said, row.baseline), row.changed].filter((x) => x && x !== "none").join(" · ") || "Recorded outcome · " + result,
      simulated: false,
    },
  ];
  return { source: row.rowKey || row.text, initials: "", scenes, skin: "kingdom" };
}

// No names, messages or supplied narrative are carried in a storyboard.
export async function planFor(story: Story): Promise<Plan> {
  const bytes = new TextEncoder().encode(JSON.stringify(story));
  const hash = await crypto.subtle.digest("SHA-256", bytes);
  const revision = Array.from(new Uint8Array(hash), (n) => n.toString(16).padStart(2, "0")).join("");
  return { version: 1, revision, scenes: story.scenes.map((s) => s.kind), skin: story.skin };
}

export function resolvePlan(story: Story, expected: Plan, input: unknown): Story {
  const p = input as Plan;
  // Only an opening context scene can be omitted. Preserve the comparison,
  // caveats, verdict and the complete forecast/outcome pair in the given order.
  if (
    !p ||
    !same(Object.keys(p).sort(), ["revision", "scenes", "skin", "version"]) ||
    p.version !== 1 ||
    p.revision !== expected.revision ||
    !skinOK(p.skin) ||
    !(same(p.scenes, expected.scenes) || (same(expected.scenes, order) && same(p.scenes, order.slice(1))))
  )
    throw Error("Storyboard does not match this result.");
  return { ...story, skin: p.skin, scenes: story.scenes.filter((s) => p.scenes.includes(s.kind)) };
}
