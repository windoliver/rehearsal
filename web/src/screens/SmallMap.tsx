// A world of `FEW` things or fewer on one board (#265), with you in the middle: who you
// exchange messages with, and who or what is linked to whom. A line says what it stands
// for. Chosen, it shows what is behind it beside the map. "You" is a view of your
// exchanges, never a contact or a relation of the model.
import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Link } from "../app/Link";
import { day } from "../time";
import { useView } from "../data/source";
import { Pixel } from "../parts/Pixel";
import type { EntityView, Graph, GraphLink, GraphNode, MapCaps } from "../view";
import { inRecords, shortLabel, tieWords } from "./Connections";
import { openCounts, WithYou } from "./EntityDetails";
import { markSize } from "./Importance";
import { across, Board, counted, entities, Mark, useArrival, type Came } from "./MapLevels";
import { AboutLink, arrow, useLegend, type Drawn } from "./links";
import { around, type Stop } from "./mapRoutes";
import { sentence } from "./decision/shared";

/** A board with a place in the middle and `seats` around it: across in percent of its
 * width, and down in pixels. A place never moves, so one more entity moves no other. The
 * first four go round the corners, so a line between the first two misses you, and each
 * four more even the picture out again. */
export const RINGS = {
  wide: {
    least: 504, label: 15, edgeLabel: 15, scale: 1, middle: { x: 50, y: 200 }, height: 450,
    seats: [[24.5, 70], [75.5, 70], [75.5, 330], [24.5, 330], [41, 46], [59, 356], [91.5, 142], [8.5, 272], [59, 46], [41, 356], [8.5, 142], [91.5, 272]],
  },
  narrow: {
    least: 260, label: 26, edgeLabel: 26, scale: 0.8, middle: { x: 50, y: 286 }, height: 620,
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
    ...ring, height: Math.max(...rows) - up + 88, middle: { ...ring.middle, y: ring.middle.y - up },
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
}

/** How many lines seen only in records are drawn, and how many of those have words. */
const SEEN = 8, NAMED = 6;

/** The lines of a small world: yours, to the most important first, then the links by how
 * they are known. Two entities have one line, however many links they have. */
export function tiesOf(graph: Graph, visible: Map<string, GraphNode>): { yours: Tie[]; others: Tie[] } {
  const invited = graph.nodes.filter((n) => n.totals.meetings > 0 && !graph.contacts.includes(n.id));
  const yours = [...graph.contacts, ...invited.map((n) => n.id)].flatMap((id) => {
    const to = visible.get(id);
    if (!to) return [];
    const { sent, received, meetings } = to.totals;
    const messages = sent + received;
    return [{
      key: "you|" + id, to, links: [], weight: messages || meetings,
      open: openCounts(to.totals)[0],
      words: messages ? counted(messages, "message", "messages") : counted(meetings, "calendar event", "calendar events"),
      short: messages ? messages.toLocaleString("en") : counted(meetings, "event", "events"),
    }];
  }).sort((a, b) => a.to.place - b.to.place);
  const others = new Map<string, Tie>();
  let seen = 0;
  for (const l of graph.links) {
    const [from, to] = [visible.get(l.from), visible.get(l.to)];
    if (!l.drawn || !from || !to) continue;
    const key = [l.from, l.to].sort().join("|");
    const tie = others.get(key);
    if (tie) {
      tie.links.push(l);
      continue;
    }
    const observed = l.known === "observed";
    const words = observed ? isWork(l) ? WORKS_ON : l.on ?? sentence(inRecords(l)[0]) : sentence(l.kind) + (l.known === "assumed" ? " (draft)" : "");
    // One of several names cut short says less than how many there are.
    const short = observed && !isWork(l) && l.topics > 1 ? onItsLine(l) : undefined;
    others.set(key, { key, from, to, links: [l], words, short, weight: l.topics + (l.common?.records ?? 0), more: observed && ++seen > SEEN });
  }
  return { yours, others: [...others.values()] };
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
  const spots = inside.flatMap((id, n) => {
    const node = visible.get(id);
    const [x, y] = ring.seats[n];
    return node ? [{ node, x, y, size: markSize(node.score), other: false, small: node.state === "quiet" }] : [];
  });
  const { yours, others } = tiesOf(graph, visible);
  const ties = [...yours, ...others];
  // Typing in the search draws this again. The lines stay until what is drawn changes.
  const drawn = JSON.stringify([spots.map((s) => [s.node.id, s.size]), ties.map((t) => [t.key, t.words])]);
  const lines = useMemo(() => {
    const middle: Stop = { ...ring.middle, size: YOU, other: false, small: false };
    const at = new Map<string, Stop>([...spots.map((s) => [s.node.id, s] as const), [you, middle]]);
    let seen = 0;
    const named = (t: Tie) => !t.links.length || t.links[0].known !== "observed" || ++seen <= NAMED;
    const routes = around(ring, [middle, ...spots], ties.map((t) => ({ from: at.get(t.from?.id ?? you)!, to: at.get(t.to.id)!, words: named(t) ? t.open ?? t.words : "", short: t.open ?? t.short, yours: !t.from })));
    return new Map(ties.map((t, n) => [t.key, routes[n]]));
  }, [ring, drawn]);
  const chosen = ties.find((t) => t.key === picked);
  const lit = (t: Tie) => (near === undefined ? t === chosen : [t.from?.id ?? you, t.to.id].includes(near));
  const shown = ties.filter((t) => !t.more || lit(t));
  useLegend(onDraw, [
    ...[...spots.map((s) => s.node), ...(me ? [me] : [])].map((n): Drawn => (n.scored ? "scored" : "unscored")),
    ...(yours.length ? ["yours" as const] : []),
    ...others.map((t) => t.links[0].known),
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
    <Mark key={node.id} node={node} x={x} y={y} size={size} href={address(node)} look={look} />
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
                style={{ "--weight": 1.4 + Math.min(4, Math.log2(Math.max(1, t.weight)) * 0.8) + "px" } as CSSProperties}
                onClick={(e) => { e.stopPropagation(); pick(t.key); }}>
                <path className="ml-reach" d={d} vectorEffect="non-scaling-stroke" />
                <path data-known={t.links[0]?.known} d={d} vectorEffect="non-scaling-stroke" />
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

const toneOf = (t: Tie) => (!t.links.length ? "entity" : t.links[0].known === "observed" ? "fact" : "model");
const title = (t: Tie) => `${t.from ? shortLabel(t.from.name) : "You"} ${t.links.length ? arrow(t.links[0]) : "↔"} ${shortLabel(t.to.name)}`;
const about = (t: Tie) => (t.links.length ? t.links.map(tieWords).join("; ") : [
  ...openCounts(t.to.totals), t.words, t.to.exchanged && "last " + day(t.to.exchanged),
].filter(Boolean).join(" · "));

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
      <h3>Who and what is linked</h3>
      <p>
        {yours.length + others.length
          ? "Choose a line to see what is behind it, or a name to open it."
          : hidden ? "What was linked is quiet. Show quiet ones to see it."
          : "No matched conversations yet. Check the sender and recipients in Sources and review suggested contacts in World."}
      </p>
      <div className="km-index">
        {list(yours, "You and them, most important first", caps.contacts)}
        {list(others, "Between them", caps.shared)}
      </div>
    </>
  );
}

/** What is behind one line. */
function Behind({ tie: t, address, all }: { tie: Tie; address: (n: GraphNode) => string; all: () => void }) {
  return (
    <>
      <small className="km-kicker">{t.links.length ? "Link" : "You and them"}</small>
      {t.links.length ? (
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
