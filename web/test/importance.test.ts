// The size of an entity on the map (#167).
import { describe, expect, it } from "vitest";
import { markSize } from "../src/screens/Importance";

describe("markSize", () => {
  it("grows with the score, and stays large enough to press and small enough for the map", () => {
    const sizes = Array.from({ length: 101 }, (_, score) => markSize(score));
    expect([sizes[0], sizes[100]]).toEqual([36, 72]);
    for (let n = 1; n <= 100; n++) expect(sizes[n], `score ${n}`).toBeGreaterThanOrEqual(sizes[n - 1]);
    // A step of ten always shows.
    for (let n = 10; n <= 100; n++) expect(sizes[n], `score ${n}`).toBeGreaterThan(sizes[n - 10]);
  });

  it("adds the same area for the same step in score", () => {
    const area = (score: number) => markSize(score) ** 2;
    const step = (area(100) - area(0)) / 4;
    for (const score of [25, 50, 75]) expect(Math.abs(area(score) - area(score - 25) - step) / step, `score ${score}`).toBeLessThan(0.05);
  });
});
