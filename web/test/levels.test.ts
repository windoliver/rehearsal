// #164: the map in levels. The server gives each group and entity a place, from 0. These
// say where on the board a place is, and which address opens what.
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test } from "vitest";
import { bubble, edgeSeat, seat, SHAPES, spotUrl } from "../src/screens/MapLevels";
import { around, room, router, type Stop } from "../src/screens/mapRoutes";
import { fitted, onItsLine, RINGS, seated, SmallMap, tiesOf, withWords } from "../src/screens/SmallMap";
import type { Graph, GraphLink, GraphNode } from "../src/view";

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
function points(d: string, width: number, steps = 60) {
  const out: { x: number; y: number }[] = [];
  for (const [, letter, numbers] of d.matchAll(/([MLQ])([^MLQ]+)/g)) {
    const n = numbers.trim().split(/ +/).map(Number);
    const to = n.flatMap((v, i) => (i % 2 ? [] : [{ x: (v / 100) * width, y: n[i + 1] }]));
    const from = out.at(-1);
    if (letter === "M") out.push(to[0]);
    else for (let i = 1; i <= steps; i++) {
      const [t, via, end] = [i / steps, to.length > 1 ? to[0] : undefined, to.at(-1)!];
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

// The first level of a small world: you in the middle, and up to twelve around you.
describe("the board of a small world", () => {
  const boards = { wide: [504, 700, 1100], narrow: [260, 350, 518] };
  type Name = keyof typeof boards;
  const YOU = 68;
  const items = (name: Name, size: (n: number) => number): Stop[] => [
    { ...RINGS[name].middle, size: YOU, other: false, small: false },
    ...RINGS[name].seats.map(([x, y], n) => ({ x, y, size: size(n), other: false, small: n % 4 === 1 })),
  ];
  const meet = (p: { x: number; y: number; w: number; h: number }, q: typeof p) => Math.abs(p.x - q.x) < p.w + q.w && Math.abs(p.y - q.y) < p.h + q.h;
  /** The mark with its ring, and the label at its widest, as boxes from their middle. */
  const boxes = (name: Name, s: Stop, width: number) => {
    const r = room({ ...RINGS[name], least: width }, s);
    return [{ x: r.x, y: r.y, w: r.radius + 5, h: r.radius + 5 }, { x: r.x, y: (r.top + r.bottom) / 2, w: r.half, h: (r.bottom - r.top) / 2 }];
  };

  for (const name of ["wide", "narrow"] as const) {
    test(`${name}: the largest marks and the longest names leave each other alone, and are on the board`, () => {
      const all = items(name, () => 72);
      const wrong: string[] = [];
      for (const width of boards[name]) {
        const drawn = all.map((s) => boxes(name, s, width));
        for (const [i, a] of drawn.entries()) {
          for (const { x, y, w, h } of a) if (x - w < 0 || x + w > width || y - h < 0 || y + h > RINGS[name].height) wrong.push(`${width}: ${i} is cut off`);
          for (const [j, b] of drawn.entries()) if (j > i) {
            const [[mark, label], [mark2, label2]] = [a, b];
            const near = Math.hypot(mark.x - mark2.x, mark.y - mark2.y) < mark.w + mark2.w;
            if (near || meet(mark, label2) || meet(label, mark2) || meet(label, label2)) wrong.push(`${width}: ${i} covers ${j}`);
          }
        }
      }
      expect(wrong).toEqual([]);
    });

    for (const [what, size] of [["the smallest", () => 36], ["the largest", () => 72], ["mixed", (n: number) => 36 + ((n * 17) % 37)]] as const) {
      test(`${name}, ${what} marks: a line touches no item but its ends, and words cover nothing`, () => {
        const shape = RINGS[name], stops = items(name, size);
        const pairs = stops.flatMap((from, a) => stops.slice(a + 1).map((to, n) => ({ from, to, words: n % 2 ? "Lease renewal" : "12 messages" })));
        const wrong: string[] = [];
        for (const width of boards[name]) {
          for (const [i, line] of around({ ...shape, least: width }, stops, pairs).entries()) {
            const { from, to } = pairs[i];
            const drawn = points(line.d, width, 24);
            const off = (p: { x: number; y: number }, s: Stop) => Math.hypot(p.x - (s.x / 100) * width, p.y - s.y) > 0.1;
            if (off(drawn[0], from) || off(drawn.at(-1)!, to)) wrong.push(`${width}: ${stops.indexOf(from)} to ${stops.indexOf(to)} ends elsewhere`);
            for (const s of stops) {
              const { x, y, radius, half, top, bottom } = room({ ...shape, least: width }, s);
              const joins = s === from || s === to;
              if (!joins && drawn.some((p) => Math.hypot(p.x - x, p.y - y) < radius || (Math.abs(p.x - x) < half && p.y > top && p.y < bottom)))
                wrong.push(`${width}: ${stops.indexOf(from)} to ${stops.indexOf(to)} touches ${stops.indexOf(s)}`);
              if (!line.words) continue;
              const said = { x: (line.words.x / 100) * width, y: line.words.y, w: line.words.wide / 2, h: 11 };
              if (boxes(name, s, width).some((b, n) => meet(said, n ? b : { ...b, w: b.w * 0.7, h: b.h * 0.7 }))) wrong.push(`${width}: the words of ${i} cover ${stops.indexOf(s)}`);
            }
          }
        }
        expect(wrong).toEqual([]);
      });
    }
  }

  test("every line from you says how many messages, however many people there are, and no words cover others", () => {
    const wrong: string[] = [];
    // The links between them have their words where there is still room.
    const between = [{ words: "Weekly planning notes" }, { words: "3 topics", short: "3 topics" }];
    for (const link of between) for (const width of boards.wide) for (let n = 1; n <= 12; n++) {
      const shape = { ...RINGS.wide, least: width }, stops = items("wide", () => 45).slice(0, n + 1);
      const yours = stops.slice(1).map((to) => ({ from: stops[0], to, words: "12 messages", short: "12", first: true }));
      const others = stops.slice(2).map((to, i) => ({ from: stops[i + 1], to, ...link }));
      const words = around(shape, stops, [...others, ...yours]).map((l) => l.words);
      const said = words.slice(others.length).map((w) => w?.text ?? "nothing");
      if (said.some((text) => !/^12( messages)?$/.test(text))) wrong.push(`${width}, ${n} people: ${said}`);
      if (n < 5 && width > 504 && said.includes("12")) wrong.push(`${width}, ${n} people: cut to the number with room for all`);
      if (words.some((w) => w && !/^(12|3 topics)$/.test(w.text) && w.wide < 80)) wrong.push(`${width}, ${n} people: words cut to nothing`);
      const placed = words.flatMap((w) => (w ? [{ x: (w.x / 100) * width, y: w.y, w: w.wide / 2, h: 11 }] : []));
      for (const [i, a] of placed.entries()) for (const b of placed.slice(i + 1)) if (meet(a, b)) wrong.push(`${width}, ${n} people: words cover words`);
    }
    expect(wrong).toEqual([]);
  });

  test("words of how two relate are nearly whole on their line, or not there", () => {
    const text = "← brings you other teams' problems", cut: number[] = [];
    let there = 0;
    for (const width of boards.wide) for (let n = 1; n <= 12; n++) {
      const shape = { ...RINGS.wide, least: width }, stops = items("wide", () => 45).slice(0, n + 1);
      for (const { words } of around(shape, stops, stops.slice(1).map((to) => ({ from: stops[0], to, words: text, first: true })))) {
        if (words) there++;
        if (words && words.wide < text.length * 6.7 * 0.7) cut.push(words.wide);
      }
    }
    expect(cut).toEqual([]);
    expect(there).toBeGreaterThan(20);
  });

  test("a phone's board is as tall as the rows with someone in them, and moves no one beside another", () => {
    const heights = Array.from({ length: 13 }, (_, n) => {
      const ring = fitted(RINGS.narrow, n);
      const [here, there] = [ring, RINGS.narrow].map(({ middle, seats }) => seats.slice(0, n).map(([x, y]) => [x, y - middle.y]));
      expect(here).toEqual(there);
      const all = [ring.middle, ...ring.seats.slice(0, n).map(([x, y]) => ({ x, y }))].map((p) => ({ ...p, size: 72, other: false, small: true, tall: true }));
      for (const s of all) for (const b of boxes("narrow", s, 260)) expect([n, b.y - b.h >= 0, b.y + b.h <= ring.height]).toEqual([n, true, true]);
      return ring.height;
    });
    expect(heights).toEqual([137, 263, 263, 389, 389, 509, 629, 629, 629, 629, 629, 629, 629]);
    expect(fitted(RINGS.wide, 1)).toBe(RINGS.wide);
  });

  test("a line that goes round you keeps clear of you, so it does not read as one of yours", () => {
    const stops = items("wide", () => 45).slice(0, 5), you = room(RINGS.wide, stops[0]);
    const lines = around(RINGS.wide, stops, [[1, 3], [2, 4]].map(([a, b]) => ({ from: stops[a], to: stops[b], words: "" })));
    for (const { d } of lines) for (const p of points(d, 504, 24)) expect(Math.hypot(p.x - you.x, p.y - you.y) - you.radius).toBeGreaterThan(5 + 8);
  });

  test("two lines round the same item keep apart", () => {
    // From the first to the second and to the third, you are in the way of both.
    const stops = items("wide", () => 45).slice(0, 7);
    const [one, two] = around(RINGS.wide, stops, [2, 3].map((to) => ({ from: stops[1], to: stops[to], words: "" }))).map((l) => points(l.d, 504));
    const together = one.reduce((sum, p, i) =>
      i && two.some((q) => Math.hypot(p.x - q.x, p.y - q.y) < 1.5) ? sum + Math.hypot(p.x - one[i - 1].x, p.y - one[i - 1].y) : sum, 0);
    expect(together).toBeLessThan(35);
  });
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

describe("the lines of a small world", () => {
  const node = (id: string, totals: object = {}, state = "active") =>
    ({ id, name: id, kind: "person", state, totals: { sent: 0, received: 0, meetings: 0, ...totals } }) as unknown as GraphNode;
  const link = (from: string, to: string, more: object = {}) =>
    ({ from, to, kind: "Seen together", label: "1 shared topic", known: "observed", records: 1, topics: 1, together: "1 shared topic", common: null, on: null, drawn: true, ...more }) as unknown as GraphLink;
  const world = (nodes: GraphNode[], links: GraphLink[], contacts: string[] = [], more: object = {}) => {
    const visible = new Map(nodes.filter((n) => n.state === "active").map((n) => [n.id, n]));
    return tiesOf({ nodes, links, contacts, caps: { crowd: 3 }, ...more } as unknown as Graph, visible);
  };
  const said = (ties: { from?: GraphNode; to: GraphNode; words: string }[]) => ties.map((t) => `${t.from?.id ?? "you"} ${t.to.id}: ${t.words}`);

  test("one from you to each you exchange messages with, and to one you only meet", () => {
    const nodes = [node("dan", { sent: 2, received: 5 }), node("maya", { received: 1 }), node("kim", { meetings: 1 }), node("cedar"), node("old", { sent: 9 }, "quiet")];
    // The one that matters most leads, not the one with most messages.
    ["maya", "kim", "dan", "cedar", "old"].forEach((id, n) => { nodes.find((x) => x.id === id)!.place = n + 1; });
    expect(said(world(nodes, [], ["old", "dan", "maya"]).yours)).toEqual(["you maya: 1 message", "you kim: 1 calendar event", "you dan: 7 messages"]);
  });

  test("a line from you says what is open, and how much you wrote only when nothing is", () => {
    const { yours } = world([node("maya", { received: 4, decisions: 1, promises: 2 }), node("dan", { sent: 2 })], [], ["maya", "dan"]);
    expect(yours.map((t) => t.open ?? t.words).sort()).toEqual(["1 open decision", "2 messages"]);
    // Where that has no room, it says the same in fewer letters.
    expect(yours.map((t) => t.short).sort()).toEqual(["1 decision", "2"]);
  });

  test("who works on what says so, not the name of the mail it was read in", () => {
    const nodes = ["dan", "cedar"].map((id) => node(id));
    const works = link("dan", "cedar", { kind: "Works on", label: "Works on · 2 records on it", on: "Weekly update", topics: 2, together: "2 records on it" });
    const [line] = world(nodes, [works]).others;
    expect([line.words, line.short]).toEqual(["Works on", undefined]);
    expect(onItsLine(works)).toBe("Works on");
  });

  test("two of them have one line, and it says what it stands for", () => {
    const nodes = ["dan", "maya", "ana", "kim", "cedar"].map((id) => node(id));
    const { others } = world(nodes, [
      link("maya", "cedar", { kind: "reviews", known: "confirmed" }),
      link("ana", "cedar", { kind: "reviews", known: "assumed" }),
      link("maya", "cedar", { records: 2, on: "Cedar plan" }),
      link("dan", "maya", { records: 9, topics: 3, together: "3 shared topics", on: "Relay upgrade" }),
      link("dan", "ana", { topics: 2, together: "2 shared records" }),
      link("ana", "kim", { records: 0, topics: 0, together: null, common: { label: "same channel in 3 records", records: 3 } }),
      link("dan", "kim", { drawn: false }),
    ]);
    expect(said(others)).toEqual([
      "maya cedar: Reviews",
      "ana cedar: Reviews (draft)",
      "dan maya: Relay upgrade",
      "dan ana: 2 shared records",
      "ana kim: Same channel in 3 records",
    ]);
    expect(others[0].links).toHaveLength(2);
    // Nine mails about three things are three things. With no room for the name of one, the line says so.
    expect(others.map((t) => [t.weight, t.short])).toEqual([[1, undefined], [1, undefined], [3, "3 topics"], [2, "2 records"], [3, undefined]]);
  });

  /** What an agent read of two of them, or of one of them and you. */
  const read = (about: string, short: string, other?: string) => ({ id: about + other, about, topic: "between", short, says: short + ".", ...(other && { with: { id: other, name: other } }) });
  const dotted = (ties: { apart?: boolean; more?: boolean; from?: GraphNode; to: GraphNode; words: string }[]) =>
    said(ties.filter((t) => t.apart)).map((words, n) => words + (ties.filter((t) => t.apart)[n].more ? " (when looked at)" : ""));

  test("a line is dotted when no record has the two together, whatever ties them", () => {
    const nodes = [node("dan", { sent: 2 }), ...["maya", "ana", "kim"].map((id) => node(id))];
    const channel = { records: 0, topics: 0, together: null, common: { label: "same channel in 3 records", records: 3 } };
    const { yours, others } = world(nodes, [
      link("dan", "maya"),
      link("dan", "ana", channel),
      link("maya", "ana", { ...channel, known: "confirmed", kind: "reports to" }),
    ], ["dan"], { knows: [read("dan", "needs what Kim measures", "kim"), read("kim", "decides on your budget"), read("dan", "asks you first")] });
    expect(dotted(others)).toEqual(["dan kim: needs what Kim measures", "dan ana: Same channel in 3 records"]);
    // You write to Dan. Of Kim there is only what your agent read.
    expect(dotted(yours)).toEqual(["you kim: decides on your budget"]);
  });

  test("two people on one thing are tied by it when nothing else ties them", () => {
    const nodes = ["dan", "maya", "ana"].map((id) => node(id));
    const thing = (id: string) => ({ ...node(id), kind: "project" }) as GraphNode;
    const works = (who: string, on: string, more: object = {}) => link(who, on, { kind: "Works on", label: "Works on · 2 records on it", ...more });
    const links = [works("dan", "cedar"), works("maya", "cedar"), works("ana", "cedar", { known: "assumed" }), link("dan", "ana")];
    expect(dotted(world([...nodes, thing("cedar")], links).others)).toEqual(["dan maya: via cedar (when looked at)"]);
    // They deal with each other, so the thing says nothing more of the two.
    expect(dotted(world([...nodes, thing("cedar")], [...links, link("dan", "maya")]).others)).toEqual([]);
    // What a crowd is on ties no two of them.
    const many = Array.from({ length: 4 }, (_, n) => node("p" + n));
    expect(dotted(world([...many, thing("cedar")], many.map((n) => works(n.id, "cedar"))).others)).toEqual([]);
  });

  test("a bare count stands on a line only while no line says how two relate", () => {
    const nodes = [node("dan", { sent: 2 }), node("maya", { sent: 3, decisions: 0, promises: 1 }), ...["ana", "kim"].map((id) => node(id))];
    const links = [link("dan", "maya", { topics: 4 }), link("ana", "kim", { known: "confirmed", kind: "helps" })];
    const shown = (knows?: object[]) => {
      const { yours, others } = world(nodes, links, ["dan", "maya"], { knows });
      return [...withWords([...yours, ...others])].sort();
    };
    expect(shown()).toEqual(["ana|kim", "dan|maya", "you|dan", "you|maya"]);
    expect(shown([read("dan", "waits for", "ana")])).toEqual(["ana|dan", "ana|kim", "you|maya"]);
  });

  test("a line to a project is never without contact, and one that only counts waits beside words", () => {
    const nodes = [...["dan", "maya", "ana"].map((id) => node(id)), { ...node("cedar"), kind: "project" } as GraphNode];
    const knows = [read("dan", "reviews", "cedar"), read("cedar", "your main work")];
    const { yours, others } = world(nodes, [link("maya", "ana", { topics: 4 }), link("dan", "ana", { known: "confirmed" })], [], { knows });
    expect(Object.fromEntries([...yours, ...others].map((t) => [t.key, [t.apart && "dotted", t.more && "waits"].filter(Boolean)]))).toEqual({
      "you|cedar": [], "cedar|dan": [], "ana|dan": [], "ana|maya": ["waits"],
    });
    // Without such words the count is all there is to say.
    expect(world(nodes, [link("maya", "ana", { topics: 4 })]).others.map((t) => !!t.more)).toEqual([false]);
  });

  test("a thing stands by the one it is tied to, and people keep their places", () => {
    const people = ["p1", "p2", "p3", "p4"].map((id) => node(id));
    const things = ["a", "b", "c", "d"].map((id) => ({ ...node(id), kind: "project" }) as GraphNode);
    const inside = [...people, ...things].map((n) => n.id);
    const graph = (more: object) => ({ nodes: [...people, ...things], links: [], ...more }) as unknown as Graph;
    expect(seated(inside, graph({}), RINGS.wide)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    // The third and the fourth corner are low, on the right and on the left.
    const seats = seated(inside, graph({ links: [link("p2", "a")], knows: [read("p4", "waits for", "b"), read("d", "yours")] }), RINGS.wide);
    expect(seats.slice(0, 4)).toEqual([0, 1, 2, 3]);
    expect([...seats].sort()).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    const far = (n: number, p: number) => Math.hypot(...[0, 1].map((i) => (RINGS.wide.seats[seats[n]][i] - RINGS.wide.seats[p][i]) * (i ? 1 : 5.04)));
    expect(Math.max(far(4, 1), far(5, 3))).toBeLessThan(110);
  });

  test("a filter that hides links hides what your agent read of the two as well", () => {
    const nodes = ["dan", "maya", "kim"].map((id) => node(id));
    const knows = [read("dan", "waits for", "maya"), read("dan", "needs", "kim")];
    expect(world(nodes, [link("dan", "maya", { drawn: false })], [], { knows, hidden: 1 }).others).toEqual([]);
  });

  test("the words on a line are short, for a link only a crowd shares too", () => {
    const words = (together: string | null) => onItsLine({ together });
    expect(["5 shared topics", "1 shared record", "3 shared topics, to more than 12 people", null].map(words)).toEqual(
      ["5 topics", "1 record", "3 topics", "in common"]);
  });

  test("between four people every line has its words", () => {
    const nodes = ["dan", "maya", "ana", "kim"].map((id) => ({ ...node(id), score: 1 }));
    const links = nodes.flatMap((a, n) => nodes.slice(n + 1).map((b) => link(a.id, b.id, { topics: 2, together: "2 shared topics" })));
    const graph = { nodes, links, contacts: [], groups: [{ inside: nodes.map((n) => n.id) }], unlisted: 0, caps: { crowd: 12 } } as unknown as Graph;
    const visible = new Map(nodes.map((n) => [n.id, n]));
    const html = renderToStaticMarkup(createElement(SmallMap, { graph, visible, came: { current: null }, address: () => "/", onDraw: () => {} }));
    expect(html.match(/class="km-edge"/g)).toHaveLength(6);
  });

  test("a chat that many share draws eight lines, and keeps the rest for when you look at one of them", () => {
    const nodes = Array.from({ length: 6 }, (_, n) => node("p" + n));
    const pairs = nodes.flatMap((a, n) => nodes.slice(n + 1).map((b) => link(a.id, b.id)));
    const { others } = world(nodes, [link("p0", "p1", { known: "confirmed", kind: "helps" }), ...pairs]);
    expect(others).toHaveLength(15);
    expect(others.filter((t) => !t.more)).toHaveLength(1 + 8);
  });
});
