import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { layoutGraph } from "../src/screens/World";
import { quietLabel } from "../src/screens/EntityDetails";
import { day } from "../src/time";
import type { Graph, GraphLink, GraphNode, WorldView } from "../src/view";

// The fixture has the shape the server writes, with every field.
const filled = JSON.parse(
  readFileSync(join(import.meta.dirname, "../public/fixtures/world/filled.json"), "utf8"),
) as WorldView;
const base = filled.panels.graph.status === "ready" ? filled.panels.graph.data : undefined;
if (!base) throw new Error("the filled fixture has no graph");

const link = (from: string, to: string, known: GraphLink["known"] = "confirmed"): GraphLink =>
  ({ ...base.links[0], from, to, kind: "Reviews", label: "Reviews", known });

const graph: Graph = {
  ...base,
  nodes: ["cedar", "mill", "maya", "delay", "lee"].map((id, i) =>
    ({ ...base.nodes[0], id, name: id, kind: "example", group: "example", col: i % 4, row: Math.floor(i / 4) })),
  links: [link("mill", "delay"), link("maya", "cedar")],
};

test("disjoint links have adjacent ends on desktop and phone, without losing an isolated node", () => {
  for (const phone of [false, true]) {
    const nodes = layoutGraph(graph, phone);
    expect(nodes.map(n => n.id)).toEqual(["mill", "delay", "maya", "cedar", "lee"]);
    for (const { from, to } of graph.links) {
      const a = nodes.find(n => n.id === from)!;
      const b = nodes.find(n => n.id === to)!;
      expect([b.col - a.col, b.row - a.row]).toEqual(phone ? [0, 1] : [1, 0]);
    }
  }
});

test("a shared endpoint appears once and every node retains a distinct position", () => {
  const nodes = layoutGraph({ ...graph, links: [...graph.links, link("lee", "cedar")] }, false);
  expect(nodes).toHaveLength(5);
  expect(new Set(nodes.map(n => n.id)).size).toBe(5);
  expect(new Set(nodes.map(n => [n.col, n.row].join(","))).size).toBe(5);
});

test("a pair only seen together does not move anything on the grid", () => {
  const seen = { ...graph, links: [link("lee", "cedar", "observed"), ...graph.links] };
  expect(layoutGraph(seen, false)).toEqual(layoutGraph(graph, false));
});

// #169: a quiet entity says since when, even one with no record. It counts from the day
// it was added, which the server sends as `since`.
test("a quiet entity is quiet since its last record or, with none, the day it was added", () => {
  const added: GraphNode = { ...base.nodes[0], state: "quiet", last: "", since: "2026-01-05" };
  const seen: GraphNode = { ...added, last: "2026-01-05" };
  expect(quietLabel(added)).toBe("Quiet since " + day("2026-01-05"));
  expect(quietLabel(seen)).toBe("Quiet since " + day("2026-01-05"));
  expect(quietLabel({ ...added, state: "active" })).toBeUndefined();
});
