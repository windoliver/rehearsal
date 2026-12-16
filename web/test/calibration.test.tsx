import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Calibration } from "../src/screens/Calibration";
import type { Reliability } from "../src/view";

// Issue 275: issue 272 named the Ledger's two score tiles in plain words, but "Calibration
// over time" below them still read "Error", "Brier" and "pp". These are the calibration
// demo's three invented months.
const month = (month: string, error: number, brier: number) => ({
  month,
  count: 60,
  error,
  brier,
  bins: [{ stated: 60, observed: 30, n: 30 }],
});
const data = {
  note: "180 scored",
  bins: [],
  caption: "",
  tracks: [
    {
      setup: "a1b2c3d4e5",
      question: "Replies within a working day",
      count: 180,
      months: [month("2026-09", 0.3, 0.33), month("2026-10", 0.006, 0.24), month("2026-11", 0.297, 0.298)],
    },
  ],
} as unknown as Reliability;

const shown = () => {
  const html = renderToStaticMarkup(<Calibration data={data} overTime />);
  // What reads on the page before "How to read this comparison" is opened.
  const before = html.split('<details class="cal-details">')[0];
  return before.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
};

test("calibration over time names its two scores as the tiles do, in points", () => {
  const text = shown();
  expect(text).toContain("How honest");
  expect(text).toContain("How close");
  expect(text).toContain("29.7 points");
  expect(text).toContain("29.1 points further off than Oct 2026");
  expect(text).not.toMatch(/\bpp\b|\bError\b|more error|less error/);
  // The technical names stay, once, in the note that says what each score is.
  expect(text.match(/Brier score/g)).toHaveLength(1);
  expect(text.match(/calibration error/g)).toHaveLength(1);
});
