// Where a link runs on the board of a group (issue 328). It touches the mark or the label of
// no item but its two ends, so no item looks linked that is not. A link with nothing in its
// way is straight. Any other keeps to the streets: there is a free one above each row, and
// free gates between the places of a row. On the board of a small world, where the items
// stand around a middle, it goes round what is in its way. Nothing here moves an item.
import type { GroupShape } from "./MapLevels";

interface Point {
  x: number;
  y: number;
}

/** A drawn item: its place, how wide its mark is before `scale`, and if its label has a small line. */
export interface Stop extends Point {
  size: number;
  other: boolean;
  small: boolean;
  /** Its name takes two lines over the small ones. */
  tall?: boolean;
}

/** Around a mark, under it, and one line of each size in a label: levels.css sets these. */
const RING = 5, GAP = 8, LINE = 15, SMALL = 14.5;

/** The part of a shape that says how much room an item takes. */
type Space = Pick<GroupShape, "least" | "label" | "edgeLabel" | "scale">;

/** The room an item can take at most, on the narrowest board of its shape. */
export function room(shape: Space, s: Stop) {
  const radius = (s.size * shape.scale) / 2;
  const half = ((s.other ? shape.edgeLabel : shape.label) / 200) * shape.least;
  const top = s.y + radius + GAP;
  return { x: (s.x / 100) * shape.least, y: s.y, radius, half, top, bottom: top + (s.small ? (s.tall ? 2 : 1) * LINE + 2 * SMALL : 2 * LINE) };
}
type Room = ReturnType<typeof room>;

/** If the line from `p` to `q` stays off the mark, its ring and the label, `by` pixels more. */
function misses(p: Point, q: Point, r: Room, by = 0) {
  const [dx, dy] = [q.x - p.x, q.y - p.y];
  const near = Math.min(1, Math.max(0, ((r.x - p.x) * dx + (r.y - p.y) * dy) / (dx * dx + dy * dy || 1)));
  if (Math.hypot(p.x + near * dx - r.x, p.y + near * dy - r.y) < r.radius + RING + 1 + by) return false;
  // The part of the line that is level with the label, and then what of it is beside it.
  let [from, to] = [0, 1];
  for (const [start, step, least, most] of [[p.y, dy, r.top, r.bottom], [p.x, dx, r.x - r.half, r.x + r.half]]) {
    const [low, high] = [least - by, most + by];
    if (!step) {
      if (start <= low || start >= high) return true;
      continue;
    }
    const [a, b] = [(low - start) / step, (high - start) / step];
    from = Math.max(from, Math.min(a, b));
    to = Math.min(to, Math.max(a, b));
  }
  return from >= to;
}

const at = (shape: Space, p: Point) => `${+((p.x / shape.least) * 100).toFixed(3)} ${+p.y.toFixed(2)}`;

/** A line through these points, with its corners round as far as that stays clear. */
function rounded(shape: Space, line: Point[], clear: (p: Point, q: Point) => boolean) {
  let d = `M${at(shape, line[0])}`;
  for (let n = 1; n < line.length - 1; n++) {
    const [before, corner, after] = [line[n - 1], line[n], line[n + 1]];
    const toward = (p: Point, by: number) => {
      const share = Math.min(0.5, by / (Math.hypot(p.x - corner.x, p.y - corner.y) || 1));
      return { x: corner.x + (p.x - corner.x) * share, y: corner.y + (p.y - corner.y) * share };
    };
    const round = [40, 20, 10, 5].find((by) => {
      const [p, q] = [toward(before, by), toward(after, by)];
      const curve = [0, 0.25, 0.5, 0.75, 1].map((t) => ({
        x: (1 - t) ** 2 * p.x + 2 * t * (1 - t) * corner.x + t ** 2 * q.x,
        y: (1 - t) ** 2 * p.y + 2 * t * (1 - t) * corner.y + t ** 2 * q.y,
      }));
      return curve.every((c, i) => !i || clear(curve[i - 1], c));
    });
    d += round ? `L${at(shape, toward(before, round))}Q${at(shape, corner)} ${at(shape, toward(after, round))}` : `L${at(shape, corner)}`;
  }
  return d + `L${at(shape, line.at(-1)!)}`;
}

/**
 * Draws links between the items on one board, each as the `d` of a path. It counts on the
 * narrowest board of the shape, where a mark takes the largest share of the width, so a
 * route holds at every width.
 */
export function router<S extends Stop>(shape: GroupShape, stops: S[]) {
  const rooms = new Map(stops.map((s) => [s, room(shape, s)]));
  const rowOf = (y: number) => (y - shape.top) / shape.row;
  /** What a row holds, from the top of its rings to the foot of its labels. */
  const rows = new Map<number, { all: Room[]; top: number; bottom: number }>();
  for (const r of rooms.values()) {
    const row = rows.get(rowOf(r.y)) ?? { all: [], top: r.y, bottom: r.y };
    row.all.push(r);
    row.top = Math.min(row.top, r.y - r.radius - RING);
    row.bottom = Math.max(row.bottom, r.bottom);
    rows.set(rowOf(r.y), row);
  }
  const pitch = ((shape.to - shape.from) / (shape.columns + shape.stagger) / 100) * shape.least;

  /** The street above a row: under the labels of the row before, and over the marks of this one. */
  const street = (row: number, lane: number) => {
    const y = shape.top + row * shape.row;
    const low = rows.get(row - 1)?.bottom ?? (row ? y - shape.row : 0);
    const high = Math.max(low + 3, rows.get(row)?.top ?? y);
    return low + (high - low) * (0.2 + 0.6 * lane);
  };
  /** The gate of a row that is nearest to `x`. Between two labels there is little room. */
  const gate = (row: number, x: number, lane: number) => {
    const first = (shape.from / 100) * shape.least + (row % 2) * shape.stagger * pitch;
    const free = pitch - (shape.label / 100) * shape.least;
    const column = Math.min(shape.columns, Math.max(shape.from ? 0 : 1, Math.round((x - first) / pitch)));
    return first + column * pitch + (lane - 0.5) * 0.6 * free;
  };

  let bent = 0;
  return (from: S, to: S) => {
    const [a, b] = [rooms.get(from)!, rooms.get(to)!].sort((p, q) => p.y - q.y);
    const clear = (p: Point, q: Point) => {
      const [up, down] = p.y < q.y ? [p, q] : [q, p];
      const last = Math.ceil(rowOf(down.y));
      for (let n = Math.floor(rowOf(up.y)); n <= last; n++) {
        const row = rows.get(n);
        if (!row || row.bottom < up.y || row.top - 1 > down.y) continue;
        // Only what stands where the line crosses the row can be in its way.
        const x = (y: number) => up.x + (down.x - up.x) * Math.min(1, Math.max(0, (y - up.y) / (down.y - up.y)));
        const [from, to] = down.y > up.y ? [x(row.top - 1), x(row.bottom)] : [up.x, down.x];
        const [left, right] = [Math.min(from, to), Math.max(from, to)];
        for (const r of row.all) {
          const reach = Math.max(r.half, r.radius + RING + 1);
          if (r.x + reach > left && r.x - reach < right && r !== a && r !== b && !misses(p, q, r)) return false;
        }
      }
      return true;
    };
    if (clear(a, b)) return rounded(shape, [a, b], clear);

    // Along the streets and through a gate of each row between. Two links that share a street
    // have lanes of their own in it, so they do not read as one.
    const lane = (0.5 + bent++ * 0.618) % 1;
    const way: Point[] = [a];
    const [start, end] = [rowOf(a.y), rowOf(b.y)];
    for (let row = Math.min(start + 1, end); row <= end; row++) {
      const y = street(row, lane);
      const { x } = way.at(-1)!;
      const ahead = a.x + ((b.x - a.x) * (shape.top + row * shape.row - a.y)) / (b.y - a.y);
      const next = row === end ? b.x : gate(row, ahead, lane);
      const steps = Math.max(1, Math.ceil(Math.abs(next - x) / (pitch / 4)));
      for (let n = 0; n <= steps; n++) way.push({ x: x + ((next - x) * n) / steps, y });
    }
    way.push(b);

    // The shortest line through these points that is clear. From one to the next always is.
    const best = way.map(() => ({ length: Infinity, before: -1 }));
    best[0].length = 0;
    for (let n = 1; n < way.length; n++)
      for (let i = Math.max(0, n - 16); i < n; i++) {
        const length = best[i].length + Math.hypot(way[n].x - way[i].x, way[n].y - way[i].y);
        if (length < best[n].length && (i === n - 1 || clear(way[i], way[n]))) best[n] = { length, before: i };
      }
    const line: Point[] = [];
    for (let n = way.length - 1; n >= 0; n = best[n].before) line.unshift(way[n]);
    return rounded(shape, line, clear);
  };
}

/** Where the middle of a line's words is, how wide they are, and what is lost in them. */
interface Place extends Point {
  wide: number;
  text: string;
  cost: number;
}
/** What it costs to leave a line without words. Cut or shorter ones cost 1 or 2. */
const NONE = 40;

/** If two lines' words leave each other alone. */
const apart = (p: Place, q: Place) => Math.abs(p.x - q.x) > (p.wide + q.wide) / 2 + 3 || Math.abs(p.y - q.y) > WORDS.high + 2;

/** A place for the words of each of these lines, off `taken` and off each other, with as
 * little lost as a short search finds. Each line's first is its best. */
function seat(lines: { i: number; places: Place[] }[], taken: Place[]) {
  const free = lines.map(({ i, places }) => ({ i, places: places.filter((p) => taken.every((t) => apart(p, t))) }))
    .sort((p, q) => p.places.length - q.places.length || p.i - q.i);
  let best: [number, Place][] = [], least = Infinity, steps = 0;
  const search = (n: number, put: [number, Place][], cost: number) => {
    if (cost >= least || steps++ > 4000) return;
    if (n === free.length) [best, least] = [put, cost];
    else {
      for (const p of free[n].places) if (put.every(([, t]) => apart(p, t))) search(n + 1, [...put, [free[n].i, p]], cost + p.cost);
      search(n + 1, put, cost + NONE);
    }
  };
  search(0, [], 0);
  return best;
}

/** A line to draw. Without words it has none on it. */
export interface Joined<S extends Stop> {
  from: S;
  to: S;
  words: string;
  /** What it says where its words have no room. These have their place before those of a
   * line without it, whose words are cut instead. */
  short?: string;
  /** One of yours, or one that says how two relate. Their words have a place before any other. */
  first?: boolean;
}

/** The words on a line: how high they are and how wide at most, with the space around them
 * and what a letter takes. `.km-edge` on the board of a small world sets these. Words cut
 * shorter than the last of `widths` would say too little. Words of how two relate say nothing
 * once they are cut (“wants to …”), so they keep most of their width or go: the list has them. */
const MOST = 0.75;
const WORDS = { high: 22, widths: [240, 170, 124, 92], around: 16, letter: 6.7 };
/** Where on a line its words can be, from one end to the other: best in its middle. */
const SPOTS = [0.5, 0.46, 0.54, 0.42, 0.58, 0.38, 0.62, 0.34, 0.66, 0.3, 0.7, 0.26, 0.74, 0.22, 0.78];

/**
 * Draws the lines of a board whose items stand around a middle, by the same rule: a line
 * touches no item but its two ends. A line with something in its way is the shortest one
 * round it. `words` is where the words of a line cover nothing, across in percent and down
 * in pixels, and how wide they may be there; none if there is no such place.
 */
export function around<S extends Stop>(shape: Space & { height: number }, stops: S[], lines: Joined<S>[]) {
  const rooms = stops.map((s) => room(shape, s));
  const inside = (p: Point) => p.x > 3 && p.x < shape.least - 3 && p.y > 3 && p.y < shape.height - 3;
  /** The ways round every item, `by` pixels off it, and what is between any two of the points. */
  const ways = (by: number) => {
    const points = [
      ...rooms,
      ...rooms.flatMap((r) => {
        const [far, half] = [(r.radius + RING + 2 + by) / Math.cos(Math.PI / 8), r.half + by + 1];
        const ring = Array.from({ length: 8 }, (_, n) => {
          const turn = ((n + 0.5) * Math.PI) / 4;
          return { x: r.x + far * Math.cos(turn), y: r.y + far * Math.sin(turn) };
        });
        const label = [r.top - by - 1, r.bottom + by + 1].flatMap((y) => [{ x: r.x - half, y }, { x: r.x + half, y }]);
        return [...ring, ...label];
      }).filter(inside),
    ] as Point[];
    const held = new Map<number, number>();
    /** The items between two points, a bit for each. */
    const between = (i: number, j: number) => {
      const key = i < j ? i * points.length + j : j * points.length + i;
      let bits = held.get(key);
      if (bits === undefined) held.set(key, (bits = rooms.reduce((sum, r, n) => (misses(points[i], points[j], r, by) ? sum : sum | (1 << n)), 0)));
      return bits;
    };
    return { points, between };
  };
  const lanes: ReturnType<typeof ways>[] = [];
  let bent = 0;
  const routes = lines.map(({ from, to }) => {
    const [a, b] = [stops.indexOf(from), stops.indexOf(to)];
    const ends = (1 << a) | (1 << b);
    const clear = (p: Point, q: Point) => rooms.every((r, n) => ends & (1 << n) || misses(p, q, r));
    if (clear(rooms[a], rooms[b])) return { line: [rooms[a], rooms[b]] as Point[], clear };
    // A line keeps clear of what it goes round, where there is room, so it does not read as
    // one that ends there. Two round the same item keep a little apart.
    const lane = 1 + (bent++ % 3);
    for (const n of [lane, 0]) {
      const { points, between } = (lanes[n] ??= ways(1 + 6 * n));
      const best = points.map(() => ({ length: Infinity, before: -1, done: false }));
      best[a].length = 0;
      for (;;) {
        let i = -1;
        best.forEach((p, k) => { if (!p.done && p.length < (best[i]?.length ?? Infinity)) i = k; });
        if (i < 0) break;
        if (i === b) {
          const line: Point[] = [];
          for (let k = b; k >= 0; k = best[k].before) line.unshift(points[k]);
          return { line, clear };
        }
        best[i].done = true;
        points.forEach((q, j) => {
          // The middle of another item is no place to turn.
          if (best[j].done || (j < rooms.length && j !== b)) return;
          const length = best[i].length + Math.hypot(q.x - points[i].x, q.y - points[i].y);
          if (length < best[j].length && !(between(i, j) & ~ends)) best[j] = { length, before: i, done: false };
        });
      }
    }
    return { line: [rooms[a], rooms[b]] as Point[], clear };
  });

  /** The point this far along a line, from 0 to 1. */
  const along = (line: Point[], share: number) => {
    const steps = line.slice(1).map((q, n) => Math.hypot(q.x - line[n].x, q.y - line[n].y));
    let left = share * steps.reduce((sum, s) => sum + s, 0);
    const n = Math.max(0, steps.findIndex((s) => (left <= s ? true : ((left -= s), false))));
    const [p, q, t] = [line[n], line[n + 1], left / (steps[n] || 1)];
    return { x: p.x + (q.x - p.x) * t, y: p.y + (q.y - p.y) * t };
  };
  const trails = routes.map(({ line }) => Array.from({ length: 61 }, (_, n) => along(line, n / 60)));
  /** Where words this wide cover no mark and no label. */
  const clearOf = (line: Point[], wide: number) =>
    SPOTS.map((share) => along(line, share)).filter(({ x, y }) =>
      x - wide / 2 > 3 && x + wide / 2 < shape.least - 3 &&
      rooms.every((r) => {
        const [dx, dy] = [Math.max(0, Math.abs(r.x - x) - wide / 2), Math.max(0, Math.abs(r.y - y) - WORDS.high / 2)];
        const beside = Math.abs(r.x - x) > r.half + wide / 2 || y + WORDS.high / 2 < r.top || y - WORDS.high / 2 > r.bottom;
        return beside && Math.hypot(dx, dy) > r.radius + RING;
      }));
  /** How wide words are. A letter of Chinese or Japanese is as wide as two. */
  const widthOf = (text: string) => [...text].reduce((sum, c) => sum + (c.codePointAt(0)! > 0x2e7f ? 2 : 1), 0) * WORDS.letter + WORDS.around;
  /** Where words can be on their line: where they hide the fewest lines first, then nearest
   * its middle. */
  const placesOf = (i: number, text: string, cost: number, most = Infinity): Place[] => {
    const wide = Math.min(most, widthOf(text));
    return clearOf(routes[i].line, wide).map((p, n) => ({
      p, n, crossed: trails.filter((trail, t) =>
        t !== i && trail.some((q) => Math.abs(q.x - p.x) < wide / 2 + 2 && Math.abs(q.y - p.y) < WORDS.high / 2 + 2)).length,
    })).sort((p, q) => p.crossed - q.crossed || p.n - q.n).map(({ p }) => ({ ...p, wide, text, cost }));
  };
  const put = new Map<number, Place>();
  for (const turn of [0, 1, 2]) {
    const rows = lines.flatMap(({ words, short, first }, i) => (words && turn === (first ? 0 : short ? 1 : 2) ? [{ i, places: short
      ? [...placesOf(i, words, 0), ...placesOf(i, short, 1)]
      : WORDS.widths.filter((most, n) => !n || (most < widthOf(words) && (!first || most > widthOf(words) * MOST))).flatMap((most, lost) => placesOf(i, words, lost, most)) }] : []));
    for (const [i, p] of seat(rows, [...put.values()])) put.set(i, p);
  }
  return routes.map(({ line, clear }, i) => {
    const p = put.get(i);
    return { d: rounded(shape, line, clear), words: p && { x: (p.x / shape.least) * 100, y: p.y, wide: p.wide, text: p.text } };
  });
}
