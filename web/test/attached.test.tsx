import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { attachment, Ring, type Bodies } from "../src/screens/Attached";
import type { Attached } from "../src/view";
import type { Forecasted } from "../src/view/entity";

const bodies: Bodies = { link: () => null, question: () => null, showQuiet: false };

/** What an open forecast said, on its card and in the panel beside the map. */
function shown(said: Forecasted["said"]) {
  const forecast = { id: "f1", text: "What will the balance be in 35 days?", said, at: "2026-01-31T09:00:00Z", due: "2026-03-07T09:00:00Z" };
  const groups: Attached[] = [{ type: "forecasts", sorted: "newest first", total: 1, items: [forecast] }];
  const card = renderToStaticMarkup(
    <Ring name="Everyday account" x={50} y={50} groups={{ status: "ready", view: groups }} bodies={bodies} selected="" choose={() => {}} fold={() => {}} />,
  );
  const panel = renderToStaticMarkup(<>{attachment(groups, "item|forecasts|f1", "everyday", 10, bodies)?.body}</>);
  return [/<\/span><small>(.*?)<\/small><\/button>/.exec(card)?.[1], /<b>(.*?)<\/b>/.exec(panel)?.[1]];
}
const both = (text: string) => [text, text];

// #229. Both read "5088.088 to 6822.749 USD".
test("an open money forecast is written as the Ledger writes it", () => {
  expect(shown({ shape: "decimal", lo: "5088.088", hi: "6822.749", unit: "USD" })).toEqual(both("$5,088 to $6,823"));
  expect(shown({ shape: "decimal", lo: "6845.30", hi: "6845.3", unit: "USD" })).toEqual(both("$6,845.30"));
});

test("a probability, a time and any other unit are not written as money", () => {
  expect(shown({ shape: "outcomes", p: 62 })).toEqual(both("62%"));
  expect(shown({ shape: "number", lo: 0.34305, hi: 17.2167, unit: "hours" })).toEqual(both("21 minutes to 17 hours 13 minutes"));
  expect(shown({ shape: "number", lo: 3, hi: 5, unit: "crates" })).toEqual(both("3 to 5 crates"));
});
