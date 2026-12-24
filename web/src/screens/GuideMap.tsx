// A guide on the map (#193): its accepted points by chapter, each joined to the trigger,
// choice, question or entity it is tied to. A filter turns it on. The server counts and
// groups the points, and this only places them.
import { useEffect, useState, type CSSProperties } from "react";
import { Link } from "../app/Link";
import { navigate, useLocation } from "../app/router";
import { kindIcon, Pixel } from "../parts/Pixel";
import type { GraphNode } from "../view";
import { shortLabel } from "./Connections";
import { PointText, inShort } from "./decision/Guidance";
import { counted, guideName, shortName, Uses, type Guide, type Library, type Statement, type Target } from "./decision/Library";
import { sentence, useRemote } from "./decision/shared";
import { markSize } from "./Importance";
import { mapUrl, type Drawn } from "./links";
import "../styles/guides.css";

const STAGE = 414;
const HEAD = 34, ROW = 32, GAP = 14, EDGE = 24;
/** A pin with its name under it, from one centre to the next, and the space it needs at each end. */
const PIN = 46, STEP = 104, ABOVE = 34, BELOW = 80;

/** Cards in the order of the text, and beside them what the points are tied to. Each goes as
 * near as it can to its points, so few lines cross and no two names overlap. A mark larger
 * than a pin has that much more room around it. */
export function place(chapters: (string | null)[][], size: (key: string) => number = () => PIN) {
  const more = (key: string) => Math.max(0, (size(key) - PIN) / 2);
  const step = (a: string, b: string) => STEP + more(a) + more(b);
  const heights = chapters.map((points) => HEAD + ROW * points.length);
  const cards = heights.reduce((sum, h) => sum + h + GAP, -GAP);
  const rows = new Map<string, number[]>();
  const wanted = [...new Set(chapters.flat().filter((t) => t !== null))];
  const height = Math.max(STAGE, cards + 2 * EDGE, ABOVE + BELOW + STEP * (wanted.length - 1) + wanted.reduce((sum, t) => sum + 2 * more(t), 0));
  let top = (height - cards) / 2;
  const tops = heights.map((h) => {
    const at = top;
    top += h + GAP;
    return at;
  });
  chapters.forEach((points, c) => points.forEach((t, i) => {
    if (t !== null) rows.set(t, [...(rows.get(t) ?? []), tops[c] + HEAD + ROW * (i + 0.5)]);
  }));
  const pins = [...rows]
    .map(([key, ys]) => ({ key, y: ys.reduce((a, b) => a + b, 0) / ys.length }))
    .sort((a, b) => a.y - b.y);
  pins.forEach((pin, i) => (pin.y = Math.max(pin.y, i ? pins[i - 1].y + step(pins[i - 1].key, pin.key) : ABOVE + more(pin.key))));
  for (let i = pins.length - 1; i >= 0; i--) {
    const { key, y } = pins[i];
    pins[i].y = Math.min(y, i + 1 < pins.length ? pins[i + 1].y - step(key, pins[i + 1].key) : height - BELOW - more(key));
  }
  return { height, cards: tops.map((top, i) => ({ top, height: heights[i] })), pins };
}

/** A line from one place to another, across in % and down in pixels. In a long guide the
 * lines to what is far down are so steep that they run into each other. Those go straight
 * across to a lane they share, and along it. */
export function wires([x1, y1]: [number, number], [x2, y2]: [number, number], lane: number) {
  if (Math.abs(y2 - y1) <= 2 * STAGE) return [[x1, y1, x2, y2]];
  return [[x1, y1, lane, y1], [lane, y1, lane, y2], [lane, y2, x2, y2]];
}

const SYMBOL: Record<Target["type"] | Statement["kind"], string> = {
  kind: "▣", trigger: "!", person: "●", question: "?", choice: "→",
  claim: "≈", move: "→", cue: "!", measure: "?",
};
const keyOf = (t: Target) => t.type + ":" + t.id;

type Tie = { key: string; target: Target; title: string; name: string; node?: GraphNode; gone: boolean };

/** What a tie leads to, by the name the map and the packs give it. */
function tied(target: Target, library: Library, nodes: GraphNode[]): Tie {
  const { type, id } = target;
  const node = type === "person" ? nodes.find((n) => n.id === id) : undefined;
  const ids = { kind: library.kinds, trigger: library.templates.cue, question: library.templates.measure, choice: library.templates.move, person: nodes.map((n) => n.id) }[type];
  return { key: keyOf(target), target, title: sentence(type), name: node ? shortLabel(node.name) : shortName(id), node, gone: !ids.includes(id) };
}

const methodUrl = (id: string) => "/world?methods=1&claim=" + encodeURIComponent(id);
const pickOf = (g: Guide) => g.origin + ":" + g.name;

export function GuideMap({ nodes, onDraw }: { nodes: GraphNode[]; onDraw: (drawn: Drawn[]) => void }) {
  const { vs } = useRemote<Library>("/methods");
  const { search } = useLocation();
  const drawn = vs.status === "ready" && vs.view.guides.some((g) => g.counts.accepted > 0);
  useEffect(() => {
    onDraw(drawn ? ["model", "run", "confirmed"] : []);
    return () => onDraw([]);
  }, [drawn, onDraw]);
  if (vs.status === "loading") return <p role="status">Loading guides…</p>;
  if (vs.status === "failed") return <p role="alert">{vs.error}</p>;
  const guides = vs.view.guides.filter((g) => g.counts.accepted > 0);
  const params = new URLSearchParams(search);
  const wanted = params.get("guides");
  const guide = guides.find((g) => pickOf(g) === wanted) ?? guides[0];
  function pick(value: string) {
    params.set("guides", value);
    navigate("/world?" + params);
  }
  if (!guide) return <p role="status">No accepted points yet. <Link href="/world?methods=1">Review a guide in Methods</Link></p>;
  return (
    <>
      {guides.length > 1 && (
        <label className="km-guide-pick">
          Guide
          <select value={pickOf(guide)} onChange={(e) => pick(e.target.value)}>
            {guides.map((g) => <option key={pickOf(g)} value={pickOf(g)}>{guideName(g)}</option>)}
          </select>
        </label>
      )}
      <Board key={pickOf(guide)} guide={guide} library={vs.view} nodes={nodes} />
    </>
  );
}

function Board({ guide, library, nodes }: { guide: Guide; library: Library; nodes: GraphNode[] }) {
  const { search } = useLocation();
  const [selection, select] = useState("guide");
  const byId = new Map(library.statements.map((s) => [s.id, s]));
  const chapters = guide.chapters.flatMap(({ chapter, points }) => {
    const accepted = points.flatMap((id) => byId.get(id) ?? []).filter((s) => s.state === "in_use");
    return accepted.length ? [{ name: chapter ?? guide.name, points: accepted }] : [];
  });
  const points = chapters.flatMap((c) => c.points);
  const ties = new Map(points.flatMap((s) => (s.target ? [[keyOf(s.target), tied(s.target, library, nodes)] as const] : [])));
  const tieOf = (s: Statement) => (s.target ? ties.get(keyOf(s.target)) : undefined);
  const tieWords = (s: Statement) => {
    const tie = tieOf(s);
    return tie ? tie.title + " · " + tie.name : "All decisions";
  };
  const sizeOf = (key: string) => {
    const node = ties.get(key)?.node;
    return node ? markSize(node.score) : PIN;
  };
  const layout = place(chapters.map((c) => c.points.map((s) => (s.target ? keyOf(s.target) : null))), sizeOf);
  const middle = Math.min(layout.height / 2, STAGE / 2);
  const point = points.find((s) => s.id === selection);
  const tie = ties.get(selection);
  const open = (s: Statement) => (
    <button type="button" key={s.id} className="km-row" data-tone="model" onClick={() => select(s.id)}>
      <i aria-hidden="true">{SYMBOL[s.kind]}</i>
      <span>{inShort(s)}</span>
    </button>
  );
  const waiting = [
    guide.counts.drafts > 0 && counted(guide.counts.drafts, "draft", "drafts"),
    guide.counts.notes > 0 && counted(guide.counts.notes, "note", "notes"),
  ].filter(Boolean).join(" and ");
  return (
    <div className="km-workspace km-guided">
      <div className="km-board">
        <div className="km-plane" role="group" aria-label={"Guide · " + guideName(guide)}>
          <div className="km-stage" style={{ height: layout.height }}>
            <svg aria-hidden="true">
              {layout.cards.flatMap(({ top }, i) => wires([12, middle], [26, top + HEAD / 2], 12).map(([x1, y1, x2, y2], w) => (
                <line key={i + "." + w} x1={x1 + "%"} y1={y1} x2={x2 + "%"} y2={y2} data-tone="entity"
                  data-active={selection === "guide" || chapters[i].points.includes(point!)} />
              )))}
              {chapters.flatMap((c, i) => c.points.flatMap((s, n) => {
                const at = s.target ? layout.pins.findIndex((p) => p.key === keyOf(s.target!)) : -1;
                if (at < 0) return [];
                const { key, y } = layout.pins[at];
                // Each thing that points are tied to has a lane of its own.
                const lane = 70 + (10 * (at + 1)) / (layout.pins.length + 1);
                return wires([68, layout.cards[i].top + HEAD + ROW * (n + 0.5)], [86, y], lane).map(([x1, y1, x2, y2], w) => (
                  <line key={s.id + "." + w} x1={x1 + "%"} y1={y1} x2={x2 + "%"} y2={y2}
                    data-tone="model" data-known="confirmed" data-active={selection === s.id || selection === key} />
                ));
              }))}
            </svg>
            <button type="button" className="km-pin" data-tone="entity" style={{ left: "12%", top: middle }}
              aria-label={"Guide · " + guideName(guide)} aria-pressed={selection === "guide" || (!point && !tie)} onClick={() => select("guide")}>
              <span className="km-dot" aria-hidden="true">≡</span>
              <span className="km-label" title={guideName(guide)}>{guideName(guide)}<small>Guide</small></span>
            </button>
            {chapters.map((c, i) => (
              <section key={c.name} className="km-group" aria-label={c.name} style={{ top: layout.cards[i].top, height: layout.cards[i].height }}>
                <header>
                  <b title={c.name}>{c.name}</b>
                  <span>{counted(c.points.length, "point", "points")}</span>
                </header>
                {c.points.map((s) => (
                  <button type="button" key={s.id} className="km-row" data-tone="model" title={s.text}
                    aria-label={[inShort(s), tieWords(s), s.decisions.length > 0 && "used in " + counted(s.decisions.length, "decision", "decisions")].filter(Boolean).join(" · ")}
                    aria-pressed={selection === s.id} onClick={() => select(s.id)}>
                    <i aria-hidden="true">{SYMBOL[s.kind]}</i>
                    <span>{inShort(s)}</span>
                    {s.decisions.length > 0 && <small>Used {s.decisions.length}×</small>}
                    <em>{tieWords(s)}</em>
                  </button>
                ))}
              </section>
            ))}
            {layout.pins.map(({ key, y }) => {
              const t = ties.get(key)!;
              const body = (
                <>
                  <span className="km-dot" aria-hidden="true">{t.node && kindIcon(t.node.kind) ? <Pixel icon={kindIcon(t.node.kind)!} /> : SYMBOL[t.target.type]}</span>
                  <span className="km-label" title={t.name}>{t.name}<small>{t.title}</small></span>
                </>
              );
              const same = { className: "km-pin km-tie", style: { left: "86%", top: y, "--size": sizeOf(key) + "px" } as CSSProperties, "aria-label": t.title + " · " + t.name };
              // An entity has its own place on the map.
              return t.node ? (
                <Link key={key} {...same} data-tone="entity" data-score={t.node.score} title={"Show " + t.name + " on the map"} href={mapUrl(search, "focus=" + encodeURIComponent(t.node.id))}>{body}</Link>
              ) : (
                <button key={key} type="button" {...same} data-tone="run" aria-pressed={selection === key} onClick={() => select(key)}>{body}</button>
              );
            })}
          </div>
        </div>
        <div className="km-guide">
          <span>
            {counted(guide.counts.accepted, "accepted point", "accepted points")} · {guide.counts.used} used in a decision
          </span>
          {waiting && <Link href="/world?methods=1">{waiting} in Methods</Link>}
        </div>
      </div>
      <section key={selection} className="km-detail" aria-label="Selected context" aria-live="polite" data-tone={point ? "model" : tie ? "run" : "entity"}>
        {point ? (
          <>
            <small className="km-kicker">{sentence(point.kind)}</small>
            <h3>{inShort(point)}</h3>
            {point.text.includes("\n") && <PointText text={point.text} />}
            <p>{[point.chapter, point.section].filter(Boolean).join(" › ")}</p>
            <p>{tieOf(point) ? <>Tied to <b>{tieWords(point)}</b>. You chose this. It stays an assumption until outcomes are scored.</> : "No tie yet. This earlier claim applies to all decisions."}</p>
            <Uses s={point} />
            <Link className="km-open" href={methodUrl(point.id)}>Open in Methods ↗</Link>
          </>
        ) : tie ? (
          <>
            <small className="km-kicker">{tie.title}</small>
            <h3>{tie.name}</h3>
            <p>{tie.gone ? "This is no longer installed. Choose another tie in Methods." : "The accepted points tied to this:"}</p>
            {points.filter((s) => s.target && keyOf(s.target) === tie.key).map(open)}
          </>
        ) : (
          <>
            <small className="km-kicker">Guide</small>
            <h3>{guideName(guide)}</h3>
            <p>Only accepted points are drawn. Each one is guidance you chose to use, and no simulation reads it.</p>
            <p>Choose a point to see what it is tied to and the decisions that used it.</p>
            <Link className="km-open" href={methodUrl(points[0].id)}>Open in Methods ↗</Link>
          </>
        )}
      </section>
    </div>
  );
}
