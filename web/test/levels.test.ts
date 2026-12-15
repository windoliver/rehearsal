// #164: the map in levels. The server gives each group and entity a place, from 0. These
// say where on the board a place is, and which address opens what.
import { describe, expect, test } from "vitest";
import { bubble, edgeSeat, seat, SHAPES, spotUrl } from "../src/screens/MapLevels";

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
