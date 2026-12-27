// The map in levels (#164): every group, then the entities of one group. The last level is
// one entity, which KnowledgeMap.tsx draws. A world of `FEW` or fewer has no group level:
// SmallMap.tsx draws every entity by name (#265). The server counts and ranks, and gives each
// group and entity a place. This file says where on the board a place is, so one more
// entity moves nothing else.
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Link } from "../app/Link";
import { useLocation } from "../app/router";
import { isLive, useView } from "../data/source";
import { kindIcon, Pixel } from "../parts/Pixel";
import type { FoundTopics, Graph, GraphGroup, GraphNode, Panel } from "../view";
import { shortLabel } from "./Connections";
import { quietLabel } from "./EntityDetails";
import { markSize } from "./Importance";
import { mapUrl, useLegend, type Drawn } from "./links";
import { router } from "./mapRoutes";
import "../styles/levels.css";

/** What an address of the map says: the level, and what is chosen there. */
export interface Spot {
  /** A group, by its id. Without one, and without an entity, every group is drawn. */
  group?: string;
  /** Draw the whole group, not only its first entities. */
  all?: boolean;
  /** The entity to mark in its group. */
  at?: string;
  /** An entity, by its id. */
  focus?: string;
  /** Show what is attached to it. */
  open?: boolean;
  /** The topic to show there. */
  topic?: string;
  /** The open request or promise to show there, by its id. */
  item?: string;
  quiet?: boolean;
}

/** The fields of a `Spot`, as an address has them. A change in one keeps the map mounted. */
export const SPOT = ["group", "all", "at", "focus", "open", "topic", "item", "quiet"] as const;

/** The address of a spot. The link filters in this one go along (#168). */
export function spotUrl(search: string, spot: Spot = {}) {
  const fields = new URLSearchParams();
  for (const name of SPOT) {
    const value = spot[name];
    if (value) fields.set(name, value === true ? "1" : value);
  }
  return mapUrl(search, fields.toString());
}

export function useMapUrl() {
  const { search } = useLocation();
  return (spot?: Spot) => spotUrl(search, spot);
}

/** How a board is divided: across in percent of its width, and down in pixels. */
interface Shape {
  columns: number;
  from: number;
  to: number;
  /** How far every second row is set to the right, in columns. */
  stagger: number;
  /** The columns at the edge, for entities of other groups. */
  edges: number[];
  row: number;
  top: number;
}

/** The board of a group has links, and a link has to know what is in its way (`router`). */
export interface GroupShape extends Shape {
  /** The narrowest board with this shape, in pixels inside its border. */
  least: number;
  /** The widest a label gets, in percent of the board, and one at its edge: levels.css sets both. */
  label: number;
  edgeLabel: number;
  /** How large a mark is drawn, as a share of its size: levels.css sets this too. */
  scale: number;
}

export const SHAPES = {
  mapWide: { columns: 4, from: 0, to: 100, stagger: 0, edges: [], row: 216, top: 92 },
  mapMedium: { columns: 3, from: 0, to: 100, stagger: 0, edges: [], row: 216, top: 92 },
  mapNarrow: { columns: 2, from: 0, to: 100, stagger: 0, edges: [], row: 172, top: 72 },
  // A row has room for the largest mark (`markSize`), so a score moves no entity.
  wide: { columns: 6, from: 15, to: 85, stagger: 0.5, edges: [7, 93], row: 128, top: 48, least: 804, label: 9.5, edgeLabel: 12, scale: 1 },
  medium: { columns: 4, from: 17, to: 83, stagger: 0.5, edges: [8, 92], row: 128, top: 48, least: 519, label: 14, edgeLabel: 14, scale: 1 },
  narrow: { columns: 3, from: 0, to: 76, stagger: 0, edges: [88], row: 112, top: 40, least: 260, label: 24, edgeLabel: 22, scale: 0.8 },
} satisfies Record<string, Shape | GroupShape>;

/** Where place `n` is, from 0. A row fills from the middle out, so a few stand together. */
export function seat(shape: Shape, n: number) {
  const row = Math.trunc(n / shape.columns);
  const step = Math.ceil((n % shape.columns) / 2);
  const column = Math.trunc((shape.columns - 1) / 2) + ((n % shape.columns) % 2 ? step : -step);
  const across = (column + 0.5 + (row % 2) * shape.stagger) / (shape.columns + shape.stagger);
  return { x: shape.from + (shape.to - shape.from) * across, y: shape.top + row * shape.row };
}

/** Where place `n` at the edge is, from 0. */
export function edgeSeat(shape: Shape, n: number) {
  const { edges, top, row } = shape;
  return { x: edges[n % edges.length], y: top + Math.trunc(n / edges.length) * row };
}

/** The most entities a world has for the map to draw them all by name, with no groups. */
export const FEW = 12;

/** The width of a group in pixels. It depends on its own count alone. */
export const bubble = (entities: number) => 44 + 10 * Math.log2(Math.max(1, entities));

/** The shape that fits the board, measured before the first paint. */
function useShape<S extends Shape>(board: RefObject<HTMLElement | null>, [wide, medium, narrow]: S[]): S {
  const [size, set] = useState(0);
  useLayoutEffect(() => {
    const measure = () => {
      // With its border, as the container queries in levels.css measure it.
      const width = board.current!.offsetWidth;
      set(width > 805 ? 0 : width > 520 ? 1 : 2);
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(board.current!);
    return () => watch.disconnect();
  }, [board]);
  return [wide, medium, narrow][size];
}

/** Escape goes up one level, or folds what is open. A field or a dialog has its own use for it. */
export function useEscape(go: (() => void) | undefined) {
  useEffect(() => {
    if (!go) return;
    const key = (e: KeyboardEvent) => {
      const own = e.target instanceof Element && e.target.closest("input:not([type=checkbox]), textarea, select, dialog, [role=dialog]");
      if (e.key === "Escape" && !e.defaultPrevented && !own) go();
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [go]);
}

/** Where you were on the map before this level. */
export type Came = RefObject<{ group?: string; entity?: string } | null>;

/**
 * What you chose on the last level is gone, and the keyboard focus with it. Take it to
 * what you came from or, if that is not here, to the board. It stays on a control that is
 * still here, such as the switch for quiet entities.
 */
export function useArrival(board: RefObject<HTMLElement | null>, came: Came, marks: string[]) {
  const first = useRef(marks);
  useEffect(() => {
    if (document.activeElement !== document.body) return;
    const nodes = [...board.current!.querySelectorAll<HTMLElement>("[data-node], [data-group]")];
    const named = (id: string) => nodes.find((n) => id === (n.dataset.node ?? n.dataset.group));
    const to = first.current.map(named).find(Boolean);
    if (to) to.focus();
    else if (came.current) board.current!.focus({ preventScroll: true });
  }, [board, came]);
}

export const counted = (n: number, one: string, many: string) => n.toLocaleString("en") + " " + (n === 1 ? one : many);
/** How many people, projects and things a group holds (issue 273: never "entities"). */
export const entities = (n: number) => n.toLocaleString("en") + " inside";

/** `Map › Group › Entity`. Each part but the last goes back to its level. */
export function Crumbs({ group, entity, quiet }: { group?: GraphGroup; entity?: GraphNode; quiet: boolean }) {
  const to = useMapUrl();
  const steps = [
    { name: "Map", href: to({ quiet }) },
    ...(group ? [{ name: group.name, href: to({ group: group.id, quiet }) }] : []),
    ...(entity ? [{ name: shortLabel(entity.name), href: "" }] : []),
  ];
  // On the whole map there is nowhere to go back to.
  if (steps.length === 1) return null;
  return (
    <nav className="ml-crumbs" aria-label="Breadcrumb">
      <ol>
        {steps.map(({ name, href }, i) => (
          <li key={i}>
            {i > 0 && <i aria-hidden="true"> › </i>}
            {i + 1 < steps.length ? <Link href={href}>{name}</Link> : <span aria-current="page">{name}</span>}
          </li>
        ))}
      </ol>
    </nav>
  );
}

/** A board, its words for a screen reader, and a line under it. */
export function Board({ name, words, height, board, up, children, foot }: {
  name: string;
  words: string;
  height: number;
  board: RefObject<HTMLElement | null>;
  up?: () => void;
  children: ReactNode;
  foot: ReactNode;
}) {
  const id = useId();
  useEscape(up);
  return (
    <section className="km-board ml-board" aria-label={name} aria-describedby={id} tabIndex={-1} ref={board}>
      <p className="sr-only" id={id}>{words}</p>
      <div className="km-plane" style={{ height }} onClick={up && ((e) => !(e.target as Element).closest("a, button") && up())}>
        {children}
      </div>
      {foot && <div className="km-guide">{foot}</div>}
    </section>
  );
}

/** Read across and down, so Tab follows what the eye sees. */
export const across = (a: { x: number; y: number }, b: { x: number; y: number }) => a.y - b.y || a.x - b.x;

/** An entity on a board: its mark, as large as its score says, and its name under it. */
export function Mark({ node: n, x, y, size, href, from, at, look, note }: {
  node: GraphNode;
  x: number;
  y: number;
  size: number;
  href: string;
  /** The name of its group, for one drawn at the edge of another. */
  from?: string;
  at?: boolean;
  /** Says which one the pointer or the keyboard is on, and when it leaves. */
  look?: (id?: string) => void;
  /** What it is about now, in a few words under the name. */
  note?: string;
}) {
  const icon = n.you ? "you" : kindIcon(n.kind);
  const known = [quietLabel(n), !n.scored && "Assumed, not scored yet"].filter(Boolean).join(". ");
  const [on, off] = [look && (() => look(n.id)), look && (() => look())];
  return (
    <Link
      href={href}
      className="ml-node"
      data-node={n.id}
      data-scored={String(n.scored)}
      data-quiet={n.state === "quiet" || undefined}
      data-outside={from !== undefined || undefined}
      aria-label={from === undefined ? n.name : `${n.name}, in ${from}`}
      aria-description={known || undefined}
      aria-current={at || undefined}
      title={[n.name, n.kind, known].filter(Boolean).join(" · ")}
      style={{ left: x + "%", top: y, "--size": size + "px" } as CSSProperties}
      onPointerEnter={on}
      onPointerLeave={off}
      onFocus={on}
      onBlur={off}
    >
      <span className="ml-dot" aria-hidden="true">{icon ? <Pixel icon={icon} /> : "◆"}</span>
      <span className="ml-label">
        <b>{shortLabel(n.name)}</b>
        {from !== undefined ? <small>{from}</small> : n.state === "quiet" ? <small>{quietLabel(n)}</small> : note && <small data-note>{note}</small>}
      </span>
    </Link>
  );
}

/** The first level: every group, larger with more inside. */
export function AllGroups({ graph, quiet, came }: { graph: Graph; quiet: boolean; came: Came }) {
  const to = useMapUrl();
  const board = useRef<HTMLElement>(null);
  const shape = useShape(board, [SHAPES.mapWide, SHAPES.mapMedium, SHAPES.mapNarrow]);
  useArrival(board, came, came.current?.group ? [came.current.group] : []);
  const drawn = graph.groups.map((g, n) => ({ g, ...seat(shape, n) })).sort(across);
  return (
    <Board
      name="Map"
      words={graph.description}
      height={Math.ceil(graph.groups.length / shape.columns) * shape.row}
      board={board}
      foot={<span>{counted(graph.groups.length, "group", "groups")} · {graph.nodes.length.toLocaleString("en")} in all.</span>}
    >
      {drawn.map(({ g, x, y }) => (
        <Link
          key={g.id}
          href={to({ group: g.id, quiet })}
          className="ml-group"
          data-group={g.id}
          data-quiet={g.active === 0 || undefined}
          title={g.about || undefined}
          aria-label={`${g.name}, ${entities(g.entities)}${g.quiet ? `, ${g.quiet.toLocaleString("en")} quiet` : ""}`}
          style={{ left: x + "%", top: y, "--size": bubble(g.entities) + "px" } as CSSProperties}
        >
          <span className="ml-size">{g.entities.toLocaleString("en")}</span>
          <span className="ml-name">
            <b>{g.name}</b>
            {g.quiet > 0 && <small>{g.quiet.toLocaleString("en")} quiet</small>}
          </span>
        </Link>
      ))}
    </Board>
  );
}

/** The second level: the entities of one group, and at its edge those that link into it. */
export function OneGroup({ graph, group, visible, all, at, quiet, came, address, up, onDraw }: {
  graph: Graph;
  group: GraphGroup;
  visible: Map<string, GraphNode>;
  all: boolean;
  at?: string;
  quiet: boolean;
  came: Came;
  /** Where an entity of this group opens. */
  address: (n: GraphNode) => string;
  up?: () => void;
  /** Says what is on screen, for the legend. */
  onDraw: (drawn: Drawn[]) => void;
}) {
  const to = useMapUrl();
  const board = useRef<HTMLElement>(null);
  const shape = useShape(board, [SHAPES.wide, SHAPES.medium, SHAPES.narrow]);
  const { group: most, outside: edge } = graph.caps;
  // An entity that is marked is drawn, wherever its place is.
  const whole = all || (!!at && group.inside.indexOf(at) >= most);
  useArrival(board, came, [came.current?.entity, at].filter((id) => id !== undefined));
  // A hidden entity keeps its place, so showing the quiet ones moves nothing.
  const seats = (ids: string[], cap: number, where: typeof seat, other: boolean) =>
    ids.flatMap((id, n) => {
      const node = visible.get(id);
      return node ? [{ node, first: n < cap, other, size: markSize(node.score), small: other || node.state === "quiet", ...where(shape, n) }] : [];
    });
  const inside = seats(group.inside, most, seat, false);
  const outside = seats(group.outside, edge, edgeSeat, true);
  const shown = (list: typeof inside) => (whole ? list : list.filter((s) => s.first));
  const [here, around] = [shown(inside), shown(outside)];
  const spots = new Map([...here, ...around].map((s) => [s.node.id, s]));
  // Typing in the search draws this again. The routes stay until what is drawn changes.
  const ids = [...spots.keys()].join("\n");
  const { paths, links } = useMemo(() => {
    const paths = { confirmed: "", observed: "", assumed: "" };
    const route = router(shape, [...spots.values()]);
    let links = 0;
    for (const l of graph.links) {
      // The server says what the filters keep. An entity stays where it is without its link.
      if (!l.drawn) continue;
      const a = spots.get(l.from), b = spots.get(l.to);
      // What two entities of other groups share is drawn in their own groups.
      if (!a || !b || (a.other && b.other)) continue;
      paths[l.known] += route(a, b);
      links++;
    }
    return { paths, links };
  }, [graph, shape, ids]);
  const kinds = (["observed", "confirmed", "assumed"] as const).filter((known) => paths[known]);
  useLegend(onDraw, [...[...spots.values()].map((s): Drawn => (s.node.scored ? "scored" : "unscored")), ...kinds]);
  const height = Math.max(shape.row, ...[...spots.values()].map((s) => s.y + shape.row - shape.top + 8));
  const groupOf = (n: GraphNode) => graph.groups.find((g) => g.id === n.group)!.name;
  const hidden = group.entities - inside.length;
  const some = (part: number, of: number, what: string) => `${part < of ? part.toLocaleString("en") + " of " : ""}${of.toLocaleString("en")} ${what}`;
  const words = [
    `${group.name}, ${entities(group.entities)}`,
    group.about,
    hidden > 0 && `${hidden.toLocaleString("en")} quiet and hidden`,
    here.length < inside.length && `${here.length} of ${inside.length.toLocaleString("en")} drawn`,
    counted(links, "link drawn", "links drawn"),
    around.length
      ? `${outside.length.toLocaleString("en")} from other groups link here: ` +
        around.slice(0, edge).map(({ node }) => `${node.name}, ${groupOf(node)}`).join("; ") + (outside.length > edge ? "; and more" : "")
      : "None from another group links here",
  ].filter(Boolean).join(". ") + ".";
  const node = ({ node: n, x, y, size }: (typeof inside)[number], other: boolean) => (
    <Mark key={n.id} node={n} x={x} y={y} size={size} from={other ? groupOf(n) : undefined} at={at === n.id}
      href={other ? to({ group: n.group, at: n.id, quiet }) : address(n)} />
  );
  const inFull = inside.some((s) => !s.first), edgeInFull = outside.some((s) => !s.first);
  return (
    <Board
      name={group.name}
      words={words}
      height={height}
      board={board}
      up={up}
      foot={
        <>
          <span>
            {some(here.length, inside.length, hidden > 0 ? "active" : "inside")}
            {hidden > 0 && ` · ${hidden.toLocaleString("en")} quiet and hidden`}
            {outside.length > 0 && ` · ${some(around.length, outside.length, "from other groups")}`}
          </span>
          {(inFull || edgeInFull) && (
            <Link className="btn" href={to({ group: group.id, all: !whole, quiet })}>
              {whole ? "Show the first " + most : inFull ? "Show all " + inside.length.toLocaleString("en") : `Show all ${outside.length.toLocaleString("en")} from other groups`}
            </Link>
          )}
        </>
      }
    >
      <svg viewBox={`0 0 100 ${height}`} preserveAspectRatio="none" aria-hidden="true">
        {kinds.map((known) => (
          <path key={known} data-known={known} data-tone={known === "observed" ? "fact" : "model"} d={paths[known]} vectorEffect="non-scaling-stroke" />
        ))}
      </svg>
      {!here.length && <p className="ml-none" role="status">Nothing here is active. Show quiet ones to see what is inside.</p>}
      <div role="group" aria-label={group.name}>{here.sort(across).map((s) => node(s, false))}</div>
      {around.length > 0 && <div role="group" aria-label="From other groups">{around.sort(across).map((s) => node(s, true))}</div>}
    </Board>
  );
}

/** The topics with these words, once the typing stops. Nothing until the answer is for them. */
export function useTopics(words: string): FoundTopics | undefined {
  const [wanted, want] = useState("");
  useEffect(() => {
    const wait = setTimeout(() => want(words), 200);
    return () => clearTimeout(wait);
  }, [words]);
  const query = useCallback(() => "?words=" + encodeURIComponent(wanted), [wanted]);
  const found = useView<Panel<FoundTopics>>("world/topics", undefined, undefined, query, isLive() && wanted !== "");
  return found.status === "ready" && found.view.status === "ready" && found.view.data.words === words ? found.view.data : undefined;
}
