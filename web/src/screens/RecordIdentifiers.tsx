import { useState } from "react";
import type { GraphNode, Identifier, IdentifierSuggestion, Overview } from "../view";
import type { useIntake } from "./intake";
import { day } from "../time";
import { useLook } from "./Leads";

type Actions = Pick<ReturnType<typeof useIntake>, "act" | "busy">;

export function fieldName(field: string) {
  const labels: Record<string, string> = {
    channel_id: "Chat channel", series: "Meeting series", thread_id: "Thread",
    tracker_id: "Tracker ID", file_address: "File name", link_address: "Link address",
    name: "Also called",
  };
  return labels[field] ?? field;
}

export function IdentifierFields({ fields, initial }: { fields: string[]; initial?: Identifier }) {
  return (
    <div className="interview-fields">
      <label>Matched by
        <select name="identifierField" required defaultValue={initial?.field}>
          {fields.map((key) => <option key={key} value={key}>{fieldName(key)}</option>)}
        </select>
      </label>
      <label>Exact value<input name="identifierValue" required defaultValue={initial?.value} /></label>
      <label>Seen in<input name="identifierSource" required defaultValue={initial?.source} /></label>
      <label>Source account<input name="identifierAccount" defaultValue={initial?.account_id} placeholder="If the record has one" /></label>
    </div>
  );
}

export function identifiers(form: FormData): Identifier[] {
  const values = form.getAll("identifierValue");
  const sources = form.getAll("identifierSource");
  const accounts = form.getAll("identifierAccount");
  return form.getAll("identifierField").map((field, n) => ({
    field: String(field), value: String(values[n]).trim(), source: String(sources[n]).trim(), account_id: String(accounts[n]).trim(),
  }));
}

export function DraftIdentifiers({ fields, initial }: { fields: string[]; initial?: Identifier[] }) {
  const [rows, setRows] = useState(() => (initial ?? []).map((key, id) => ({ id, key })));
  return (
    <>
      {rows.map(({ id, key }) => (
        <div key={id}>
          <IdentifierFields fields={fields} initial={key} />
          <button type="button" className="btn btn-s" onClick={() => setRows(rows.filter((r) => r.id !== id))}>Remove</button>
        </div>
      ))}
      <div>
        <button type="button" className="btn" onClick={() => setRows([...rows, { id: (rows.at(-1)?.id ?? -1) + 1, key: { field: fields[0], value: "", source: "" } }])}>
          Add a thread, channel or file name
        </button>
        <p className="src">Optional. Use the exact value in your records, such as a channel ID or a recurring meeting title.</p>
      </div>
    </>
  );
}

export function SuggestIdentifier({ suggestion, targets, act, busy }: {
  suggestion: IdentifierSuggestion; targets: GraphNode[];
} & Actions) {
  const { field, value, about, count, source, account_id, id } = suggestion;
  const [entity, select] = useState("");
  const label = fieldName(field);
  const { button, behind } = useLook(id, [label, value, source, account_id].filter(Boolean).join(" · "));
  return (
    <form className="interview identifier-review" onSubmit={(e) => {
      e.preventDefault();
      void act("tie", { id, entity });
    }}>
      <div>
        <b>{label} · {about ?? value}</b>
        <div className="src">{[count + " records", source, account_id, about && value].filter(Boolean).join(" · ")}</div>
      </div>
      <label>{label} belongs to
        <select required value={entity} onChange={(e) => select(e.target.value)}>
          <option value="">Choose a person, project or thing</option>
          {targets.map((n) => <option key={n.id} value={n.id}>{n.name} · {n.kind}</option>)}
        </select>
      </label>
      <div className="actions">
        {button}
        <button className={entity ? "btn btn-p" : "btn btn-s"} disabled={busy || !entity}>Confirm {label.toLowerCase()}</button>
        <button type="button" className="btn btn-s" disabled={busy} onClick={() => act("dismiss", { id })}>Ignore</button>
      </div>
      {behind}
    </form>
  );
}

/** How many are asked about at once, as many as World shows of each kind of lead. */
const FIRST = 3;

export function SuggestIdentifiers({ suggestions, targets, act, busy }: {
  suggestions: IdentifierSuggestion[]; targets: (field: string) => GraphNode[];
} & Actions) {
  const [all, showAll] = useState(false);
  return (
    <>
      <h3 className="ai-h">Chats and meetings on no card</h3>
      <p className="src">You can leave these. Choose a card if everything in one is about it.</p>
      {suggestions.slice(0, all ? undefined : FIRST).map((s) => (
        <SuggestIdentifier key={s.id} suggestion={s} targets={targets(s.field)} act={act} busy={busy} />
      ))}
      {suggestions.length > FIRST && (
        <button type="button" className="btn btn-s show-all" aria-expanded={all} onClick={() => showAll(!all)}>
          {all ? "Show fewer" : `Show all ${suggestions.length}`}
        </button>
      )}
    </>
  );
}

export function RecordIdentifiers({ overview, act, busy }: { overview: Overview } & Actions) {
  const [adding, add] = useState(false);
  const { node, identifierFields, identifiers: keys } = overview;
  if (!identifierFields?.length && !keys?.length) return null;
  return (
    <section className="portrait stack" aria-label="Matched in records by">
      <h2>Matched in records by</h2>
      {keys?.map(({ key, since }) => (
        <div key={JSON.stringify(key)}>
          <b>{fieldName(key.field)} · {key.value}</b>
          <p className="src">{[key.source, key.account_id].filter(Boolean).join(" · ")} · Confirmed {day(since)}{key.field === "name" && " · No record joins by a name"}</p>
          {/* A merge gave it this name, and undoing the merge takes it back. */}
          {key.field !== "name" && <button type="button" className="btn btn-s" disabled={busy} aria-label={"Remove " + key.value}
            onClick={() => act("untie", { entity: node.id, previous: { key, since } })}>Remove</button>}
        </div>
      ))}
      {!!identifierFields?.length && (adding ? (
        <form className="interview" onSubmit={async (e) => {
          e.preventDefault();
          const [identifier] = identifiers(new FormData(e.currentTarget));
          if (await act("identify", { entity: node.id, identifier })) add(false);
        }}>
          <IdentifierFields fields={identifierFields} />
          <div className="actions">
            <button className="btn btn-p" disabled={busy}>Confirm</button>
            <button type="button" className="btn" onClick={() => add(false)}>Cancel</button>
          </div>
        </form>
      ) : (
        <div><button type="button" className="btn" onClick={() => add(true)}>Add a thread, channel or file name</button></div>
      ))}
      <small className="src">Records join by exact value. If two cards claim the same value, it matches neither.</small>
    </section>
  );
}
