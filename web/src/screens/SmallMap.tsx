// A world of `FEW` things or fewer on one board (#265), with you in the middle: who you
// exchange messages with, and who or what is linked to whom. A name says what it is about
// now, and a line how its two ends relate, where your agent read that from the records.
// Without that, a line says what it stands for. Chosen, it shows what is behind it beside
// the map. A dotted line joins two that no record has together. "You" is a view of your
// exchanges, never a contact or a relation of the model.
import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Link } from "../app/Link";
import { day } from "../time";
import { useView } from "../data/source";
import { Pixel } from "../parts/Pixel";
import type { EntityView, Graph, GraphLink, GraphNode, Insight, MapCaps } from "../view";
import { APART, isApart, isSomebody, through, worked, type Through } from "./apart";
import { inRecords, shortLabel, tieWords } from "./Connections";
import { openCounts, WithYou } from "./EntityDetails";
import { Concluded, pointed } from "./Knows";
import { markSize } from "./Importance";
import { across, Board, counted, entities, Mark, useArrival, type Came } from "./MapLevels";
import { AboutLink, arrow, useLegend, type Drawn } from "./links";
import { around, type Stop } from "./mapRoutes";
import { sentence } from "./decision/shared";

/** A board with a place in the middle and `seats` around it: across in percent of its
 * width, and down in pixels. A person's place never moves, so one more moves no other. A
 * thing stands by those it is tied to (`seated`). The first four go round the corners, so a line between the first two misses you, and each
 * four more even the picture out again. */
export const RINGS = {
  wide: {
    least: 504, label: 15, edgeLabel: 15, scale: 1, middle: { x: 50, y: 200 }, height: 460,
    seats: [[24.5, 70], [75.5, 70], [75.5, 330], [24.5, 330], [41, 46], [59, 356], [91.5, 142], [8.5, 272], [59, 46], [41, 356], [8.5, 142], [91.5, 272]],
  },
  narrow: {
    least: 260, label: 26, edgeLabel: 26, scale: 0.8, middle: { x: 50, y: 286 }, height: 629,
    seats: [[16, 160], [84, 160], [84, 412], [16, 412], [50, 40], [50, 532], [84, 286], [16, 286], [16, 40], [84, 532], [84, 40], [16, 532]],
  },
};
type Ring = (typeof RINGS)["wide"];
const YOU = 68;

/** A phone's board without the rows above and below that no one is in, so that a few are on
 * screen together. */
export function fitted(ring: Ring, places: number): Ring {
  if (ring.height !== RINGS.narrow.height) return ring;
  const rows = [ring.middle.y, ...ring.seats.slice(0, places).map(([, y]) => y)];
  const up = Math.min(...rows) - 40;
  return {
    ...ring, height: Math.max(...rows) - up + 97, middle: { ...ring.middle, y: ring.middle.y - up },
    seats: ring.seats.map(([x, y]) => [x, y - up]),
  };
}

/** The board's shape, with its width in steps, so that words get the room there is. */
function useRing(whole: RefObject<HTMLElement | null>, board: RefObject<HTMLElement | null>) {
  const [ring, set] = useState<Ring>(RINGS.wide);
  useLayoutEffect(() => {
    const measure = () => {
      // Where levels.css draws smaller marks and no words.
      const next = whole.current!.offsetWidth > 520 ? RINGS.wide : RINGS.narrow;
      const room = board.current!.offsetWidth - 2;
      const least = Math.max(next.least, room - (room % 40));
      set((last) => (last.height === next.height && last.least === least ? last : { ...next, least }));
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(whole.current!);
    return () => watch.disconnect();
  }, [whole, board]);
  return ring;
}

/** One line on the board: between two entities, or from you to one of them. */
interface Tie {
  key: string;
  /** Without one it is you. */
  from?: GraphNode;
  to: GraphNode;
  /** What the records or you say of the two. None on a line that counts your messages. */
  links: GraphLink[];
  words: string;
  /** What is open between you and them. The line says it in place of how much you wrote. */
  open?: string;
  /** A count alone, where the words have no room. */
  short?: string;
  /** How many messages, or things both are on, it stands for. */
  weight: number;
  /** Only records show it, and others are stronger. It is drawn while one of its ends is looked at. */
  more?: boolean;
  /** How the two relate, as your agent read it. The line says that in place of a count. */
  knows?: Insight;
  /** No record has them together, so the line is dotted. */
  apart?: boolean;
  /** The things both are on, when nothing else ties them. */
  via?: Through[];
}

/** What each thing is about now, in the words under its name. */
export function notesOf(graph: Graph) {
  const notes = new Map<string, string>();
  for (const topic of ["purpose", "role", "state", "focus"])
    for (const k of graph.knows ?? []) if (k.topic === topic && !k.old) notes.set(k.about, k.short);
  return notes;
}

/** Names up to this long take one line under a mark. */
const ONE_LINE = 11;

const onlyCounts = (t: Tie) => t.links.length > 0 && t.links.every((l) => l.known === "observed" && !isWork(l));

/** The seat of each entity. People have theirs in order. The things share the seats that are
 * left, each as near as they can all be to those they are tied to. */
export function seated(inside: string[], graph: Graph, ring: Ring): number[] {
  const at = inside.map((_, n) => n);
  const things = at.filter((n) => !isSomebody(graph.nodes.find((g) => g.id === inside[n])));
  const place = new Map(inside.map((id, n) => [id, n]));
  const pairs = [...graph.links.map((l) => [l.from, l.to]), ...(graph.knows ?? []).flatMap((k) => (k.topic === "between" ? [[k.about, k.with?.id]] : []))]
    .map((ends) => ends.map((id) => place.get(id ?? "")));
  const spot = (n?: number) => {
    const [x, y] = n === undefined ? [ring.middle.x, ring.middle.y] : ring.seats[at[n]];
    return [(x / 100) * ring.least, y];
  };
  const long = () => pairs.reduce((sum, [a, b]) => {
    const [[ax, ay], [bx, by]] = [spot(a), spot(b)];
    return sum + Math.hypot(ax - bx, ay - by);
  }, 0);
  const swap = (a: number, b: number) => { [at[a], at[b]] = [at[b], at[a]]; };
  for (let best = long(), better = true; better;) {
    better = false;
    for (const [i, a] of things.entries()) for (const b of things.slice(i + 1)) {
      swap(a, b);
      const next = long();
      if (next < best - 0.01) { best = next; better = true; } else swap(a, b);
    }
  }
  return at;
}

/** How many lines seen only in records are drawn, and how many of those have words. */
const SEEN = 8, NAMED = 6;

/** The lines of a small world: yours, to the most important first, then the links by how
 * they are known. Two entities have one line, however many links they have. */
export function tiesOf(graph: Graph, visible: Map<string, GraphNode>): { yours: Tie[]; others: Tie[] } {
  const invited = graph.nodes.filter((n) => n.totals.meetings > 0 && !graph.contacts.includes(n.id));
  const between = (graph.knows ?? []).filter((k) => k.topic === "between");
  const withYou = new Map(between.filter((k) => !k.with).map((k) => [k.about, k]));
  const near = new Set([...graph.contacts, ...invited.map((n) => n.id), ...withYou.keys()]);
  const yours = [...near].flatMap((id) => {
    const to = visible.get(id);
    if (!to) return [];
    const { sent, received, meetings } = to.totals;
    const messages = sent + received;
    const knows = withYou.get(id), [open] = openCounts(to.totals);
    const apart = isSomebody(to) && !messages && !meetings && !graph.contacts.includes(id);
    return [{
      key: "you|" + id, to, links: [], weight: messages || meetings, knows, apart,
      open: open ?? knows?.short,
      words: knows && !messages && !meetings ? knows.short : messages ? counted(messages, "message", "messages") : counted(meetings, "calendar event", "calendar events"),
      short: open ? open.replace("open ", "") : knows ? undefined : messages ? messages.toLocaleString("en") : counted(meetings, "event", "events"),
    }];
  }).sort((a, b) => a.to.place - b.to.place);
  const others = new Map<string, Tie>();
  const pair = (a: string, b: string) => [a, b].sort().join("|");
  const drawn = new Set(graph.links.filter((l) => l.drawn).map((l) => pair(l.from, l.to)));
  for (const k of between) {
    const [from, to] = [visible.get(k.about), k.with && visible.get(k.with.id)];
    if (!from || !to) continue;
    const key = pair(from.id, to.id);
    // Where a filter hides links, one that is not among those drawn stays hidden too.
    if (!graph.hidden || drawn.has(key)) others.set(key, { key, from, to, links: [], words: k.short, knows: k, weight: 1 });
  }
  let seen = 0;
  for (const l of graph.links) {
    const [from, to] = [visible.get(l.from), visible.get(l.to)];
    if (!l.drawn || !from || !to) continue;
    const key = pair(l.from, l.to);
    const tie = others.get(key);
    if (tie) {
      if (!tie.links.length) tie.weight = l.topics + (l.common?.records ?? 0);
      tie.links.push(l);
      continue;
    }
    const observed = l.known === "observed";
    const words = observed ? isWork(l) ? WORKS_ON : l.on ?? sentence(inRecords(l)[0]) : sentence(l.kind) + (l.known === "assumed" ? " (draft)" : "");
    // One of several names cut short says less than how many there are.
    const short = observed && !isWork(l) && l.topics > 1 ? onItsLine(l) : undefined;
    others.set(key, { key, from, to, links: [l], words, short, weight: l.topics + (l.common?.records ?? 0), more: observed && ++seen > SEEN });
  }
  for (const t of others.values()) {
    // Nobody is in contact with a project, so a line to one is never without it.
    t.apart = isSomebody(t.from) && isSomebody(t.to) && isApart(t.links);
    // Beside lines that say how two relate, one that only counts what both are on waits
    // until you look at an end of it.
    if (between.length && !t.knows && !t.apart && onlyCounts(t)) t.more = true;
  }
  for (const t of through(graph, visible)) {
    const [from, to] = t.ends;
    const key = pair(from.id, to.id);
    const tie = others.get(key);
    // Both lines to the thing are there to see, so this one waits until you look at an end.
    if (!tie) others.set(key, { key, from, to, links: [], words: "via " + shortLabel(t.on.name), weight: 1, apart: true, more: true, via: [t] });
    else if (tie.via) tie.via.push(t);
  }
  return { yours, others: [...others.values()] };
}

/** The lines with words on them. Beside words that say how two relate, a count of messages or
 * topics only takes their room, and the list beside the map still has it. */
export function withWords(ties: Tie[]) {
  const told = ties.some((t) => t.knows);
  let seen = 0;
  return new Set(ties.filter((t) =>
    t.knows || t.open || t.links.some((l) => l.known !== "observed") ? true
    : told ? !!t.via || t.links.some(isWork)
    : !t.links.length || ++seen <= NAMED).map((t) => t.key));
}

/** How the server words a link between somebody and what their own reports or work name. */
const WORKS_ON = "Works on";
const isWork = (l: { label?: string }) => !!l.label?.startsWith(WORKS_ON);

/** What two have together, short enough to stand on their line: "5 topics". */
export const onItsLine = (l: Pick<GraphLink, "together"> & { label?: string }) => isWork(l) ? WORKS_ON : l.together?.replace("shared ", "").split(", ")[0] ?? "in common";

export function SmallMap({ graph, visible, came, address, onDraw }: {
  graph: Graph;
  visible: Map<string, GraphNode>;
  came: Came;
  /** Where an entity opens. */
  address: (n: GraphNode) => string;
  /** Says what is on screen, for the legend. */
  onDraw: (drawn: Drawn[]) => void;
}) {
  const whole = useRef<HTMLDivElement>(null);
  const board = useRef<HTMLElement>(null);
  const shape = useRing(whole, board);
  const [picked, pick] = useState<string>();
  const [near, look] = useState<string>();
  useArrival(board, came, came.current?.entity ? [came.current.entity] : []);
  const me = graph.nodes.find((n) => n.you);
  const you = me?.id ?? "";
  // A hidden entity keeps its place, so showing the quiet ones moves nothing.
  const inside = graph.groups.flatMap((g) => g.inside).filter((id) => id !== me?.id);
  const ring = useMemo(() => fitted(shape, inside.length), [shape, inside.length]);
  const seats = useMemo(() => seated(inside, graph, ring), [graph, ring]);
  const notes = notesOf(graph);
  const spots = inside.flatMap((id, n) => {
    const node = visible.get(id);
    const [x, y] = ring.seats[seats[n]];
    return node ? [{ node, x, y, size: markSize(node.score), other: false, small: node.state === "quiet" || notes.has(id), tall: notes.has(id) && shortLabel(node.name).length > ONE_LINE }] : [];
  });
  const { yours, others } = tiesOf(graph, visible);
  const ties = [...yours, ...others];
  // Typing in the search draws this again. The lines stay until what is drawn changes.
  const drawn = JSON.stringify([spots.map((s) => [s.node.id, s.size]), ties.map((t) => [t.key, t.words])]);
  const lines = useMemo(() => {
    const middle: Stop = { ...ring.middle, size: YOU, other: false, small: false };
    const at = new Map<string, Stop>([...spots.map((s) => [s.node.id, s] as const), [you, middle]]);
    const named = withWords(ties);
    // What your agent read says which end it is of. A line from you is read to you.
    const said = (t: Tie, words: string) => {
      const [from, to] = [at.get(t.from?.id ?? you)!, at.get(t.to.id)!];
      if (!t.knows || words !== t.knows.short) return words;
      return t.from && t.knows.about === t.from.id ? pointed(words, from, to) : pointed(words, to, from);
    };
    const routes = around(ring, [middle, ...spots], ties.map((t) => ({ from: at.get(t.from?.id ?? you)!, to: at.get(t.to.id)!, words: named.has(t.key) ? said(t, t.open ?? t.words) : "", short: t.short, first: !t.from || !!t.knows })));
    return new Map(ties.map((t, n) => [t.key, routes[n]]));
  }, [ring, drawn]);
  const chosen = ties.find((t) => t.key === picked);
  const lit = (t: Tie) => (near === undefined ? t === chosen : [t.from?.id ?? you, t.to.id].includes(near));
  const shown = ties.filter((t) => !t.more || lit(t));
  useLegend(onDraw, [
    ...[...spots.map((s) => s.node), ...(me ? [me] : [])].map((n): Drawn => (n.scored ? "scored" : "unscored")),
    ...(yours.some((t) => !t.apart) ? ["yours" as const] : []),
    ...ties.flatMap((t) => (t.apart ? "apart" : t.links[0]?.known ?? [])),
  ]);
  const hidden = graph.nodes.length - visible.size;
  const seen = others.filter((t) => !t.more).length;
  // Only what the map leaves out, and why.
  const left = [
    hidden > 0 && `${visible.size.toLocaleString("en")} active, ${hidden.toLocaleString("en")} quiet and hidden`,
    seen < others.length && `${seen} of ${others.length} links between them drawn. Point at a name for all of its own`,
    graph.unlisted > 0 && `No line for ${counted(graph.unlisted, "pair", "pairs")}: all they share went to more than ${graph.caps.crowd} people`,
  ].filter(Boolean).join(" · ");
  const mark = (node: GraphNode, x: number, y: number, size: number) => (
    <Mark key={node.id} node={node} x={x} y={y} size={size} href={address(node)} look={look} note={notes.get(node.id)} />
  );
  return (
    <div className="km-workspace" ref={whole}>
      <Board
        name="Map"
        words={[
          `Map, ${entities(graph.nodes.length)}, with you in the middle`,
          hidden > 0 && `${hidden.toLocaleString("en")} quiet and hidden`,
          counted(yours.length, "line from you", "lines from you"),
          counted(seen, "link drawn", "links drawn"),
          "The list beside the map says what each one is",
        ].filter(Boolean).join(". ") + "."}
        height={ring.height}
        board={board}
        up={chosen && (() => pick(undefined))}
        foot={left && <span>{left}</span>}
      >
        <svg viewBox={`0 0 100 ${ring.height}`} preserveAspectRatio="none" aria-hidden="true" className="ml-lines" data-lit={shown.some(lit) || undefined}>
          {shown.map((t) => {
            const { d } = lines.get(t.key)!;
            return (
              <g key={t.key} data-active={lit(t) || undefined} data-tone={toneOf(t)}
                style={{ "--weight": (t.apart ? 2.6 : 1.4 + Math.min(2.6, Math.log2(Math.max(1, t.weight)) * 0.5)) + "px" } as CSSProperties}
                onClick={(e) => { e.stopPropagation(); pick(t.key); }}>
                <path className="ml-reach" d={d} vectorEffect="non-scaling-stroke" />
                <path data-known={t.apart ? "apart" : t.links[0]?.known} d={d} vectorEffect="non-scaling-stroke" />
              </g>
            );
          })}
        </svg>
        <div role="group" aria-label="Map">
          {me && visible.has(me.id) ? mark(me, ring.middle.x, ring.middle.y, YOU) : (
            <button type="button" className="ml-node ml-you" aria-pressed={!chosen} onClick={() => pick(undefined)}
              onPointerEnter={() => look(you)} onPointerLeave={() => look(undefined)}
              style={{ left: ring.middle.x + "%", top: ring.middle.y, "--size": YOU + "px" } as CSSProperties}>
              <span className="ml-dot" aria-hidden="true"><Pixel icon="you" /></span>
              <span className="ml-label"><b>You</b></span>
            </button>
          )}
          {[...spots].sort(across).map((s) => mark(s.node, s.x, s.y, s.size))}
        </div>
        {shown.map((t) => {
          const { words } = lines.get(t.key)!;
          return words && (
            <button type="button" key={t.key} className="km-edge" aria-label={`${title(t)} · ${t.words}`} title={t.words}
              aria-pressed={t === chosen} data-active={lit(t) || undefined}
              onClick={() => pick(t.key)} style={{ left: words.x + "%", top: words.y, maxWidth: words.wide }}>
              {words.text}
            </button>
          );
        })}
      </Board>
      <section className="km-detail" aria-label="Selected context" aria-live="polite" data-tone={chosen ? toneOf(chosen) : "entity"}>
        {chosen ? (
          <Behind key={chosen.key} tie={chosen} address={address} all={() => pick(undefined)} />
        ) : (
          <Everything yours={yours} others={others} caps={graph.caps} pick={pick} hidden={hidden} />
        )}
      </section>
    </div>
  );
}

const toneOf = (t: Tie) => (t.apart ? "model" : !t.from ? "entity" : !t.links.length ? "model" : t.links[0].known === "observed" ? "fact" : "model");
const title = (t: Tie) => `${t.from ? shortLabel(t.from.name) : "You"} ${t.apart ? "⋯" : t.links.length ? arrow(t.links[0]) : "↔"} ${shortLabel(t.to.name)}`;
const about = (t: Tie) => (t.knows ? [...(t.from ? [] : openCounts(t.to.totals)), t.knows.says].join(" · ") : t.links.length ? t.links.map(tieWords).join("; ") : t.via ? bothOn(t.via) : [
  ...openCounts(t.to.totals), t.words, t.to.exchanged && "last " + day(t.to.exchanged),
].filter(Boolean).join(" · "));

const bothOn = (via: Through[]) => "Both are on " + via.map((v) => shortLabel(v.on.name)).join(", ");

/** Every line in words, the first few until you ask for the rest. */
function Everything({ yours, others, caps, pick, hidden }: { yours: Tie[]; others: Tie[]; caps: MapCaps; pick: (key: string) => void; hidden: number }) {
  const row = (t: Tie): ReactNode => (
    <button type="button" key={t.key} onClick={() => pick(t.key)}>
      <b>{title(t)}</b>
      <small>{about(t)}</small>
    </button>
  );
  const list = (ties: Tie[], heading: string, most: number) => ties.length > 0 && (
    <>
      <h4>{heading}</h4>
      {ties.slice(0, most).map(row)}
      {ties.length > most && (
        <details>
          <summary>{ties.length - most} more</summary>
          {ties.slice(most).map(row)}
        </details>
      )}
    </>
  );
  return (
    <>
      <small className="km-kicker">Whole map</small>
      <h3>How they relate</h3>
      <p>
        {yours.length + others.length
          ? "Choose a line to see what is behind it, or a name to open it."
          : hidden ? "What was linked is quiet. Show quiet ones to see it."
          : "No matched conversations yet. Check the sender and recipients in Sources and review suggested contacts in World."}
      </p>
      <div className="km-index">
        {list(yours, "You and them, most important first", caps.contacts)}
        {list(others.filter((t) => t.apart), APART + ", still tied", caps.shared)}
        {list(others.filter((t) => !t.apart), "Between them", caps.shared)}
      </div>
    </>
  );
}

/** What is behind one line. */
function Behind({ tie: t, address, all }: { tie: Tie; address: (n: GraphNode) => string; all: () => void }) {
  return (
    <>
      <small className="km-kicker">{t.apart ? APART : t.from ? "Link" : "You and them"}</small>
      {(t.knows || t.via) && <h3>{title(t)}</h3>}
      {t.knows && <Concluded k={t.knows} />}
      {t.apart && <p><small>{worked(t.from ? "the two" : "you two")}</small></p>}
      {t.via ? (
        <>
          <p>{bothOn(t.via)}.</p>
          {t.via.flatMap((v) => v.links.map((l, n) => {
            const [who, thing] = [v.ends[n], v.on];
            const [from, to] = l.from === who.id ? [who, thing] : [thing, who];
            return <AboutLink key={v.on.id + who.id} l={{ ...l, relation: l.kind }} from={from} to={to} behind={false} />;
          }))}
        </>
      ) : t.from ? (
        t.links.map((l, i) => {
          const [from, to] = l.from === t.to.id ? [t.to, t.from!] : [t.from!, t.to];
          return <AboutLink key={i} l={{ ...l, relation: l.kind }} from={from} to={to} behind={i === 0} />;
        })
      ) : (
        <Exchanged node={t.to} />
      )}
      <div className="km-pages">
        {[t.from, t.to].map((n) => n && <Link key={n.id} className="btn" href={address(n)}>Open {shortLabel(n.name)}</Link>)}
        <button type="button" className="btn" onClick={all}>All links</button>
      </div>
    </>
  );
}

function Exchanged({ node }: { node: GraphNode }) {
  const state = useView<EntityView>("entity", node.id);
  if (state.status === "loading") return <p role="status">Loading what you exchanged…</p>;
  if (state.status === "failed") return <p role="alert">{state.error}</p>;
  return state.view.overview ? <WithYou view={state.view} /> : null;
}
