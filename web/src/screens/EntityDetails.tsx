// The details beside the map (#166): is this still active, what is attached, and where to
// read more. Read-only, from the same view as the card. A thread, file or link is text
// from a record, so it is never made into something to open.
import { useCallback, useState, type ReactNode } from "react";
import { useView, variant } from "../data/source";
import { GroundingBadge, StateBadge } from "../parts/Badge";
import type { Details, EntityView, Overview, RecordPage, Statement } from "../view";
import { date, shortLabel } from "./Connections";

const PER_PAGE = 20;
const KEY_STATEMENTS = 5;
const count = (n: number, one: string, many = one + "s") => n.toLocaleString("en") + " " + (n === 1 ? one : many);

/** How a link is known. A link only seen in records is never worded as a relation. */
const known = (l: Overview["links"][number]) =>
  l.observed ? "Seen in records, not confirmed as a relation" : "Confirmed by you" + (l.since ? " · since " + date(l.since) : "");

function Statements({ rows }: { rows: Statement[] }) {
  return rows.map((s, i) => (
    <div className="km-claim" key={i}>
      <p>
        {s.when && s.when + " → "}
        <b>{s.then === "people/replied" ? "Reply model" : s.then}</b>
      </p>
      <small>
        <GroundingBadge grounding={s.grounding} /> {[s.basis, s.at ? date(s.at) : "no date"].filter(Boolean).join(" · ")}
      </small>
    </div>
  ));
}

const PLACES = [
  ["threads", "Threads"],
  ["files", "Files"],
  ["links", "Links"],
] as const;

function ReadMore({ more }: { more: Details["more"] }) {
  const named = PLACES.filter(([group]) => more[group].total > 0);
  return (
    <>
      <h4>Where to read more</h4>
      {named.length ? (
        <small>Named in the records, newest first. Nothing here is opened for you.</small>
      ) : (
        <p>No record names a thread, file or link.</p>
      )}
      {named.map(([group, label]) => {
        const { total, items } = more[group];
        return (
          <div key={group} role="group" aria-label={label}>
            <b>{label}</b> <small>{items.length < total ? items.length + " of " + total.toLocaleString("en") : total}</small>
            <ul className="km-places">
              {items.map((p, i) => (
                <li key={i}>
                  {p.name}
                  <small>{[p.source, date(p.at), p.records > 1 && count(p.records, "record")].filter(Boolean).join(" · ")}</small>
                </li>
              ))}
            </ul>
          </div>
        );
      })}
    </>
  );
}

function Pager({ what, page, pages, go }: { what: string; page: number; pages: number; go: (page: number) => void }) {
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
function Pages<T>({ what, rows, children }: { what: string; rows: T[]; children: (rows: T[]) => ReactNode }) {
  const [at, go] = useState(1);
  const pages = Math.ceil(rows.length / PER_PAGE);
  const page = Math.max(1, Math.min(at, pages));
  return (
    <>
      {children(rows.slice((page - 1) * PER_PAGE, page * PER_PAGE))}
      <Pager what={what} page={page} pages={pages} go={go} />
    </>
  );
}

function Records({ id }: { id: string }) {
  const [page, go] = useState(1);
  const query = useCallback(() => "?page=" + page, [page]);
  const state = useView<RecordPage>("entity/" + encodeURIComponent(id) + "/records", undefined, variant(), query);
  if (state.status === "loading") return <p role="status">Loading records…</p>;
  if (state.status === "failed") return <p role="alert">{state.error}</p>;
  const { total, pages, items } = state.view;
  return (
    <>
      <h4>Records · {total.toLocaleString("en")}</h4>
      {total > 0 && <small>Newest first</small>}
      <ul className="km-places">
        {items.map((r, i) => (
          <li key={i}>
            {r.title}
            <small>{[r.what, r.source, date(r.at)].filter(Boolean).join(" · ")}</small>
          </li>
        ))}
      </ul>
      <Pager what="records" page={page} pages={pages} go={go} />
    </>
  );
}

/** `children` is what the map already says of its focus, between the totals and the rest. */
export function EntityDetails({ id, view, children }: { id: string; view: EntityView; children?: ReactNode }) {
  const [all, showAll] = useState(false);
  const name = shortLabel(view.name);
  const d = view.overview?.details;
  if (!d) return <h3>{name}</h3>;
  const links = view.overview?.links ?? [];
  const t = d.totals;
  return (
    <>
      <h3>{name}</h3>
      {name !== view.name && <small>{view.name}</small>}
      <div className="km-state">
        {d.state && (
          <StateBadge
            badge={d.state === "active" ? { text: "Active", tone: "good" } : { text: "Quiet since " + date(d.last ?? ""), tone: "neutral" }}
          />
        )}
        <small>{d.last ? "Last record " + date(d.last) : "No dated record"}</small>
      </div>
      <p>
        {[
          count(t.records, "record"),
          count(t.statements, "statement"),
          count(t.links, "link"),
          count(t.questions, "open question"),
          count(t.requests, "open request"),
          count(t.promises, "open promise"),
        ].join(" · ")}
      </p>
      <p>{d.why}</p>
      {children}
      {d.statements.length > 0 && (
        <>
          <h4>Key statements</h4>
          {d.statements.length > KEY_STATEMENTS && (
            <small>
              {KEY_STATEMENTS} of {d.statements.length}, most confident first
            </small>
          )}
          <Statements rows={d.statements.slice(0, KEY_STATEMENTS)} />
        </>
      )}
      <ReadMore more={d.more} />
      <details onToggle={(e) => showAll(e.currentTarget.open)}>
        <summary>All details</summary>
        {all && (
          <>
            <h4>Statements · {d.statements.length}</h4>
            <Pages what="statements" rows={d.statements}>
              {(rows) => <Statements rows={rows} />}
            </Pages>
            <h4>Links · {links.length}</h4>
            <Pages what="links" rows={links}>
              {(rows) => (
                <ul className="km-places">
                  {rows.map((l, i) => (
                    <li key={i}>
                      {l.observed ? "↔" : l.incoming ? "←" : "→"} {shortLabel(l.name)} · {l.label}
                      <small>{known(l)}</small>
                    </li>
                  ))}
                </ul>
              )}
            </Pages>
            <Records id={id} />
          </>
        )}
      </details>
    </>
  );
}

/** The details of an entity the map shows but is not centred on, so it need not move. */
export function AttachedEntity({ id }: { id: string }) {
  const state = useView<EntityView>("entity", id);
  if (state.status === "loading") return <p role="status">Loading details…</p>;
  if (state.status === "failed") return <p role="alert">{state.error}</p>;
  return (
    <section className="km-attached" aria-label={"About " + shortLabel(state.view.name)}>
      <small className="km-kicker">{state.view.kind}</small>
      <EntityDetails id={id} view={state.view} />
    </section>
  );
}
