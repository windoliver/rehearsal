import { expect, test } from "vitest";
import { place } from "../src/screens/GuideMap";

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
