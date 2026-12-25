import { useState, type FormEvent } from "react";
import type { GraphNode, Intake, InterviewMode, Kind, PendingDraft } from "../view";
import { DraftIdentifiers, fieldName, identifiers } from "./RecordIdentifiers";
import { GroundingBadge } from "../parts/Badge";
import { helpOrSlow } from "../capture/sort";

export function useIntake() {
  const [status, setStatus] = useState("");
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  /** The server's reply, or false when the change could not be saved. */
  async function act(action: string, data: Record<string, unknown> = {}): Promise<false | Record<string, unknown>> {
    if (busy) return false;
    setBusy(true);
    setFailed(false);
    setStatus("");
    try {
      const response = await fetch("/intake", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action, ...data }),
      });
      const reply = await response.json();
      if (!response.ok) throw new Error(reply.error || "This change could not be saved.");
      setStatus(
        reply.message ||
          (
            {
              confirm: "Confirmed.",
              draft: "Draft saved for review.",
              ignore: "Dismissed.",
              identify: "Confirmed.",
              tie: "Confirmed.",
              untie: "Removed.",
              dismiss: "Dismissed.",
              edit: "Statement saved.",
              delete: "Row closed.",
              merge: "Merged.",
              undo: "Merge undone.",
            } as Record<string, string>
          )[action],
      );
      return reply;
    } catch (e) {
      setFailed(true);
      setStatus(e instanceof Error ? e.message : "The server did not answer.");
      return false;
    } finally {
      setBusy(false);
    }
  }
  return {
    act,
    busy,
    notice: status && (
      <p className="intake-note" role={failed ? "alert" : "status"}>
        {status}
      </p>
    ),
  };
}

/** Issue 273: the interview's questions in plain words. The terminal asks the server's. */
const PLAIN: Record<string, string> = {
  "Describe one recent exchange in your own words, or leave this and the next two blank.":
    "A recent exchange that shows how they work with you, such as a decision or a review (optional)",
  "In what situation did this happen?": "What was going on when this happened?",
  "Which address or handle identifies them?": "Which email address or chat name do their messages come from?",
  "How strongly? (weak, medium or strong)": "How strongly?",
};
const ANSWERS: Record<string, string> = { up: "Helps", down: "Slows", weak: "Weak", medium: "Medium", strong: "Strong" };

/** A question as the browser asks it. A link names its two ends. */
function plain(q: string, mode: InterviewMode, n: number, from?: GraphNode, to?: GraphNode): string {
  return mode === "link" && n === 0 ? helpOrSlow(from?.name ?? "", to?.name ?? "", to?.kind === "person") : (PLAIN[q] ?? q);
}

/** A link you or your agent drafted, as one question. */
function asked(d: PendingDraft["input"], from: string, to: string, person: boolean) {
  if (d.name.trim().toLowerCase() === "part of") return `Is ${from} part of ${to}?`;
  return `Does ${from} ${d.answers[0] === "down" ? "slow" : "help"} ${person ? to + "’s work" : to}?`;
}

/** Your choice on two names that may be one thing, by its button. */
export const CHOICES: Record<string, string> = { "Same thing": "same", "Part of": "part_of", Different: "different" };

type Act = ReturnType<typeof useIntake>["act"];
export type Start = { draft?: PendingDraft; name?: string; id?: string; kind?: string; mode?: InterviewMode; from?: string; to?: string; lead?: string };

export function Interview({
  intake,
  nodes,
  kinds,
  start,
  open,
  act,
  busy,
  onConfirmed,
}: {
  intake: Intake;
  nodes: GraphNode[];
  kinds: Kind[];
  start?: Start;
  open: (s?: Start) => void;
  act: Act;
  busy: boolean;
  onConfirmed: (mode: InterviewMode) => void;
}) {
  const input = start?.draft?.input;
  const [mode, setMode] = useState<InterviewMode>(input?.mode ?? start?.mode ?? "thing");
  const [selected, setSelected] = useState(input?.kind ?? start?.kind ?? "");
  const fields = kinds.find((k) => k.name === selected)?.identifierFields;
  const [account, setAccount] = useState(input?.mode === "person" ? input.answers[0] : "");
  const [from, setFrom] = useState(input?.from ?? start?.from ?? "");
  const [to, setTo] = useState(input?.to ?? start?.to ?? "");
  const node = (id: string) => nodes.find((n) => n.id === id);
  const entityName = (id: string) => node(id)?.name ?? id;
  const prompts = intake.prompts!;
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const field = (key: string) => String(form.get(key) ?? "").trim();
    const name = field("name");
    const kind = mode === "person" ? "person" : mode === "kind" ? name : field("kind");
    const entry = {
      sentence: field("sentence"),
      mode,
      name,
      kind,
      from: field("from"),
      to: field("to"),
      identifiers: identifiers(form),
      answers: prompts[mode].map((_, i) => field("answer" + i)),
    };
    if (await act("draft", { input: entry, replace: start?.draft?.id ?? start?.id, lead: start?.lead })) open();
  }
  if (start)
    return (
      <form className="interview" onSubmit={submit}>
        <label>
          Describe it in one sentence
          <input autoFocus required name="sentence" defaultValue={input?.sentence} />
        </label>
        <div className="interview-fields">
          <label>
            What are you adding?
            <select value={mode} onChange={(e) => setMode(e.target.value as InterviewMode)}>
              <option value="thing">A project or thing</option>
              <option value="kind">A kind of thing</option>
              <option value="person">A person</option>
              <option value="number">A number</option>
              <option value="link" disabled={nodes.length < 2}>
                A link{nodes.length < 2 && " (confirm two first)"}
              </option>
            </select>
          </label>
          <label>
            Name
            <input required name="name" defaultValue={input?.name ?? start.name} />
          </label>
          {(mode === "thing" || mode === "number") && (
            <label>
              What kind is it?
              <input required name="kind" value={selected} onChange={(e) => setSelected(e.target.value)} list="known-kinds" aria-describedby="kind-hint" />
              <datalist id="known-kinds">
                {kinds.map(({ name }) => <option key={name} value={name} />)}
              </datalist>
            </label>
          )}
          {mode === "link" &&
            ["from", "to"].map((key) => (
              <label key={key}>
                {key === "from" ? "From" : "To"}
                <select name={key} required value={key === "from" ? from : to}
                  onChange={(e) => (key === "from" ? setFrom : setTo)(e.target.value)}>
                  <option value="">Choose a person, project or thing</option>
                  {nodes.map((n) => (
                    <option key={n.id} value={n.id} disabled={n.id === (key === "from" ? to : from)}>
                      {n.name}
                    </option>
                  ))}
                </select>
              </label>
            ))}
        </div>
        {(mode === "thing" || mode === "number") && (
          <div className="src" id="kind-hint">
            Choose a listed kind to use its model{kinds.some((k) => k.name === "work/project") && ", for example work/project"}. Type a new kind such as vendor to start with your own assumptions.
          </div>
        )}
        <div className="src">Interview · {mode === "person" && !account.trim() ? 2 : prompts[mode].length} questions</div>
        {prompts[mode].map((q, i) =>
          mode === "person" && (i === 1 || i === 2) && !account.trim() ? null : (
            <label key={q}>
              {plain(q, mode, i, node(from), node(to))}
              {mode === "link" ? (
                <select name={"answer" + i} required defaultValue={input?.answers[i]}>
                  {(i === 0 ? ["up", "down"] : ["weak", "medium", "strong"]).map((v) => (
                    <option key={v} value={v}>{ANSWERS[v]}</option>
                  ))}
                </select>
              ) : (
                <input
                  name={"answer" + i}
                  required={mode !== "person" || i > 0}
                  defaultValue={input?.mode === mode ? input.answers[i] : ""}
                  type={mode === "number" && i > 0 ? "number" : "text"}
                  step="any"
                  onChange={mode === "person" && !i ? (e) => setAccount(e.target.value) : undefined}
                />
              )}
            </label>
          ),
        )}
        {(mode === "thing" || mode === "number") && !!fields?.length && (
          <DraftIdentifiers key={selected} fields={fields} initial={selected === input?.kind ? input.identifiers : undefined} />
        )}
        <div className="actions">
          <button type="submit" className="btn btn-p" disabled={busy}>
            Save draft
          </button>
          <button type="button" className="btn" onClick={() => open()}>
            Cancel
          </button>
        </div>
      </form>
    );
  return (
    <div className="stack">
      {!intake.pending?.length && (
        <>
          <span>Start with a conversation in <a href="/sources">Sources</a>. For a missing person, project or link, choose <b>Add something</b>.</span>
        </>
      )}
      {intake.pending?.map(({ input: d, id, alike }, n) => (
        <div key={id} className="stack">
          {n > 0 && <div className="hr" />}
          <div>
            {d.mode === "link" ? <b>{asked(d, entityName(d.from), entityName(d.to), node(d.to)?.kind === "person")}</b>
              : <><b>{d.name}</b> · {d.kind} <GroundingBadge grounding="assumed" /></>}
          </div>
          <span>{d.sentence}</span>
          {d.mode === "link" ? (
            <small className="src">
              Yes draws “{d.name}” between them on the map. Forecasts then count a {d.answers[1]} {d.answers[0] === "down" ? "slowing" : "helping"} effect.
            </small>
          ) : <dl className="review">
            {d.identifiers?.map((key) => (
              <div key={JSON.stringify(key)}>
                <dt>{fieldName(key.field)}</dt>
                <dd>{[key.value, key.source, key.account_id].filter(Boolean).join(" · ")}</dd>
              </div>
            ))}
            {prompts[d.mode].map((q, k) => d.answers[k] && (
              <div key={q}>
                <dt>{plain(q, d.mode, k)}</dt>
                <dd>{d.answers[k]}</dd>
              </div>
            ))}
          </dl>}
          {d.mode === "number" && <span className="src">Each end of the range will widen by 10% of its width.</span>}
          {alike?.map((pair) => (
            <div key={pair.id} className="stack">
              <span><b>{pair.name}</b> may be <b>{pair.other_name}</b>. {pair.detail}</span>
              <div className="actions">
                {pair.actions.map((label) => (
                  <button key={label} type="button" disabled={busy} className="btn btn-s" onClick={async () => {
                    if (await act("settle", { id: pair.id, choice: CHOICES[label] }) && label !== "Different") onConfirmed(d.mode);
                  }}>
                    {label}
                  </button>
                ))}
              </div>
            </div>
          ))}
          <div className="actions">
            {!alike && <button type="button" disabled={busy} className="btn btn-p" onClick={async () => {
              if (await act("confirm", { id })) onConfirmed(d.mode);
            }}>
              {d.mode === "link" ? "Yes" : "Confirm"}
            </button>}
            <button type="button" disabled={busy} className="btn" onClick={() => open({ draft: intake.pending![n] })}>
              Edit
            </button>
            <button type="button" disabled={busy} className="btn" onClick={() => act("ignore", { id })}>
              {d.mode === "link" ? "No" : "Discard"}
            </button>
          </div>
        </div>
      ))}
      {!intake.pending?.every((d) => d.input.mode === "link") && <small className="src">{intake.footnote}</small>}
    </div>
  );
}
