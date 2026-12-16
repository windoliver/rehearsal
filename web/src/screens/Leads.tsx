// Leads in "Found in your records": what the records suggest and World does not hold (#170).
// The server counts, orders and caps them. Each is worth a look and is never a fact, so
// nothing here adds or links anything. A draft goes through intake and waits for you.
import { useState, type ReactNode } from "react";
import { Link } from "../app/Link";
import { day } from "../time";
import type { FoundLead, GraphNode, Lead as MapLead, LeadList } from "../view";
import { shortLabel } from "./Connections";
import { Records, Tally } from "./EntityDetails";

/** Why a lead is listed, with the day of the last statement when that is what is old. */
export const leadWhy = (l: Pick<MapLead, "why" | "said">) =>
  l.why + (l.said ? ` Its last statement is from ${day(l.said)}.` : "");

/** The button that opens the records behind a row in place, and what it opens, for the row to place. */
export function useLook(id: string, name: string, more?: ReactNode) {
  const [looking, look] = useState(false);
  return {
    button: (
      <button type="button" className="btn btn-s" aria-expanded={looking} onClick={() => look(!looking)}>
        Look
      </button>
    ),
    behind: looking && (
      <section className="behind" aria-label={"Behind " + name}>
        {more}
        <Records of={"world/lead/" + id} />
      </section>
    ),
  };
}

function Lead({ lead, nodes, draft, ignore, busy }: { lead: FoundLead; nodes: GraphNode[]; draft: () => void; ignore: () => void; busy: boolean }) {
  const ends = lead.entities.flatMap((e) => nodes.find((n) => n.id === e.id) ?? []);
  const name = lead.name ?? lead.entities.map((e) => shortLabel(e.name)).join(" and ");
  const { button, behind } = useLook(
    lead.id,
    name,
    <>
      {ends.length > 0 && (
        <div className="lead-ends">
          {ends.map((n) => (
            <div key={n.id}>
              <Link href={"/world/" + n.kind + "/" + encodeURIComponent(n.id)}>{shortLabel(n.name)}</Link> · {n.kind}
              <small><Tally totals={n.totals} /></small>
              <small>{n.last ? "Last record " + day(n.last) : n.totals.records ? "No past record yet" : "No record yet"}</small>
            </div>
          ))}
        </div>
      )}
      {lead.lead === "missing_link" && (
        <button type="button" className="btn btn-p" onClick={draft}>
          Draft a link
        </button>
      )}
    </>,
  );
  return (
    <div>
      <span>
        <b>{name}</b>
        <small>{leadWhy(lead)}</small>
      </span>
      <span className="actions">
        {button}
        {lead.lead === "not_in_world" && (
          <button type="button" className="btn btn-s" onClick={draft}>
            Draft
          </button>
        )}
        <button type="button" className="btn btn-s" disabled={busy} onClick={ignore}>
          Ignore
        </button>
      </span>
      {behind}
    </div>
  );
}

/** One kind of lead under its heading. `children` are rows of the same kind that World proposes itself. */
export function Leads({ title, list, nodes, others = 0, children, draft, ignore, busy }: {
  title: string;
  list: LeadList;
  nodes: GraphNode[];
  others?: number;
  children?: ReactNode;
  draft: (lead: FoundLead) => void;
  ignore: (lead: FoundLead) => void;
  busy: boolean;
}) {
  const [all, showAll] = useState(false);
  const { total, first, items } = list;
  if (total + others === 0) return null;
  return (
    <section className="leads" aria-label={title}>
      <h3 className="ai-h">
        {title} · {(total + others).toLocaleString("en")}
      </h3>
      <p className="src">Worth a look. Not a fact.</p>
      {children}
      <div className="prop">
        {(all ? items : items.slice(0, first)).map((lead) => (
          <Lead key={lead.id} lead={lead} nodes={nodes} draft={() => draft(lead)} ignore={() => ignore(lead)} busy={busy} />
        ))}
      </div>
      {items.length > first && (
        <button type="button" className="btn btn-s" aria-expanded={all} onClick={() => showAll(!all)}>
          {all ? "Show fewer" : items.length < total ? `Show ${items.length} of ${total.toLocaleString("en")}` : `Show all ${total}`}
        </button>
      )}
    </section>
  );
}
