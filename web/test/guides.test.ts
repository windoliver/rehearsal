import { expect, test } from "vitest";
import { place, wires } from "../src/screens/GuideMap";

const STEP = 104;

// #193. A pin is 46 px with its name and type under it, about 100 px from one to the next.
test("what a guide's points are tied to never overlaps, and stays on the board", () => {
  const crowded = [["a", "b", "c", "d", "e", "f"], ["g", null, "a"]];
  const { height, cards, pins } = place(crowded);
  expect(pins.map((p) => p.key).sort()).toEqual(["a", "b", "c", "d", "e", "f", "g"]);
  for (let i = 1; i < pins.length; i++) expect(pins[i].y - pins[i - 1].y).toBeGreaterThanOrEqual(STEP);
  expect(pins[0].y).toBeGreaterThanOrEqual(34);
  expect(pins.at(-1)!.y + 80).toBeLessThanOrEqual(height);
  expect(cards[1].top).toBeGreaterThan(cards[0].top + cards[0].height);
});

// #167. The mark of an entity is 36 to 72 px wide, by its score. The largest needs 13 px more
// on each side than a pin of 46.
test("the marks of what matters most have room above, below and between them", () => {
  const large = new Set(["a", "c", "d", "g"]);
  const more = (key: string) => (large.has(key) ? 13 : 0);
  const { height, pins } = place([["a", "b", "c", "d", "e", "f"], ["g"]], (key) => (large.has(key) ? 72 : 36));
  expect(pins.map((p) => p.key)).toEqual(["a", "b", "c", "d", "e", "f", "g"]);
  for (let i = 1; i < pins.length; i++)
    expect(pins[i].y - pins[i - 1].y).toBeGreaterThanOrEqual(STEP + more(pins[i - 1].key) + more(pins[i].key));
  expect(pins[0].y).toBeGreaterThanOrEqual(34 + 13);
  expect(pins.at(-1)!.y + 80 + 13).toBeLessThanOrEqual(height);
});

test("a long guide makes the board taller, and a pin stays beside its points", () => {
  const long = Array.from({ length: 8 }, (_, c) => Array.from({ length: 12 }, () => "tie" + c));
  const { height, cards, pins } = place(long);
  expect(cards.at(-1)!.top + cards.at(-1)!.height).toBeLessThanOrEqual(height);
  expect(pins.map((p) => p.key)).toEqual(long.map(([t]) => t));
  pins.forEach((p, i) => {
    expect(p.y).toBeGreaterThan(cards[i].top);
    expect(p.y).toBeLessThan(cards[i].top + cards[i].height);
  });
});

test("the lines of a long guide that would run into each other share a lane", () => {
  expect(wires([68, 100], [86, 500], 75)).toEqual([[68, 100, 86, 500]]);
  // 200 points tied to one thing: a straight line from each made a solid bar.
  const { cards, pins } = place(Array.from({ length: 40 }, () => Array.from({ length: 5 }, () => "a")));
  const lines = cards.map(({ top }) => wires([68, top], [86, pins[0].y], 75));
  const steep = lines.flat().filter(([x1, y1, x2, y2]) => x1 !== x2 && Math.abs(y2 - y1) > 828);
  expect(steep).toEqual([]);
  const shared = lines.filter((line) => line.length > 1);
  expect(shared.length).toBeGreaterThan(20);
  shared.forEach((line) => {
    expect(line[1][0]).toBe(75);
    line.slice(1).forEach(([x, y], i) => expect([x, y]).toEqual(line[i].slice(2)));
    expect(line.at(-1)!.slice(2)).toEqual([86, pins[0].y]);
  });
});
