// What is attached to one entity, drawn around it by type (#165). The server counts and
// orders every type and sends the first few. A number on this screen is always one of its
// totals, never the length of a list that was cut.
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Link } from "../app/Link";
import type { Attached, Belief, LinkLine, OpenQuestion } from "../view";
import { shortLabel } from "./Connections";
import { sentence, useRemote } from "./decision/shared";

export type Kind = Attached["type"];
type Tone = "fact" | "model" | "run";

const NAMES: Record<Kind, { title: string; one: string }> = {
  records: { title: "Records", one: "Record" },
  statements: { title: "Statements", one: "Statement" },
  links: { title: "Links", one: "Link" },
  topics: { title: "Topics", one: "Topic" },
  questions: { title: "Open questions", one: "Open question" },
  promises: { title: "Open requests and promises", one: "Open request or promise" },
  forecasts: { title: "Forecasts", one: "Forecast" },
};
export const titleOf = (kind: Kind) => NAMES[kind].title;
export const oneOf = (kind: Kind) => NAMES[kind].one;
export const count = (n: number) => n.toLocaleString("en");
const day = (at: string) => at.slice(0, 10);
export const stamp = (at: string) => day(at) + " · " + at.slice(11, 16) + " UTC";
export const partName = (part: string) => (part === "people/replied" ? "Reply model" : part);

export function Claim({ row }: { row: Belief }) {
  return (
    <div className="km-claim">
      <small>
        {row.lastSeen} · {row.evidence}
      </small>
      <p>
        {row.when} → <b>{row.then}</b>
      </p>
      <span>
        {row.state.text} · {Math.round(100 * row.confidence)}% confidence
      </span>
      {row.citations?.map((text, n) => <blockquote key={n}>{text}</blockquote>)}
    </div>
  );
}

/** The bodies that need the map around them: one leads to a neighbour, one to a comparison. */
export interface Bodies {
  link: (l: LinkLine) => ReactNode;
  question: (q: OpenQuestion) => ReactNode;
}

export interface Row {
  key: string;
  tone: Tone;
  symbol: string;
  label: string;
  note: string;
  body: ReactNode;
}

/** Each item in one line for its card, and in full for the panel beside the map. */
export function rows(g: Attached, bodies: Bodies): Row[] {
  switch (g.type) {
    case "records":
      return g.items.map((r) => ({
        key: [r.at, r.source, r.title, r.body].join("|"),
        tone: "fact",
        symbol: r.direction === "Sent" ? "↗" : r.direction === "Received" ? "↙" : "≡",
        label: r.title || r.body || r.direction,
        note: day(r.at),
        body: (
          <>
            <h3>{r.title || r.direction}</h3>
            <small>{stamp(r.at)}</small>
            <blockquote>{r.body || "No text in this record."}</blockquote>
            <p>{[r.source, r.direction].filter(Boolean).join(" · ")}</p>
          </>
        ),
      }));
    case "statements":
      return g.items.map((s) =>
        "belief" in s
          ? {
              key: s.belief.id ?? s.belief.when + s.belief.then,
              tone: "model",
              symbol: "?",
              label: s.belief.then,
              note: day(s.belief.lastSeen),
              body: <Claim row={s.belief} />,
            }
          : {
              key: s.part,
              tone: "model",
              symbol: "∿",
              label: partName(s.part),
              note: s.grounding,
              body: (
                <>
                  <h3>{partName(s.part)}</h3>
                  <p>A modelled part · {s.grounding}</p>
                </>
              ),
            },
      );
    case "links":
      return g.items.map((l) => ({
        key: [l.id, l.label, l.incoming, l.since].join("|"),
        tone: l.observed ? "fact" : "model",
        symbol: l.observed ? "↔" : l.incoming ? "←" : "→",
        label: shortLabel(l.name),
        note: l.label,
        body: bodies.link(l),
      }));
    case "topics":
      return g.items.map((t) => ({
        key: t.name,
        tone: "fact",
        symbol: "#",
        label: t.name,
        note: count(t.count),
        body: (
          <>
            <h3>{t.name}</h3>
            <p>
              {count(t.count)} {t.count === 1 ? "record" : "records"}
            </p>
            <p>A message subject or event title. Matching words alone never confirm a project link.</p>
          </>
        ),
      }));
    case "questions":
      return g.items.map((q) => ({
        key: q.id,
        tone: "run",
        symbol: "◇",
        label: q.text,
        note: day(q.at),
        body: bodies.question(q),
      }));
    case "promises":
      return g.items.map((p) => ({
        key: p.id,
        tone: "fact",
        symbol: p.way === "you_owe" ? "↗" : "↙",
        label: p.what,
        note: p.due ? "due " + day(p.due) : "no date",
        body: (
          <>
            <h3>{sentence(p.what)}</h3>
            <p>
              {p.way === "you_owe" ? "You owe" : "Owed to you"} · {p.due ? "due " + day(p.due) : "no date given"}
            </p>
            <blockquote>{p.sentence}</blockquote>
            <small>{[p.source, p.at && stamp(p.at)].filter(Boolean).join(" · ")}</small>
          </>
        ),
      }));
    case "forecasts":
      return g.items.map((f) => {
        const said = f.said.shape === "outcomes" ? f.said.p + "%" : `${f.said.lo} to ${f.said.hi} ${f.said.unit}`;
        return {
          key: f.id,
          tone: "model",
          symbol: "▥",
          label: sentence(f.text),
          note: said,
          body: (
            <>
              <h3>{sentence(f.text)}</h3>
              <p>
                <b>{said}</b> · {f.status}
              </p>
              <small>
                Made {stamp(f.at)} · due {stamp(f.due)}
              </small>
              <p>
                <Link href="/ledger">Open Ledger</Link>
              </p>
            </>
          ),
        };
      });
  }
}

/** The height of the part of the board that holds the entities, as knowledge.css sets it.
 * Expanding adds room below it, so no entity moves. */
export const STAGE = 414;
const LEFT: Kind[] = ["records", "statements", "topics", "promises"];
const RIGHT: Kind[] = ["links", "questions", "forecasts"];
const EDGE = 10;
const height = (g: Attached) => (g.items.length ? 50 + 26 * g.items.length : 32);

/** Cards in two columns either side of the entities, which stand in the middle column.
 * `clear` is where the right column can start, under a linked entity drawn there. */
export function place(groups: Attached[], clear = EDGE) {
  const next = { left: EDGE, right: clear };
  const cards = [...LEFT, ...RIGHT].flatMap((type) => {
    const group = groups.find((g) => g.type === type);
    if (!group) return [];
    const side = LEFT.includes(type) ? ("left" as const) : ("right" as const);
    const top = next[side];
    next[side] += height(group) + EDGE;
    return [{ group, side, top, height: height(group) }];
  });
  return { cards, height: Math.max(STAGE, next.left, next.right) };
}

export const itemId = (kind: Kind, key: string) => "item:" + kind + ":" + key;
export const allId = (kind: Kind) => "all:" + kind;

export function Ring({ name, around, layout, bodies, selected, choose }: {
  name: string;
  /** Where the expanded entity stands, in percent of the stage. */
  around: { x: number; y: number };
  layout: ReturnType<typeof place>;
  bodies: Bodies;
  selected: string;
  choose: (id: string) => void;
}) {
  return (
    <div className="km-ring" role="group" aria-label={"Attached to " + name}>
      <svg aria-hidden="true">
        {layout.cards.map(({ group, side, top }) => (
          <line key={group.type} x1={around.x + "%"} y1={(around.y * STAGE) / 100} x2={side === "left" ? "20%" : "80%"} y2={top + 16} />
        ))}
      </svg>
      {layout.cards.map(({ group: g, side, top, height }) => {
        const { title } = NAMES[g.type];
        const all = allId(g.type);
        return (
          <section
            key={g.type}
            className="km-group"
            data-side={side}
            aria-label={title}
            style={{ "--top": top + "px", "--height": height + "px" } as CSSProperties}
          >
            <header>
              <b>{title}</b>
              <span>{count(g.total)}</span>
            </header>
            {g.items.length > 0 && (
              <div className="km-order">
                <small>{g.order}</small>
                {g.total > g.items.length && (
                  <button type="button" aria-label={"Show all " + count(g.total) + " " + title.toLowerCase()}
                    aria-pressed={selected === all} onClick={() => choose(all)}>
                    Show all {count(g.total)}
                  </button>
                )}
              </div>
            )}
            {rows(g, bodies).map((r, i) => {
              const id = itemId(g.type, r.key);
              return (
                <button type="button" key={i} className="km-row" data-tone={r.tone} title={r.label}
                  aria-pressed={selected === id} onClick={() => choose(id)}>
                  <i aria-hidden="true">{r.symbol}</i>
                  <span>{r.label}</span>
                  <small>{r.note}</small>
                </button>
              );
            })}
          </section>
        );
      })}
    </div>
  );
}

/** Everything of one type, read a page at a time from the same view as the card. */
export function All({ entity, group, bodies }: { entity: string; group: Attached; bodies: Bodies }) {
  const [pages, show] = useState(1);
  const heading = useRef<HTMLHeadingElement>(null);
  // The list opens in the panel beside the map, or below it on a phone.
  useEffect(() => heading.current?.focus(), []);
  return (
    <>
      <h3 ref={heading} tabIndex={-1}>
        {titleOf(group.type)} · {count(group.total)}
      </h3>
      <small>{sentence(group.order)}</small>
      {Array.from({ length: pages }, (_, n) => (
        <Page key={n} path={`/view/entity/${encodeURIComponent(entity)}/attached/${group.type}?page=${n}`}
          bodies={bodies} more={n + 1 === pages ? () => show(pages + 1) : undefined} />
      ))}
    </>
  );
}

function Page({ path, bodies, more }: { path: string; bodies: Bodies; more?: () => void }) {
  const { vs } = useRemote<Attached & { from: number }>(path);
  if (vs.status === "loading") return <p role="status">Loading…</p>;
  if (vs.status === "failed") return <p role="alert">{vs.error}</p>;
  const g = vs.view;
  const end = g.from + g.items.length;
  return (
    <>
      {rows(g, bodies).map((r, i) => (
        <div className="km-item" data-tone={r.tone} key={i}>
          {r.body}
        </div>
      ))}
      {more && (
        <p className="km-more">
          {count(end)} of {count(g.total)} shown{" "}
          {end < g.total && (
            <button type="button" className="btn" onClick={more}>
              Show more
            </button>
          )}
        </p>
      )}
    </>
  );
}
