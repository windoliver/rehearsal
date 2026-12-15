import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ForecastTable } from "../src/screens/Ledger";
import type { ScoredRow } from "../src/view";

const row: ScoredRow = {
  text: "Everyday account: what is its balance 35 days on?",
  said: { shape: "decimal", lo: "5088.088", hi: "6822.749", unit: "USD" },
  due: "Fri 6 Mar 16:00",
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
  // A time is in words (#218); any other unit is written as it was sent.
  const litres = { ...row, said: { shape: "number", lo: 3, hi: 3, unit: "litres" }, outcome: "4 litres", score: "0.50", baseline: undefined } as const;
  const [, said, , result, score] = cells(litres);
  expect([said, result, score]).toEqual(["3 litres", "4 litres", "0.50"]);
});
