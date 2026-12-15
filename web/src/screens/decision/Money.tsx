// Compare · the money view on live data (package 5.2): the mock-up's paths panels, drawn
// from `/view/compare/{situation}/money`. The server sends every amount as an exact decimal
// string; they become numbers here only to be drawn and printed.
import type { ComparePathsView, Item } from "../../view";
import { currencyFormat } from "../../parts/money";
import { Reasoning } from "../../parts/Reasoning";
import { PathsScreen } from "../Compare";
import { percent, sentence, series } from "./shared";

type Path = {
  choice: string;
  about: string;
  question_only?: boolean;
  role: "move" | "ask_first" | "do_nothing";
  low: string[];
  median: string[];
  high: string[];
  under_floor: number;
};

export type Money = {
  decision: "paths" | "outcomes";
  title?: string;
  unit?: string | null;
  months: number;
  paths: number;
  balance?: { amount: string; at?: string | null; stale?: boolean };
  floor?: string | null;
  flow?: { low?: string | null; median?: string | null; high?: string | null; grounding: string } | null;
  cut?: string | null;
  choices: Path[];
  why?: string;
};

function amounts(unit: string | null | undefined) {
  const plain = new Intl.NumberFormat(undefined, { maximumFractionDigits: 0 });
  const write = unit ? currencyFormat(unit, true) : (s: string | number) => plain.format(Number(s));
  return (s: string | number | null | undefined) => (s == null ? "" : write(s));
}

const day = (at: string) =>
  new Date(at).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });

/** The money view as the mock-up's view model. */
export function toPaths(m: Money): ComparePathsView {
  const money = amounts(m.unit);
  const N = m.months;
  const all = m.choices.flatMap((c) => [...c.low, ...c.high].map(Number));
  const floor = m.floor == null ? undefined : Number(m.floor);
  const top = Math.max(...all, floor ?? 0);
  const bottom = Math.min(0, ...all);
  const labels = m.choices.map((c) => sentence(c.about));
  const nothing = m.choices.find((c) => c.role === "do_nothing");
  const end = (c: Path) => Number(c.median[N]);
  const worst = Math.max(...m.choices.map((c) => c.under_floor));
  const moves: Item[] = nothing
    ? m.choices
        .filter((c) => c !== nothing)
        .map((c) => {
          if (c.question_only) {
            return {
              title: sentence(c.about),
              detail: ["Asking has no modeled effect on cash flow. It uses the same monthly draws as doing nothing."],
            };
          }
          const gap = end(c) - end(nothing);
          const floorText =
            floor === undefined
              ? "."
              : `. Under your floor in ${percent(c.under_floor)}% of paths against ${percent(nothing.under_floor)}%.`;
          return {
            title: sentence(c.about),
            detail: [
              `Month ${N} median ${gap >= 0 ? "higher" : "lower"} by ${money(Math.abs(gap))} than doing nothing${floorText}`,
            ],
          };
        })
    : [];
  const at = m.balance?.at;
  const ready = <T,>(data: T) => ({ status: "ready" as const, data });
  return {
    screen: "compare",
    decision: "paths",
    title: m.title ?? "",
    settings: [],
    panels: {
      paths: ready({
        heading: `Balance over the next ${N} months, ${m.paths.toLocaleString()} paths per choice`,
        note: [
          m.unit,
          at && `from the balance on ${day(at)}`,
          m.balance?.stale && "This balance may be out of date. Check your latest statement before choosing.",
        ].filter(Boolean).join(" · "),
        floor: floor === undefined ? undefined : { value: floor, label: `your floor, ${money(floor)}` },
        max: top * 1.05,
        min: bottom < 0 ? bottom * 1.05 : 0,
        prefix: "",
        suffix: "",
        choices: m.choices.map((c, i) => ({
          label: labels[i],
          series: series(i),
          description: `${labels[i]}: median balance from ${money(c.median[0])} to ${money(c.median[N])} over ${N} months`,
          median: c.median.map(Number),
          lo: c.low.map(Number),
          hi: c.high.map(Number),
        })),
      }),
      table: ready({
        heading: "Same paths as a table",
        columns: [`At month ${N}`, ...labels],
        rows: [
          { label: "Median balance", values: m.choices.map((c) => money(c.median[N])) },
          { label: "Balance in the worst 10% of paths", values: m.choices.map((c) => money(c.low[N])) },
          {
            label: "Chance it goes under your floor",
            sub: `at any time in the ${N} months`,
            values: m.choices.map((c) => (floor === undefined ? "no floor set" : percent(c.under_floor) + "%")),
            strong: floor === undefined || worst === 0 ? undefined : [m.choices.findIndex((c) => c.under_floor === worst)],
          },
        ],
      }),
      inputs: ready({
        figures: [
          { label: "Balance", value: m.balance ? money(m.balance.amount) + (at ? ` on ${day(at)}` : "") : "none imported" },
          { label: "Your floor", value: floor === undefined ? "not set" : money(floor) },
          ...(m.flow?.low && m.flow.high
            ? [
                {
                  label: "Net flow a month",
                  value: `${money(m.flow.low)} to ${money(m.flow.high)}, median ${money(m.flow.median)}`,
                },
              ]
            : []),
          ...(m.cut ? [{ label: "Cutting back", value: `${money(m.cut)} a month` }] : []),
        ],
        note:
          m.flow?.grounding === "fitted"
            ? "The monthly net flow is fitted on the money pack's own fixtures, not yet on your statements. The balance and the floor are yours."
            : "The balance and the floor are yours.",
      }),
      moves: ready({ items: moves }),
      about: ready({
        text:
          m.choices.length === 0
            ? m.why
            : "Arithmetic and random draws, written in code. No language model produces these numbers. Each month's net flow is drawn from a fitted spread and added to the balance to the cent.",
      }),
    },
  };
}

export function MoneyPaths({ m }: { m: Money }) {
  const money = amounts(m.unit);
  return (
    <>
      <PathsScreen vs={{ status: "ready", view: toPaths(m) }} editable={false} />
      {m.choices.length > 0 && (
        <section className="card explain-comparison" aria-label="Behind this comparison">
          <h2>Behind this comparison</h2>
          <Reasoning
            known={m.balance ? "Starting balance · " + money(m.balance.amount) : "No imported balance."}
            source={m.floor != null ? "Your floor · " + money(m.floor) : "No floor set."}
            assumption={
              m.flow?.grounding === "fitted"
                ? "Monthly changes come from sample data. Your statements could show a different pattern."
                : "Future income and spending can vary from month to month."
            }
            why={m.paths + " possible paths per choice show how balances can change over " + m.months + " months."}
            check={
              m.floor != null
                ? "Even a comfortable ending balance can hide a dip below your floor."
                : "Which minimum balance would matter to you?"
            }
            next="Check the starting balance and upcoming expenses against your latest statement."
          />
        </section>
      )}
    </>
  );
}
