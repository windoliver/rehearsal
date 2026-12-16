import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ForecastTable } from "../src/screens/Ledger";
import type { LedgerRow, ScoredRow } from "../src/view";

const row: ScoredRow = {
  text: "Everyday account: what is its balance 35 days on?",
  said: { shape: "decimal", lo: "5088.088", hi: "6822.749", unit: "USD" },
  due: "2026-03-06T16:00:00Z",
  result: "value",
  outcome: "6535.15 USD",
  score: "155.075 USD",
  baseline: "best baseline 17.575 USD (past frequency)",
  changed: "none",
};
const cells = (r: ScoredRow) =>
  [...renderToStaticMarkup(<ForecastTable data={{ rows: [r] }} go={() => {}} />).matchAll(/<td[^>]*>(.*?)<\/td>/g)].map(([, html]) =>
    html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim(),
  );

// #203. "155.075 USD" said neither what it was nor what it measured.
test("a money row is written in its currency's format, its best baseline too", () => {
  const exact = { unit: "USD", outcome: "6535.15", score: "155.075", best: { name: "past frequency", score: "17.575" } };
  const [, said, , result, score] = cells({ ...row, money: exact });
  expect(said).toBe("$5,088 to $6,823");
  expect(result).toBe("$6,535.15");
  expect(score).toBe("$155.08 weighted miss, lower is better best baseline $17.58 (past frequency)");
});

test("a range of anything else with equal ends is one value too, and its score stays as sent", () => {
  const days = { ...row, said: { shape: "number", lo: 3, hi: 3, unit: "days" }, outcome: "4 days", score: "0.50", baseline: undefined } as const;
  const [, said, , result, score] = cells(days);
  expect([said, result, score]).toEqual(["3 days", "4 days", "0.50"]);
});

// #272. Whether you will act on a suggestion is a forecast about you: listed apart from the
// forecasts about the world, under its own heading.
test("a forecast about you is listed apart from the forecasts about the world", () => {
  const world: ScoredRow = { ...row, said: { shape: "outcomes", p: 62 }, text: "Maya: replies within a working day", outcome: "Yes", score: "0.14", baseline: undefined };
  const you: LedgerRow = { text: "Will you act on this suggestion by the deadline?", about: "you", said: { shape: "outcomes", p: 50 }, due: row.due, result: "open" };
  const html = renderToStaticMarkup(<ForecastTable data={{ rows: [you, world] }} go={() => {}} />);
  const regions = [...html.matchAll(/role="region" aria-label="([^"]+)"[\s\S]*?<\/table>/g)].map(([table, label]) => [label, table]);
  expect(regions.map(([label]) => label)).toEqual(["Forecasts", "Forecasts about you"]);
  expect(regions[0][1]).toContain("Maya: replies within a working day");
  expect(regions[0][1]).not.toContain("Will you act");
  expect(regions[1][1]).toContain("Will you act on this suggestion by the deadline?");
  expect(html).toContain("<h3>About you</h3>");
});
