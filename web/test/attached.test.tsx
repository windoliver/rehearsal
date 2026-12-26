import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { attachment, covers, Ring, visibleGroup, type Bodies } from "../src/screens/Attached";
import type { Attached, Linked } from "../src/view";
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

// The levels walkthrough: the details said "10 links" and the Links card "9", because one
// neighbour had gone quiet and "Show quiet entities" was off. The card says what it hides.
test("the Links card counts the links it hides to quiet entities", () => {
  const link = (id: string) => ({ id, name: id, kind: "project", relation: "Depends on", incoming: false, known: "confirmed", drawn: true, records: 0 }) as unknown as Linked;
  const active = ["a", "b"].map(link);
  const group: Attached = { type: "links", sorted: "strongest first", total: 3, items: [...active, link("quiet")], active: { total: 2, items: active } };
  const card = (showQuiet: boolean) =>
    renderToStaticMarkup(
      <Ring name="North house" x={50} y={50} groups={{ status: "ready", view: [visibleGroup(group, showQuiet)] }} bodies={{ ...bodies, showQuiet }} selected="" choose={() => {}} fold={() => {}} />,
    ).replace(/<[^>]+>/g, " ");
  expect(card(false)).toMatch(/Links\s+2\s+Strongest first\s+1 quiet hidden\s/);
  expect(card(true)).toMatch(/Links\s+3\s+Strongest first\s/);
  expect(card(true)).not.toContain("hidden");
});

// A card is never drawn over an entity in its column. What fits above it stays there.
test("the cards of a column go around an entity drawn in it", () => {
  const link = (id: string) => ({ id, name: id, kind: "project", relation: "Works on", incoming: false, known: "observed", drawn: true, records: 1 }) as unknown as Linked;
  const topics = (names: string[]) => names.map((name) => ({ name, count: 1 }));
  const groups: Attached[] = [
    { type: "links", sorted: "strongest first", total: 1, items: [link("a")] },
    { type: "topics", sorted: "most records first", total: 1, items: topics(["Boats"]) },
    { type: "promises", sorted: "newest first", total: 0, items: [], hidden: 1 } as Attached,
  ];
  const tops = (taken: Parameters<typeof Ring>[0]["taken"]) =>
    [...renderToStaticMarkup(
      <Ring name="Harbor Map" x={17} y={48} groups={{ status: "ready", view: groups }} bodies={bodies} selected="" choose={() => {}} fold={() => {}} taken={taken} />,
    ).matchAll(/data-side="(\w+)"[^>]*--top:(\d+)px/g)].map((m) => [m[1], Number(m[2])]);
  expect(tops({})).toEqual([["right", 10], ["left", 10], ["left", 107]]);
  // In the middle of the left column: the first card fits above it, the next goes under it.
  expect(covers(48, 46, false)).toEqual([176, 266].map((n) => expect.closeTo(n, 0)));
  expect(tops({ left: covers(48, 46, false) })).toEqual([["right", 10], ["left", 10], ["left", 107]]);
  expect(tops({ left: covers(40, 46, false), right: covers(18, 46, true) })).toEqual([["right", 158], ["left", 10], ["left", 233]]);
});
