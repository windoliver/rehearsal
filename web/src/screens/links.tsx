// Links on the map (#168): what each one is and how it is known, the records behind it,
// the filters that say which are drawn, and the legend. The server decides what a filter
// keeps, by the rule `rehearsal map links` uses. The filters live in the page's address.
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { navigate, useLocation } from "../app/router";
import type { Graph, GraphLink, Known } from "../view";
import { APART } from "./apart";
import { howKnown, inRecords, shortLabel } from "./Connections";
import { Records } from "./EntityDetails";
import { sentence } from "./decision/shared";

export const FILTERS = ["known", "strength", "relation", "touches"] as const;

/** The filters in an address, as the server reads them. */
export function filtersOf(search: string): URLSearchParams {
  const all = new URLSearchParams(search);
  return new URLSearchParams(FILTERS.flatMap((name) => (all.get(name) ? [[name, all.get(name)!]] : [])));
}

/** Another place on the map, with the filters kept. */
export function mapUrl(search: string, at: string): string {
  const kept = [at, filtersOf(search).toString()].filter(Boolean).join("&");
  return kept ? "/world?" + kept : "/world";
}

/** What a view of the map adds to its address, after any `own` fields, to mark the links
 * that are drawn. */
export function useDrawn(own = ""): () => string {
  const kept = [own, filtersOf(useLocation().search).toString()].filter(Boolean).join("&");
  return useCallback(() => kept && "?" + kept, [kept]);
}

/** A link seen only in records joins two entities and points at neither. */
export const arrow = (l: { known: Known }) => (l.known === "observed" ? "↔" : "→");

const LIMITS: Record<Known, string> = {
  confirmed: "It is a model assumption you confirmed. This link alone cannot predict an outcome.",
  observed: "No influence is implied, and no simulation reads it.",
  assumed: "No simulation, score or path reads it until you confirm it in World.",
};

type End = { id: string; name: string };

/** One link in words. `behind` lists what both are on at once; otherwise it opens on request.
 * A link only seen in records shows them first, and then what they do not say. */
export function AboutLink({ l, from, to, behind, children }: {
  l: Pick<GraphLink, "known" | "about" | "since" | "records" | "together" | "common"> & { relation: string };
  from: End;
  to: End;
  behind: boolean;
  children?: ReactNode;
}) {
  const [open, show] = useState(behind);
  const seen = l.known === "observed";
  const both = inRecords(l).join(" · ");
  const known = howKnown(l);
  return (
    <div className="km-claim" data-known={l.known}>
      <h3>
        {shortLabel(from.name)} {arrow(l)} {shortLabel(to.name)}
      </h3>
      {!seen && (
        <>
          <p>
            <b>{sentence(l.relation)}</b>
            {l.about && " · " + sentence(l.about).replace(/\.?$/, ".")}
          </p>
          <p>{known}</p>
          <small>{LIMITS[l.known]}</small>
        </>
      )}
      {!both ? (
        <p>No record names both.</p>
      ) : open ? (
        <>
          <p>{seen ? <b>{sentence(both)}</b> : sentence(both)}</p>
          <Records of={"entity/" + encodeURIComponent(from.id)} other={to.id} />
        </>
      ) : (
        <p>
          <button type="button" className="btn" onClick={() => show(true)}>
            Show {both}
          </button>
        </p>
      )}
      {seen && <small>{known}. {LIMITS.observed}</small>}
      {children}
    </div>
  );
}

const KNOWN: [Known, string][] = [
  ["confirmed", "Confirmed by you"],
  ["observed", "Seen in records"],
  ["assumed", "Assumed"],
];

function Choice({ label, any, value, options, set }: {
  label: string;
  any: string;
  value: string;
  options: [value: string, text: string][];
  set: (value: string) => void;
}) {
  // An address can hold a value the map has no more. It still shows what hides the links.
  const known = !value || options.some(([v]) => v === value);
  return (
    <label>
      {label}
      <select value={value} onChange={(e) => set(e.target.value)}>
        <option value="">{any}</option>
        {!known && <option value={value}>{value}</option>}
        {options.map(([v, text]) => (
          <option key={v} value={v}>
            {text}
          </option>
        ))}
      </select>
    </label>
  );
}

/** Which links are drawn. Nothing but the picture changes with them. */
export function LinkFilters({ graph }: { graph: Graph }) {
  const { search } = useLocation();
  const on = filtersOf(search);
  const known = on.get("known")?.split(",") ?? KNOWN.map(([k]) => k as string);
  const go = (edit: (to: URLSearchParams) => void) => {
    const to = new URLSearchParams(search);
    edit(to);
    navigate("/world" + (to.size ? "?" + to.toString() : ""));
  };
  const set = (name: (typeof FILTERS)[number], value: string) => go((to) => (value ? to.set(name, value) : to.delete(name)));
  const reset = () => go((to) => FILTERS.forEach((name) => to.delete(name)));
  const toggle = (k: Known) => {
    const next = KNOWN.map(([x]) => x).filter((x) => known.includes(x) !== (x === k));
    set("known", next.length === KNOWN.length ? "" : next.join(","));
  };
  if (!graph.links.length && !on.size) return null;
  const entities = [...graph.nodes].sort((a, b) => a.name.localeCompare(b.name));
  return (
    <div className="km-link-filter" role="group" aria-label="Links drawn">
      <details>
        <summary>Filter links</summary>
        <div>
          <fieldset>
            <legend>How they are known</legend>
            {KNOWN.map(([k, name]) => (
              <label key={k}>
                <input type="checkbox" checked={known.includes(k)} disabled={known.length === 1 && known[0] === k} onChange={() => toggle(k)} /> {name}
              </label>
            ))}
          </fieldset>
          <Choice label="Least strength" any="Any" value={on.get("strength") ?? ""} set={(v) => set("strength", v)}
            options={[["weak", "Weak"], ["medium", "Medium"], ["strong", "Strong"]]} />
          <Choice label="Kind of link" any="Any" value={on.get("relation") ?? ""} set={(v) => set("relation", v)}
            options={graph.relations.map((r) => [r, sentence(r)])} />
          <Choice label="Only what touches" any="Anyone or anything" value={on.get("touches") ?? ""} set={(v) => set("touches", v)}
            options={entities.map((n) => [n.id, shortLabel(n.name)])} />
        </div>
      </details>
      {on.size > 0 && (
        <span>
          <span role="status">
            {graph.hidden.toLocaleString("en")} {graph.hidden === 1 ? "link" : "links"} hidden
          </span>{" "}
          <button type="button" className="btn" onClick={reset}>
            Reset
          </button>
        </span>
      )}
    </div>
  );
}

/** Everything the map can draw, in the order the legend lists it. */
const LEGEND = [
  ["fact", "Observed"],
  ["model", "Model"],
  ["run", "Decision"],
  ["yours", "Your messages"],
  ["scored", "Scored or exact"],
  ["unscored", "Assumed, not scored yet"],
  ["confirmed", "Confirmed link"],
  ["observed", "Seen in records"],
  ["assumed", "Assumed link"],
  ["apart", APART],
] as const;
export type Drawn = (typeof LEGEND)[number][0];

/** Tell the legend what a drawing holds, for as long as it is on screen. */
export function useLegend(onDraw: (drawn: Drawn[]) => void, kinds: Drawn[]) {
  const held = [...new Set(kinds)].sort().join(" ");
  useEffect(() => {
    onDraw(held.split(" ") as Drawn[]);
    return () => onDraw([]);
  }, [held, onDraw]);
}

/** The kinds of node and link on screen, and no other. */
export function Legend({ drawn }: { drawn: Iterable<Drawn> }) {
  const on = new Set(drawn);
  return (
    <div className="km-legend" role="group" aria-label="Legend">
      {LEGEND.filter(([kind]) => on.has(kind)).map(([kind, text]) => (
        <span key={kind} data-kind={kind}>
          {text}
        </span>
      ))}
    </div>
  );
}
