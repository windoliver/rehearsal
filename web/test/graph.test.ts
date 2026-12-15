import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { quietLabel } from "../src/screens/EntityDetails";
import { day } from "../src/time";
import type { GraphNode, WorldView } from "../src/view";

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
