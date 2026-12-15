// Drafts in "Found in your records" that an agent or a model made from stored records
// (#184). The server checked that the records say every word. Nothing is added to World
// or to a card until you say so.
import type { DraftedThing, Overview, SaidStatus } from "../view";
import { date } from "./Connections";
import type { useIntake } from "./intake";
import { useLook } from "./Leads";
import { fieldName } from "./RecordIdentifiers";

type Actions = Pick<ReturnType<typeof useIntake>, "act" | "busy">;

function Draft({ id, name, kind, quote, facts, yes, act, busy }: {
  id: string; name: string; kind?: string; quote: string; facts: string[]; yes: string;
} & Actions) {
  const { button, behind } = useLook(id, name);
  return (
    <div>
      <span>
        <b>{name}</b>{kind && " · " + kind}
        <small>“{quote}”</small>
        <small>{facts.join(" · ")}</small>
      </span>
      <span className="actions">
        {button}
        <button type="button" className="btn btn-p" disabled={busy} onClick={() => act("confirm", { id })}>{yes}</button>
        <button type="button" className="btn btn-s" disabled={busy} onClick={() => act("ignore", { id })}>Ignore</button>
      </span>
      {behind}
    </div>
  );
}

export function DraftedThings({ things, ...actions }: { things: DraftedThing[] } & Actions) {
  return (
    <div className="prop">
      {things.map(({ id, name, kind, summary, count, identifiers }) => (
        <Draft key={id} id={id} name={name} kind={kind} quote={summary} yes="Add" {...actions}
          facts={[count + " records", ...identifiers.map((key) => fieldName(key.field) + " " + key.value)]} />
      ))}
    </div>
  );
}

export function Statuses({ statuses, ...actions }: { statuses: SaidStatus[] } & Actions) {
  const title = "Statements to confirm";
  return (
    <section className="leads" aria-label={title}>
      <h3 className="ai-h">{title} · {statuses.length}</h3>
      <p className="src">What a record said on its day. Confirm adds it to the card and changes no forecast.</p>
      <div className="prop">
        {statuses.map(({ id, name, status, quote, at, source }) => (
          <Draft key={id} id={id} name={name + " · " + status} quote={quote} facts={[date(at), source]} yes="Confirm" {...actions} />
        ))}
      </div>
    </section>
  );
}

/** On the card: what records said that you confirmed. */
export function ConfirmedStatuses({ statuses }: { statuses: NonNullable<Overview["statuses"]> }) {
  return (
    <section className="portrait stack" aria-label="Confirmed statements">
      <h2>Confirmed statements</h2>
      {statuses.map(({ status, at, source }) => (
        <div key={status + at}>
          <b>Status · {status}</b>
          <p className="src">{[date(at), source].filter(Boolean).join(" · ")}</p>
        </div>
      ))}
      <small className="src">What a record said on that day. It changes no forecast.</small>
    </section>
  );
}
