// #164: the map in levels. The server gives each group and entity a place, from 0. These
// say where on the board a place is, and which address opens what.
import { describe, expect, test } from "vitest";
import { bubble, edgeSeat, seat, SHAPES, spotUrl } from "../src/screens/MapLevels";
import { room, router, type Stop } from "../src/screens/mapRoutes";

const key = ({ x, y }: { x: number; y: number }) => x.toFixed(3) + "/" + y;

describe("a place on the board", () => {
  for (const [name, shape] of Object.entries(SHAPES)) {
    test(`${name}: no two places meet, and the edge is clear of the group`, () => {
      const seats = Array.from({ length: 600 }, (_, n) => seat(shape, n));
      expect(new Set(seats.map(key)).size).toBe(600);
      for (const { x } of seats) {
        expect(x).toBeGreaterThan(shape.from);
        expect(x).toBeLessThan(shape.to);
      }
      const edge = Array.from({ length: shape.edges.length * 4 }, (_, n) => edgeSeat(shape, n));
      expect(new Set(edge.map(key)).size).toBe(edge.length);
      for (const { x } of edge) expect(x < shape.from || x > shape.to).toBe(true);
    });

    test(`${name}: the next place is never above the last one`, () => {
      const rows = Array.from({ length: 50 }, (_, n) => seat(shape, n).y);
      expect(rows).toEqual([...rows].sort((a, b) => a - b));
    });
  }
});

/** The points of a path, close together, in pixels on a board of this width. */
function points(d: string, width: number) {
  const out: { x: number; y: number }[] = [];
  for (const [, letter, numbers] of d.matchAll(/([MLQ])([^MLQ]+)/g)) {
    const n = numbers.trim().split(/ +/).map(Number);
    const to = n.flatMap((v, i) => (i % 2 ? [] : [{ x: (v / 100) * width, y: n[i + 1] }]));
    const from = out.at(-1);
    if (letter === "M") out.push(to[0]);
    else for (let i = 1; i <= 60; i++) {
      const [t, via, end] = [i / 60, to.length > 1 ? to[0] : undefined, to.at(-1)!];
      const mix = (k: "x" | "y") => via ? (1 - t) ** 2 * from![k] + 2 * t * (1 - t) * via[k] + t * t * end[k] : from![k] + (end[k] - from![k]) * t;
      out.push({ x: mix("x"), y: mix("y") });
    }
  }
  return out;
}

// Issue 328: a line behind an item it does not belong to makes that item look linked.
describe("a link stays off every item but its ends", () => {
  const boards = { wide: [804, 1100, 1700], medium: [519, 803], narrow: [260, 350, 518] };
  /** The items a link touches, by their place in `stops`. The mark, and the label at its widest. */
  function touched(name: keyof typeof boards, stops: Stop[], [a, b]: [number, number], d: string) {
    const shape = SHAPES[name];
    return boards[name].flatMap((width) => {
      const line = points(d, width);
      return stops.flatMap((s, i) => {
        if (i === a || i === b) return [];
        const [x, half] = [(s.x / 100) * width, ((s.other ? shape.edgeLabel : shape.label) / 200) * width];
        const { radius, top, bottom } = room(shape, s);
        const hit = line.some((p) => Math.hypot(p.x - x, p.y - s.y) < radius || (Math.abs(p.x - x) < half && p.y > top && p.y < bottom));
        return hit ? [`${name} at ${width}: ${a} to ${b} touches ${i}`] : [];
      });
    });
  }
  const at = (name: keyof typeof boards, n: number, size = 45): Stop => ({ ...seat(SHAPES[name], n), size, other: false, small: false });

  test("four items in one row, with a link between two that are not neighbours", () => {
    // From the left they are 2, 0, 1 and 3.
    for (const name of ["wide", "medium"] as const) {
      const stops = [0, 1, 2, 3].map((n) => at(name, n));
      expect(new Set(stops.map((s) => s.y)).size).toBe(1);
      for (const ends of [[2, 3], [2, 1], [0, 3]] as [number, number][]) {
        const d = router(SHAPES[name], stops)(stops[ends[0]], stops[ends[1]]);
        expect(touched(name, stops, ends, d)).toEqual([]);
        // On the board, and it ends where the items are.
        const line = points(d, 1000);
        expect(Math.min(...line.map((p) => p.y))).toBeGreaterThan(1);
        for (const [end, p] of [[ends[0], line[0]], [ends[1], line.at(-1)!]] as const) expect([p.x / 10, p.y].map(Math.round)).toEqual([stops[end].x, stops[end].y].map(Math.round));
      }
    }
  });

  test("neighbours have a straight line, as before", () => {
    const stops = [0, 1, 2, 3].map((n) => at("wide", n));
    expect(router(SHAPES.wide, stops)(stops[0], stops[1])).toMatch(/^M[\d. ]+L[\d. ]+$/);
  });

  test("two links over the same items have a line each", () => {
    // From the left they are 4, 2, 0, 1, 3 and 5. Both links go over 0 and 1, and may cross.
    const stops = Array.from({ length: 6 }, (_, n) => at("wide", n));
    const route = router(SHAPES.wide, stops);
    const [one, two] = [route(stops[4], stops[5]), route(stops[2], stops[3])].map((d) => points(d, 1000));
    const together = one.reduce((sum, p, i) =>
      i && two.some((q) => Math.hypot(p.x - q.x, p.y - q.y) < 1.5) ? sum + Math.hypot(p.x - one[i - 1].x, p.y - one[i - 1].y) : sum, 0);
    expect(together).toBeLessThan(35);
  });

  // Every pair on a full board, with marks of every size and labels of every height.
  for (const name of ["wide", "medium", "narrow"] as const) {
    for (const [what, size] of [["the smallest", () => 36], ["the largest", () => 72], ["mixed", (n: number) => 36 + ((n * 17) % 37)]] as const) {
      test(`${name}, ${what} marks: every pair of a full board`, () => {
        const shape = SHAPES[name];
        const stops: Stop[] = [
          ...Array.from({ length: 24 }, (_, n) => ({ ...at(name, n, size(n)), small: n % 5 === 0 })),
          ...Array.from({ length: 8 }, (_, n) => ({ ...edgeSeat(shape, n), size: size(n), other: true, small: true })),
        ];
        const route = router(shape, stops);
        const wrong: string[] = [];
        for (let a = 0; a < stops.length; a++)
          for (let b = a + 1; b < stops.length; b++) wrong.push(...touched(name, stops, [a, b], route(stops[a], stops[b])));
        expect(wrong).toEqual([]);
      });
    }
  }
});

test("a group with more inside is larger, whatever the others hold", () => {
  const sizes = [1, 2, 3, 12, 13, 80, 500, 501, 4000].map(bubble);
  for (const [n, size] of sizes.entries()) if (n) expect(size).toBeGreaterThan(sizes[n - 1]);
  // The largest still leaves room for its name in its place on the board.
  expect(sizes.at(-1)!).toBeLessThan(SHAPES.mapWide.row - 40);
});

test("an address keeps the level and what is chosen there", () => {
  expect(spotUrl("")).toBe("/world");
  expect(spotUrl("", { quiet: false, group: undefined })).toBe("/world");
  expect(spotUrl("", { group: "pack/kind", all: true, quiet: true })).toBe("/world?group=pack%2Fkind&all=1&quiet=1");
  expect(spotUrl("", { focus: "a b&c", open: true, topic: "Plan + dates" })).toBe("/world?focus=a+b%26c&open=1&topic=Plan+%2B+dates");
  // The link filters go along, and the rest of the old address does not.
  expect(spotUrl("?group=old&at=x&known=confirmed%2Cassumed&touches=eli", { focus: "maya" })).toBe("/world?focus=maya&known=confirmed%2Cassumed&touches=eli");
});
