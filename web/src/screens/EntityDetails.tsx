// The details beside the map (#166): is this still active, what is between you and between
// it and others, what is attached, and where to read more. Read-only, from the same view as the card, for an entity of any kind. A
// thread, file or link is text from a record, so it is never made into something to open.
import { Fragment, useCallback, useState, type ReactNode } from "react";
import { Link } from "../app/Link";
import { day } from "../time";
import { useView, variant, type ViewState } from "../data/source";
import { GroundingBadge, StateBadge } from "../parts/Badge";
import { Rich } from "../parts/Rich";
import type { Details, EntityView, GraphNode, Linked, MapCaps, Overview, Places, RecordPage, Statement, Totals } from "../view";
import { Exchange, howKnown, linkLabel, recordName, shortLabel, tieWords } from "./Connections";
import { useMapUrl } from "./MapLevels";
import { sentence } from "./decision/shared";

const count = (n: number, one: string, many = one + "s") => n.toLocaleString("en") + " " + (n === 1 ? one : many);
const words = (name: string) => sentence(name.replaceAll("_", " "));
const line = (...parts: (string | false | null | undefined)[]) => parts.filter(Boolean).join(" · ");
/** What is attached to an entity, in counts. */
const counts = (t: Totals) => [
  count(t.records, "record"),
  count(t.statements, "statement"),
  count(t.links, "link"),
  count(t.decisions, "open question"),
  count(t.promises, "open request or promise", "open requests and promises"),
];
/** The counts in a line that breaks only between them, so a number never ends a line
 * without its noun. */
export function Tally({ totals }: { totals: Totals }) {
  return counts(totals).map((c, i) => (
    <Fragment key={c}>
      {i > 0 && " · "}
      <span className="whole">{c}</span>
    </Fragment>
  ));
}
export const quietLabel = (n: Pick<GraphNode, "state" | "since">) =>
  n.state === "quiet" ? (n.since ? "Quiet since " + day(n.since) : "Quiet") : undefined;
/** A modelled part of a pack has the name of its variable, such as `pack/some_name`. */
export const partName = (part: string) => part.replace(/^\w+\/(\w+)$/, (_, name: string) => words(name));

export function Statements({ rows }: { rows: Statement[] }) {
  return rows.map((s, i) => (
    <div className="km-claim" key={i}>
      <p>
        {s.when && s.when + " → "}
        <b>{partName(s.then)}</b>
      </p>
      <small>
        <GroundingBadge grounding={s.grounding} /> <Rich value={s.basis} />
        {s.at && " · " + day(s.at)}
      </small>
    </div>
  ));
}

type Row = { text: ReactNode; about: string };

function Rows({ rows }: { rows: Row[] }) {
  return (
    <ul className="km-places">
      {rows.map((r, i) => (
        <li key={i}>
          {r.text}
          <small>{r.about}</small>
        </li>
      ))}
    </ul>
  );
}

/** Between you and an entity: what you exchanged, who wrote last and in which words, and
 * what one still owes the other. */
export function WithYou({ overview: o, name }: { overview: Overview; name: string }) {
  const { sent, received, meetings, turns } = o.node.totals;
  const met = sent + received + meetings + turns > 0;
  const last = o.last_message;
  const open = o.attached.find((g) => g.type === "promises");
  if (!met && !open?.total) return null;
  return (
    <>
      <h4>You and {name}</h4>
      {met && <Exchange data={o.node.totals} name={name} />}
      {last && (
        <blockquote>
          {last.body || last.title || "No text in this record."}
          <small>{line(last.direction === "Sent" ? "You wrote last" : name + " wrote last", day(last.at), last.body && last.title)}</small>
        </blockquote>
      )}
      {open && open.total > 0 && (
        <>
          <Rows
            rows={open.items.map((p) => ({
              text: <><b>{p.way === "you_owe" ? "You owe" : name + " owes you"}</b> · {p.what}</>,
              about: p.due ? "due " + day(p.due) : "no date",
            }))}
          />
          {open.total > open.items.length && <small>{open.items.length} of {open.total.toLocaleString("en")} open</small>}
        </>
      )}
    </>
  );
}

/** What links an entity to others, and what their records share. */
function WithOthers({ links, name, caps }: { links: Linked[]; name: string; caps: MapCaps }) {
  const to = useMapUrl();
  if (!links.length) return null;
  return (
    <>
      <h4>{name} and others</h4>
      <Rows
        rows={links.slice(0, caps.shared).map((l) => ({
          text: <>{l.known === "observed" ? "↔" : l.incoming ? "←" : "→"} <Link href={to({ focus: l.id, open: true })}>{shortLabel(l.name)}</Link></>,
          about: tieWords(l),
        }))}
      />
      {links.length > caps.shared && <small>{caps.shared} of {links.length.toLocaleString("en")}. All details has every one.</small>}
    </>
  );
}

/** A value with its unit. A count is of what its name says, so it needs none. */
const measured = (value: string, unit: string | null) => (unit && unit !== "count" ? value + " " + unit : value);

/** What the kind declares, as its pack words it: `all` adds what no record shows yet. */
function declared({ attributes, events }: Details, all: boolean): Row[] {
  return [
    ...attributes
      .filter((a) => all || a.known !== "unknown")
      .map((a) => ({
        text: line(words(a.name), a.value === null ? "not known yet" : measured(a.value, a.unit)),
        about: line(a.value !== null && a.known, all && a.about),
      })),
    ...events
      .filter((e) => all || e.count > 0)
      .map((e) => ({ text: line(words(e.name), e.count.toLocaleString("en")), about: line(e.last && "last " + day(e.last), all && e.about) })),
  ];
}

const PLACES = [
  ["threads", "Threads"],
  ["files", "Files"],
  ["links", "Links"],
] as const;

function ReadMore({ places }: { places: Places }) {
  const named = PLACES.filter(([group]) => places[group].total > 0);
  return (
    <>
      <h4>Where to read more</h4>
      {named.length ? (
        <small>Named in the records, newest first. Nothing here is opened for you.</small>
      ) : (
        <p>No record names a thread, file or link.</p>
      )}
      {named.map(([group, label]) => {
        const { total, items } = places[group];
        return (
          <div key={group} role="group" aria-label={label}>
            <b>{label}</b> <small>{items.length < total ? items.length + " of " + total.toLocaleString("en") : total}</small>
            <Rows rows={items.map((p) => ({ text: p.name, about: line(p.source, day(p.at), p.records > 1 && count(p.records, "record")) }))} />
          </div>
        );
      })}
    </>
  );
}

export function Pager({ what, page, pages, go }: { what: string; page: number; pages: number; go: (page: number) => void }) {
  if (pages < 2) return null;
  return (
    <div className="km-pages">
      <button type="button" className="btn" disabled={page <= 1} onClick={() => go(page - 1)} aria-label={"Previous " + what}>
        Previous
      </button>
      <span>
        {page} / {pages}
      </span>
      <button type="button" className="btn" disabled={page >= pages} onClick={() => go(page + 1)} aria-label={"Next " + what}>
        Next
      </button>
    </div>
  );
}

/** A list the view already holds whole, one page at a time. */
function Pages<T>({ what, rows, per, children }: { what: string; rows: T[]; per: number; children: (rows: T[]) => ReactNode }) {
  const [at, go] = useState(1);
  const pages = Math.ceil(rows.length / per);
  const page = Math.max(1, Math.min(at, pages));
  return (
    <>
      <h4>
        {sentence(what)} · {rows.length.toLocaleString("en")}
      </h4>
      {children(rows.slice((page - 1) * per, page * per))}
      <Pager what={what} page={page} pages={pages} go={go} />
    </>
  );
}

/** The records of an entity or a lead, by its part of the address: `entity/maya`. With
 * `other`, those behind the link between an entity and that one. */
export function Records({ of, other, title = "Records" }: { of: string; other?: string; title?: string }) {
  const [page, go] = useState(1);
  const query = useCallback(() => "?page=" + page + (other ? "&with=" + encodeURIComponent(other) : ""), [page, other]);
  const state = useView<RecordPage>(of + "/records", undefined, variant(), query);
  if (state.status === "loading") return <p role="status">Loading records…</p>;
  if (state.status === "failed") return <p role="alert">{state.error}</p>;
  const { total, pages, items } = state.view;
  return (
    <>
      <h4>
        {title} · {total.toLocaleString("en")}
      </h4>
      {total > 0 && <small>Newest first</small>}
      <Rows
        rows={items.map((r) => ({
          text: r.direction === "Event" ? line(r.title, r.body) : r.title || r.body || "No text in this record.",
          about: line(recordName(r), r.source, day(r.at)),
        }))}
      />
      <Pager what="records" page={page} pages={pages} go={go} />
    </>
  );
}

/** `children` is what the map already says of its focus, after the short answer. */
export function EntityDetails({ view, caps, children }: { view: EntityView; caps: MapCaps; children?: ReactNode }) {
  const [all, showAll] = useState(false);
  const name = shortLabel(view.name);
  if (!view.overview) return <h3>{name}</h3>;
  const { node, why, details, links, places, statements } = view.overview;
  const t = node.totals;
  const facts = declared(details, false);
  // What its kind takes for granted is no key statement: nobody said or showed it.
  const key = statements.filter((s) => s.at).slice(0, caps.statements);
  return (
    <>
      <h3>{name}</h3>
      {name !== view.name && <small>{view.name}</small>}
      <div className="km-state">
        <StateBadge badge={{ text: quietLabel(node) ?? "Active", tone: node.state === "quiet" ? "neutral" : "good" }} />
        <small>{node.last ? "Last record " + day(node.last) : t.records ? "No past record yet" : "No record yet"}</small>
      </div>
      <p><Tally totals={t} /></p>
      <WithYou overview={view.overview} name={name} />
      <WithOthers links={links} name={name} caps={caps} />
      <h4>Importance</h4>
      <p>Ranks {why}</p>
      {key.length > 0 && (
        <>
          <h4>Key statements</h4>
          {statements.length > key.length && (
            <small>
              {key.length} of {statements.length}, most confident first
            </small>
          )}
          <Statements rows={key} />
        </>
      )}
      <ReadMore places={places} />
      {(facts.length > 0 || children) && <h4>What is known</h4>}
      {facts.length > 0 && <Rows rows={facts} />}
      {children}
      <details onToggle={(e) => showAll(e.currentTarget.open)}>
        <summary>All details</summary>
        {all && (
          <>
            <Pages what="statements" rows={statements} per={caps.page}>
              {(rows) => <Statements rows={rows} />}
            </Pages>
            <Pages what="links" rows={links} per={caps.page}>
              {(rows) => (
                <Rows
                  rows={rows.map((l) => ({
                    text: (l.known === "observed" ? "↔ " : l.incoming ? "← " : "→ ") + line(shortLabel(l.name), linkLabel(l)),
                    about: howKnown(l),
                  }))}
                />
              )}
            </Pages>
            <Records of={"entity/" + encodeURIComponent(node.id)} />
            <h4>Kind · {words(view.kind)}</h4>
            {details.about && <p>{sentence(details.about).replace(/\.?$/, ".")}</p>}
            <Rows rows={declared(details, true)} />
          </>
        )}
      </details>
    </>
  );
}

/** The details of an entity the map shows but is not centred on, so it need not move. */
export function ReadEntity({ id, caps }: { id: string; caps: MapCaps }) {
  return <AttachedEntity state={useView<EntityView>("entity", id)} caps={caps} />;
}

/** The same, for one the map has read already. */
export function AttachedEntity({ state, caps }: { state: ViewState<EntityView>; caps: MapCaps }) {
  if (state.status === "loading") return <p role="status">Loading details…</p>;
  if (state.status === "failed") return <p role="alert">{state.error}</p>;
  return (
    <section className="km-attached" aria-label={"About " + shortLabel(state.view.name)}>
      <small className="km-kicker">{state.view.kind}</small>
      <EntityDetails view={state.view} caps={caps} />
    </section>
  );
}
