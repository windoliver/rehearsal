// What is attached to one entity, drawn around it by type (#165). The server counts and
// orders every type and sends the first few. A number on this screen is always one of its
// totals, never the length of a list that was cut.
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Link } from "../app/Link";
import { date, day, plain } from "../time";
import { served, useView, variant, type ViewState } from "../data/source";
import type { Attached, Linked, OpenQuestion } from "../view";
import { linkLabel, recordName, shortLabel } from "./Connections";
import { Pager, partName, Statements } from "./EntityDetails";
import { useEscape } from "./MapLevels";
import { isTime, range, sentence } from "./decision/shared";
import { useDrawn } from "./links";
import { moneyRange } from "../parts/money";

export type Kind = Attached["type"];
export type Tone = "fact" | "model" | "run";

const NAMES: Record<Kind, { title: string; one: string }> = {
  records: { title: "Records", one: "Record" },
  statements: { title: "Statements", one: "Statement" },
  links: { title: "Links", one: "Link" },
  topics: { title: "Topics", one: "Topic" },
  decisions: { title: "Open decisions", one: "Open decision" },
  promises: { title: "Open requests and promises", one: "Open request or promise" },
  forecasts: { title: "Open forecasts", one: "Open forecast" },
};
const count = (n: number) => n.toLocaleString("en");

/** The bodies that need the map around them: one leads to a neighbour, one to a comparison. */
export interface Bodies {
  link: (l: Linked) => ReactNode;
  question: (q: OpenQuestion) => ReactNode;
  showQuiet: boolean;
}

/** A type of what is attached, as drawn: `hidden` links lead to quiet neighbours. */
export type Shown = Attached & { hidden?: number };

/** Filter before taking a page. A quiet neighbour can otherwise use an active one's slot. */
export function visibleGroup(group: Attached, showQuiet: boolean): Shown {
  return !showQuiet && group.type === "links" && group.active
    ? { ...group, ...group.active, hidden: group.total - group.active.total }
    : group;
}

interface Row {
  id: string;
  tone: Tone;
  symbol: string;
  label: string;
  note: string;
  body: ReactNode;
}

export const itemId = (kind: Kind, ...key: unknown[]) => ["item", kind, ...key].join("|");
export const allId = (kind: Kind) => "all|" + kind;

/** Each item in one line for its card, and in full for the panel beside the map. */
export function rows(g: Attached, bodies: Bodies): Row[] {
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
            <small>{date(r.at)}</small>
            <blockquote>{r.body || "No text in this record."}</blockquote>
            <p>{[r.source, r.direction].filter(Boolean).join(" · ")}</p>
          </>
        ),
      }));
    case "statements":
      return g.items.map((st) => ({
        id: itemId(g.type, st.when, st.then, plain(st.basis)),
        tone: "model",
        symbol: "?",
        label: partName(st.then),
        note: st.at ? day(st.at) : st.grounding,
        body: <Statements rows={[st]} />,
      }));
    case "links":
      return g.items.map((l) => ({
        id: itemId(g.type, l.id, l.relation, l.incoming, l.since),
        tone: l.known === "observed" ? "fact" : "model",
        symbol: l.known === "observed" ? "↔" : l.incoming ? "←" : "→",
        label: shortLabel(l.name),
        note: (l.known === "assumed" ? "Draft · " : "") + linkLabel(l),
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
            <small>{[p.source, date(p.at)].filter(Boolean).join(" · ")}</small>
          </>
        ),
      }));
    case "forecasts":
      return g.items.map((f) => {
        // Money is in its currency's format and a time in words, as the Ledger writes them.
        const said =
          f.said.shape === "outcomes"
            ? f.said.p + "%"
            : f.said.shape === "decimal"
              ? moneyRange(f.said.lo, f.said.hi, f.said.unit)
              : isTime(f.said.unit)
                ? range(f.said.lo, f.said.hi, f.said.unit)
                : `${f.said.lo} to ${f.said.hi} ${f.said.unit}`;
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
                Made {date(f.at)} · due {date(f.due)}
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
export function attachment(groups: Attached[], selection: string, entity: string, per: number, bodies: Bodies) {
  for (const g of groups) {
    const { title, one } = NAMES[g.type];
    const items = rows(g, bodies);
    if (selection === allId(g.type))
      return { tone: items[0]?.tone ?? "fact", title, body: <All key={entity + g.type + (g.type === "links" && bodies.showQuiet)} entity={entity} group={g} per={per} bodies={bodies} /> };
    const row = items.find((r) => r.id === selection);
    if (row) return { tone: row.tone, title: one, body: row.body };
  }
}

/** The height of the part of the board that holds the entities, as knowledge.css sets it.
 * Expanding adds room below it, so no entity moves. */
const STAGE = 414;
const LEFT: Kind[] = ["records", "statements", "topics", "promises"];
const EDGE = 10;
/** A card grows by a line when it says how many links lead to quiet neighbours. */
const height = (g: Shown) => (g.items.length ? 60 + 27 * g.items.length : 34) + (g.hidden ? 24 : 0);

/** What an entity drawn in a column covers there, from top to bottom. */
export type Taken = Partial<Record<"left" | "right", [number, number]>>;

/** `y` is in percent of the stage, `size` that of its mark. Its name is under the mark, and
 * "quiet since" under the name. */
export const covers = (y: number, size: number, quiet: boolean): [number, number] =>
  [(y * STAGE) / 100 - size / 2, Math.round((y * STAGE) / 100 + 44.5 + size / 2) + (quiet ? 16 : 0)];

/** Cards in two columns either side of the entities, which stand between them. A card that
 * would cover an entity drawn in its column goes under it. */
function place(groups: Shown[], taken: Taken) {
  const next = { left: EDGE, right: EDGE };
  const cards = groups.map((group) => {
    const side = LEFT.includes(group.type) ? ("left" as const) : ("right" as const);
    const [from, to] = taken[side] ?? [0, 0];
    const over = next[side] < to && next[side] + height(group) + EDGE > from;
    const top = over ? to : next[side];
    next[side] = top + height(group) + EDGE;
    return { group, side, top, height: height(group) };
  });
  return { cards, height: Math.max(next.left, next.right) };
}

export interface Expanded {
  /** Its mark on the map. */
  pin: string;
  name: string;
  /** Where the entity stands, in percent of the stage. */
  x: number;
  y: number;
  groups: ViewState<Shown[]>;
  bodies: Bodies;
  selected: string;
  choose: (id: string) => void;
  fold: () => void;
}

export function Ring({ name, x, y, groups, bodies, selected, choose, fold, taken = {} }: Omit<Expanded, "pin"> & { taken?: Taken }) {
  useEscape(fold);
  if (groups.status === "loading") return <p className="km-ring-note" role="status">Loading what is attached…</p>;
  if (groups.status === "failed") return <p className="km-ring-note" role="alert">{groups.error}</p>;
  // A type with nothing in it says nothing.
  const layout = place(groups.view.filter((g) => g.total > 0 || g.hidden), taken);
  return (
    <div className="km-ring" role="group" aria-label={"Attached to " + name} style={{ "--ring": layout.height + "px" } as CSSProperties}>
      <svg aria-hidden="true">
        {layout.cards.map(({ group, side, top }) => (
          <line
            key={group.type}
            x1={x + "%"}
            y1={(y * STAGE) / 100}
            x2={side === "left" ? (x < 34 ? x + "%" : "34%") : x > 66 ? x + "%" : "66%"}
            y2={top + 17}
          />
        ))}
      </svg>
      {layout.cards.map(({ group: g, side, top, height }) => {
        const { title } = NAMES[g.type];
        const quiet = g.hidden ? count(g.hidden) + " quiet hidden" : "";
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
            {quiet && (
              <div className="km-sorted">
                <small>{quiet}</small>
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

/** Everything of one type, a page at a time, from the same view as the card. */
function All({ entity, group, per, bodies }: { entity: string; group: Attached; per: number; bodies: Bodies }) {
  const [page, go] = useState(1);
  // The links are those the map's filters draw.
  const query = useDrawn("page=" + page);
  const state = useView<Attached>(`entity/${encodeURIComponent(entity)}/attached/${group.type}`, undefined, variant(), query);
  const current = state.status === "ready" && visibleGroup(state.view, bodies.showQuiet);
  const heading = useRef<HTMLHeadingElement>(null);
  // The list opens in the panel beside the map, or below it on a phone.
  useEffect(() => heading.current?.focus(), []);
  // One comparison reads its runs. A list of questions only names each one.
  const brief: Bodies = {
    ...bodies,
    question: (q) => (
      <>
        <h3>{q.text}</h3>
        <small>{date(q.at)}</small>
        {served("compare") && (
          <p>
            <Link href={"/s/" + encodeURIComponent(q.id)}>Compare choices</Link>
          </p>
        )}
      </>
    ),
  };
  const { title } = NAMES[group.type];
  return (
    <>
      <h3 ref={heading} tabIndex={-1}>
        {title} · {count(group.total)}
      </h3>
      <small>{sentence(group.sorted)}</small>
      {state.status === "loading" && <p role="status">Loading…</p>}
      {state.status === "failed" && <p role="alert">{state.error}</p>}
      {current && (
        <>
          {rows(current, brief).map((r, i) => (
            <div className="km-item" data-tone={r.tone} key={i}>
              {r.body}
            </div>
          ))}
          <Pager what={title.toLowerCase()} page={page} pages={Math.ceil(current.total / per)} go={go} />
        </>
      )}
    </>
  );
}
