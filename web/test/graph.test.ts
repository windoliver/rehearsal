import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { quietLabel, Tally } from "../src/screens/EntityDetails";
import { day } from "../src/time";
import type { GraphNode, Totals, WorldView } from "../src/view";

// The fixture has the shape the server writes, with every field.
const filled = JSON.parse(
  readFileSync(join(import.meta.dirname, "../public/fixtures/world/filled.json"), "utf8"),
) as WorldView;
const base = filled.panels.graph.status === "ready" ? filled.panels.graph.data : undefined;
if (!base) throw new Error("the filled fixture has no graph");

// #169: a quiet entity says since when, even one with no record. It counts from the day
// it was added, which the server sends as `since`.
test("a quiet entity is quiet since its last record or, with none, the day it was added", () => {
  const added: GraphNode = { ...base.nodes[0], state: "quiet", last: "", since: "2026-01-05" };
  const seen: GraphNode = { ...added, last: "2026-01-05" };
  expect(quietLabel(added)).toBe("Quiet since " + day("2026-01-05"));
  expect(quietLabel(seen)).toBe("Quiet since " + day("2026-01-05"));
  expect(quietLabel({ ...added, state: "active" })).toBeUndefined();
});

// The levels, maya and leads walkthroughs wrapped "· 0" at the end of a line and "open
// requests and promises" onto the next. Each count stays whole; lines break between them.
test("an entity's counts break only between counts, never inside one", () => {
  const t = { records: 0, sent: 0, received: 0, meetings: 0, turns: 0, links: 10, statements: 1, decisions: 0, promises: 1, forecasts: 0 };
  const html = renderToStaticMarkup(createElement(Tally, { totals: t as unknown as Totals }));
  expect([...html.matchAll(/<span class="whole">(.*?)<\/span>/g)].map((m) => m[1])).toEqual(["0 records", "1 statement", "10 links", "0 open questions", "1 open request or promise"]);
  expect(html.replace(/<[^>]+>/g, "")).toBe("0 records · 1 statement · 10 links · 0 open questions · 1 open request or promise");
  expect(readFileSync(join(import.meta.dirname, "../src/styles/app.css"), "utf8")).toContain(".whole { white-space: nowrap; }");
});
