// One expandable row per lead. The server supplies the order, count and evidence.
// Only an explicit save in the interview creates a new draft.
import { useState } from "react";
import { Link } from "../app/Link";
import type { Discovery, Proposal } from "../view";
import { shortLabel } from "./Connections";
import type { Start } from "./intake";

const labels = {
  missing_link: "Missing link",
  not_in_world: "Not in World yet",
  much_depends: "Much depends on it",
};

export function Discover({ leads, proposals, open, decide, ignore, busy }: {
  leads: Discovery[];
  proposals: Map<string, Proposal>;
  open: (start: Start) => void;
  decide: (item: Proposal, label: string) => void;
  ignore: (id: string) => void;
  busy: boolean;
}) {
  const [expanded, expand] = useState<string>();
  return (
    <div role="group" aria-label="Discover" className="discover prop">
      <h3 className="ai-h">Discover · {leads.length}</h3>
      {leads.map((lead) => {
        const { id, entities, name, count, why, records } = lead;
        const proposal = proposals.get(id);
        const pair = lead.lead === "missing_link";
        const title = proposal ? shortLabel(proposal.name) : name ?? entities.map((e) => e.name).join(" and ");
        return (
          <div key={id}>
            <details className="mlist" name="discover" onToggle={(e) => {
              if (e.currentTarget.open) expand(id);
              else expand((current) => current === id ? undefined : current);
            }}>
              <summary>
                <span className="n">{labels[lead.lead]}</span>
                <b>{title}</b>
                <span>{count} {lead.lead === "much_depends" ? "links and open items" : "records"}</span>
                <small>Worth a look. Not a fact.</small>
                {proposal && <span className="src">{[proposal.identifier !== title && proposal.identifier,
                  proposal.kind, proposal.detail, ...(proposal.sources ?? [])].filter(Boolean).join(" · ")}</span>}
              </summary>
              {expanded === id && <div className="lead-detail">
                {entities.length > 0 && <div className="lead-entities">
                  {entities.map((e) => (
                    <div key={e.id}>
                      <Link href={`/world/${e.kind}/${encodeURIComponent(e.id)}`}>{e.name}</Link>
                      <small>{e.kind} · {e.id}</small>
                    </div>
                  ))}
                </div>}
                <span>{why}</span>
                {lead.dependencies?.map((line, i) => <span key={i}>{line}</span>)}
                <div className="actions">
                  {pair && <button type="button" className="btn btn-s" onClick={() =>
                    open({ mode: "link", from: entities[0].id, to: entities[1].id, lead: id })}>Draft a link</button>}
                  {name && <button type="button" className="btn btn-s" onClick={() =>
                    open({ mode: "thing", name, kind: proposal?.kind, lead: id, id: proposal?.id })}>Draft an entity</button>}
                  {!proposal && <button type="button" className="btn" disabled={busy} onClick={() => ignore(id)}>Ignore</button>}
                </div>
                {records.length > 0 ? <Evidence records={records} shared={pair} /> :
                  <small>No source records are attached.</small>}
              </div>}
            </details>
            {proposal?.actions && <span className="actions">
              {proposal.actions.map((action) => <button type="button" key={action} disabled={busy}
                className={action === "Add" ? "btn btn-p" : "btn btn-s"} onClick={() => decide(proposal, action)}>{action}</button>)}
            </span>}
          </div>
        );
      })}
    </div>
  );
}

function Evidence({ records, shared }: { records: Discovery["records"]; shared: boolean }) {
  return (
    <>
      <b>{shared ? "Shared records" : "Source records"} · {records.length}</b>
      <ul className="lead-records">
        {records.map((r) => (
          <li key={r.id}>
            <span>{r.title || r.kind}</span>
            <small>{[r.at, r.source, r.title && r.kind].filter(Boolean).join(" · ")} · <span
              title={r.id} className="lead-id">{r.id}</span></small>
          </li>
        ))}
      </ul>
    </>
  );
}
