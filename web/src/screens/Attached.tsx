// What is attached to one entity, drawn around it by type (#165). The server counts and
// orders every type and sends the first few. A number on this screen is always one of its
// totals, never the length of a list that was cut.
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Link } from "../app/Link";
import { served, type ViewState } from "../data/source";
import type { Attached, Belief, Linked, OpenQuestion } from "../view";
import { linkLabel, recordName, shortLabel } from "./Connections";
import { sentence, useRemote } from "./decision/shared";

export type Kind = Attached["type"];
export type Tone = "fact" | "model" | "run";

const NAMES: Record<Kind, { title: string; one: string }> = {
  records: { title: "Records", one: "Record" },
  statements: { title: "Statements", one: "Statement" },
  links: { title: "Links", one: "Link" },
  topics: { title: "Topics", one: "Topic" },
  decisions: { title: "Open questions", one: "Open question" },
  promises: { title: "Open requests and promises", one: "Open request or promise" },
  forecasts: { title: "Open forecasts", one: "Open forecast" },
};
const count = (n: number) => n.toLocaleString("en");
const day = (at: string) => at.slice(0, 10);
export const stamp = (at: string) => day(at) + " · " + at.slice(11, 16) + " UTC";
/** A modelled part of a pack has the name of its variable, such as `pack/some_name`. */
export const partName = (part: string) =>
  part.replace(/^\w+\/(\w+)$/, (_, name: string) => sentence(name.replaceAll("_", " ")));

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
  link: (l: Linked) => ReactNode;
  question: (q: OpenQuestion) => ReactNode;
}

interface Row {
  id: string;
  tone: Tone;
  symbol: string;
  label: string;
  note: string;
  body: ReactNode;
}

const itemId = (kind: Kind, ...key: unknown[]) => ["item", kind, ...key].join("|");
const allId = (kind: Kind) => "all|" + kind;

/** Each item in one line for its card, and in full for the panel beside the map. */
function rows(g: Attached, bodies: Bodies): Row[] {
  switch (g.type) {
    case "records":
      return g.items.map((r) => ({
        id: itemId(g.type, r.at, r.source, r.title, r.body),
        tone: "fact",
        symbol: r.direction === "Sent" ? "↗" : r.direction === "Received" ? "↙" : "≡",
        label: r.title || r.body || recordName(r),
        note: day(r.at),
        body: (
          <>
            <h3>{r.title || recordName(r)}</h3>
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
              id: itemId(g.type, s.belief.id ?? s.belief.when + s.belief.then),
              tone: "model",
              symbol: "?",
              label: s.belief.then,
              note: day(s.belief.lastSeen),
              body: <Claim row={s.belief} />,
            }
          : {
              id: itemId(g.type, s.part),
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
        id: itemId(g.type, l.id, l.relation, l.incoming, l.since),
        tone: l.known === "observed" ? "fact" : "model",
        symbol: l.known === "observed" ? "↔" : l.incoming ? "←" : "→",
        label: shortLabel(l.name),
        note: linkLabel(l),
        body: bodies.link(l),
      }));
    case "topics":
      return g.items.map((t) => ({
        id: itemId(g.type, t.name),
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
            <p>A message subject or event title. Matching words alone never confirm a link.</p>
          </>
        ),
      }));
    case "decisions":
      return g.items.map((q) => ({
        id: itemId(g.type, q.id),
        tone: "run",
        symbol: "◇",
        label: q.text,
        note: day(q.at),
        body: bodies.question(q),
      }));
    case "promises":
      return g.items.map((p) => ({
        id: itemId(g.type, p.id),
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
            <small>{[p.source, stamp(p.at)].filter(Boolean).join(" · ")}</small>
          </>
        ),
      }));
    case "forecasts":
      return g.items.map((f) => {
        const said = f.said.shape === "outcomes" ? f.said.p + "%" : `${f.said.lo} to ${f.said.hi} ${f.said.unit}`;
        return {
          id: itemId(g.type, f.id),
          tone: "model",
          symbol: "▥",
          label: sentence(f.text),
          note: said,
          body: (
            <>
              <h3>{sentence(f.text)}</h3>
              <p>
                <b>{said}</b>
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

/** What the panel beside the map shows for `selection`, when it is something attached. */
export function attachment(groups: Attached[], selection: string, entity: string, bodies: Bodies) {
  for (const g of groups) {
    const { title, one } = NAMES[g.type];
    const items = rows(g, bodies);
    if (selection === allId(g.type))
      return { tone: items[0]?.tone ?? "fact", title, body: <All key={entity + g.type + g.total} entity={entity} group={g} bodies={bodies} /> };
    const row = items.find((r) => r.id === selection);
    if (row) return { tone: row.tone, title: one, body: row.body };
  }
}

/** The height of the part of the board that holds the entities, as knowledge.css sets it.
 * Expanding adds room below it, so no entity moves. */
const STAGE = 414;
const LEFT: Kind[] = ["records", "statements", "topics", "promises"];
const EDGE = 10;
const height = (g: Attached) => (g.items.length ? 60 + 27 * g.items.length : 34);

/** Cards in two columns either side of the entities, which stand between them. `clear`
 * is where the right column can start, under a linked entity drawn there. */
function place(groups: Attached[], clear: number) {
  const next = { left: EDGE, right: clear };
  const cards = groups.map((group) => {
    const side = LEFT.includes(group.type) ? ("left" as const) : ("right" as const);
    const top = next[side];
    next[side] += height(group) + EDGE;
    return { group, side, top, height: height(group) };
  });
  return { cards, height: Math.max(next.left, next.right) };
}

export interface Expanded {
  name: string;
  /** Where the entity stands, in percent of the stage. */
  x: number;
  y: number;
  groups: ViewState<Attached[]>;
  bodies: Bodies;
  selected: string;
  choose: (id: string) => void;
  fold: () => void;
}

export function Ring({ name, x, y, groups, bodies, selected, choose, fold, clear = EDGE }: Expanded & { clear?: number }) {
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      // A field or a dialog has its own use for Escape.
      const own = e.target instanceof Element && e.target.closest("input, textarea, select, dialog, [role=dialog]");
      if (e.key === "Escape" && !e.defaultPrevented && !own) fold();
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [fold]);
  if (groups.status === "loading") return <p className="km-ring-note" role="status">Loading what is attached…</p>;
  if (groups.status === "failed") return <p className="km-ring-note" role="alert">{groups.error}</p>;
  const layout = place(groups.view, clear);
  return (
    <div className="km-ring" role="group" aria-label={"Attached to " + name} style={{ "--ring": layout.height + "px" } as CSSProperties}>
      <svg aria-hidden="true">
        {layout.cards.map(({ group, side, top }) => (
          <line
            key={group.type}
            x1={x + "%"}
            y1={(y * STAGE) / 100}
            x2={side === "left" ? "34%" : x > 60 ? x + "%" : "66%"}
            y2={top + 17}
          />
        ))}
      </svg>
      {layout.cards.map(({ group: g, side, top, height }) => {
        const { title } = NAMES[g.type];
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
              <div className="km-sorted">
                <small>{sentence(g.sorted)}</small>
                {g.total > g.items.length && (
                  <button
                    type="button"
                    aria-label={"Show all " + count(g.total) + " " + title.toLowerCase()}
                    aria-pressed={selected === allId(g.type)}
                    onClick={() => choose(allId(g.type))}
                  >
                    Show all {count(g.total)}
                  </button>
                )}
              </div>
            )}
            {rows(g, bodies).map((r, i) => (
              <button
                type="button"
                key={i}
                className="km-row"
                data-tone={r.tone}
                title={r.label}
                aria-pressed={selected === r.id}
                onClick={() => choose(r.id)}
              >
                <i aria-hidden="true">{r.symbol}</i>
                <span>{r.label}</span>
                <small>{r.note}</small>
              </button>
            ))}
          </section>
        );
      })}
    </div>
  );
}

/** Everything of one type, read a page at a time from the same view as the card. */
function All({ entity, group, bodies }: { entity: string; group: Attached; bodies: Bodies }) {
  const [pages, show] = useState(1);
  const heading = useRef<HTMLHeadingElement>(null);
  // The list opens in the panel beside the map, or below it on a phone.
  useEffect(() => heading.current?.focus(), []);
  // One comparison reads its runs. A list of questions only names each one.
  const brief: Bodies = {
    ...bodies,
    question: (q) => (
      <>
        <h3>{q.text}</h3>
        <small>{stamp(q.at)}</small>
        {served("compare") && (
          <p>
            <Link href={"/s/" + encodeURIComponent(q.id)}>Compare choices</Link>
          </p>
        )}
      </>
    ),
  };
  return (
    <>
      <h3 ref={heading} tabIndex={-1}>
        {NAMES[group.type].title} · {count(group.total)}
      </h3>
      <small>{sentence(group.sorted)}</small>
      {Array.from({ length: pages }, (_, n) => (
        <Page
          key={n}
          path={`/view/entity/${encodeURIComponent(entity)}/attached/${group.type}?page=${n}`}
          bodies={brief}
          more={n + 1 === pages ? () => show(pages + 1) : undefined}
        />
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
