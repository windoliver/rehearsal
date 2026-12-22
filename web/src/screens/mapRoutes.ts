// Where a link runs on the board of a group (issue 328). It touches the mark or the label of
// no item but its two ends, so no item looks linked that is not. A link with nothing in its
// way is straight. Any other keeps to the streets: there is a free one above each row, and
// free gates between the places of a row. Nothing here moves an item.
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
}

/** Around a mark, under it, and one line of each size in a label: levels.css sets these. */
const RING = 5, GAP = 8, LINE = 15, SMALL = 14.5;

/** The room an item can take at most, on the narrowest board of its shape. */
export function room(shape: GroupShape, s: Stop) {
  const radius = (s.size * shape.scale) / 2;
  const half = ((s.other ? shape.edgeLabel : shape.label) / 200) * shape.least;
  const top = s.y + radius + GAP;
  return { x: (s.x / 100) * shape.least, y: s.y, radius, half, top, bottom: top + (s.small ? LINE + 2 * SMALL : 2 * LINE) };
}
type Room = ReturnType<typeof room>;

/** If the line from `p` to `q` stays off the mark, its ring and the label. */
function misses(p: Point, q: Point, r: Room) {
  const [dx, dy] = [q.x - p.x, q.y - p.y];
  const near = Math.min(1, Math.max(0, ((r.x - p.x) * dx + (r.y - p.y) * dy) / (dx * dx + dy * dy || 1)));
  if (Math.hypot(p.x + near * dx - r.x, p.y + near * dy - r.y) < r.radius + RING + 1) return false;
  // The part of the line that is level with the label, and then what of it is beside it.
  let [from, to] = [0, 1];
  for (const [start, step, low, high] of [[p.y, dy, r.top, r.bottom], [p.x, dx, r.x - r.half, r.x + r.half]]) {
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
    const at = (p: Point) => `${+((p.x / shape.least) * 100).toFixed(3)} ${+p.y.toFixed(2)}`;
    if (clear(a, b)) return `M${at(a)}L${at(b)}`;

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

    // Round the corners as far as that stays clear.
    let d = `M${at(line[0])}`;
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
      d += round ? `L${at(toward(before, round))}Q${at(corner)} ${at(toward(after, round))}` : `L${at(corner)}`;
    }
    return d + `L${at(b)}`;
  };
}
