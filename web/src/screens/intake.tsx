import { useState, type FormEvent } from "react";
import type { GraphNode, Intake, InterviewMode, PendingDraft } from "../view";
import { GroundingBadge } from "../parts/Badge";

export function useIntake() {
  const [status, setStatus] = useState("");
  const [failed, setFailed] = useState(false);
  const [busy, setBusy] = useState(false);

  async function act(action: string, data: Record<string, unknown> = {}) {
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
              edit: "Statement saved.",
              delete: "Row closed.",
              merge: "Merged.",
              undo: "Merge undone.",
            } as Record<string, string>
          )[action],
      );
      return true;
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
  kinds: string[];
  start?: Start;
  open: (s?: Start) => void;
  act: Act;
  busy: boolean;
  onConfirmed: (mode: InterviewMode) => void;
}) {
  const input = start?.draft?.input;
  const [mode, setMode] = useState<InterviewMode>(input?.mode ?? start?.mode ?? "thing");
  const [account, setAccount] = useState(input?.mode === "person" ? input.answers[0] : "");
  const [from, setFrom] = useState(input?.from ?? start?.from ?? "");
  const [to, setTo] = useState(input?.to ?? start?.to ?? "");
  const entityName = (id: string) => nodes.find((node) => node.id === id)?.name ?? id;
  const prompts = intake.prompts!;
  const fields = intake.identifierFields ?? [];
  const eligible = (id: string) => fields.filter((field) => field.targets.includes(id));
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const field = (key: string) => String(form.get(key) ?? "").trim();
    const name = mode === "identifier" ? entityName(to) : field("name");
    const kind = mode === "person" ? "person" : mode === "kind" ? name : field("kind");
    const entry = {
      sentence: mode === "identifier" ? field("answer0") + " · " + field("answer1") : field("sentence"),
      mode,
      name,
      kind,
      from: field("from"),
      to: field("to"),
      identifiers: input?.mode === mode ? input.identifiers : undefined,
      answers: prompts[mode].map((_, i) => field("answer" + i)),
    };
    if (await act("draft", { input: entry, replace: start?.draft?.id ?? start?.id })) open();
  }
  if (start)
    return (
      <form className="interview" onSubmit={submit}>
        {mode !== "identifier" && (
          <label>
            Describe it in one sentence
            <input autoFocus required name="sentence" defaultValue={input?.sentence} />
          </label>
        )}
        <div className="interview-fields">
          <label>
            What are you adding?
            <select value={mode} onChange={(e) => setMode(e.target.value as InterviewMode)}>
              <option value="thing">An entity</option>
              {fields.some((field) => field.targets.length > 0) && <option value="identifier">A record identifier</option>}
              <option value="kind">A kind</option>
              <option value="person">A person</option>
              <option value="number">An entity with a number</option>
              <option value="link" disabled={nodes.length < 2}>
                A link between entities{nodes.length < 2 && " (confirm two entities first)"}
              </option>
            </select>
          </label>
          {mode === "identifier" ? (
            <label>
              Which entity?
              <select required name="to" value={to} onChange={(e) => setTo(e.target.value)}>
                <option value="">Choose an entity</option>
                {nodes.filter((n) => eligible(n.id).length).map((n) => (
                  <option key={n.id} value={n.id}>{n.name} · {n.kind}</option>
                ))}
              </select>
            </label>
          ) : (
            <label>
              Name
              <input required name="name" defaultValue={input?.name ?? start.name} />
            </label>
          )}
          {(mode === "thing" || mode === "number") && (
            <label>
              What kind is it?
              <input required name="kind" defaultValue={input?.kind ?? start.kind} list="known-kinds" aria-describedby="kind-hint" />
              <datalist id="known-kinds">
                {kinds.map((kind) => <option key={kind} value={kind} />)}
              </datalist>
            </label>
          )}
          {mode === "link" &&
            ["from", "to"].map((key) => (
              <label key={key}>
                {key === "from" ? "From" : "To"}
                <select name={key} required value={key === "from" ? from : to}
                  onChange={(e) => (key === "from" ? setFrom : setTo)(e.target.value)}>
                  <option value="">Choose an entity</option>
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
            Choose a listed kind to use its model{kinds.includes("work/project") && ", for example work/project"}. Type a new kind such as vendor to start with your own assumptions.
          </div>
        )}
        <div className="src">Interview · {prompts[mode].length} questions</div>
        {prompts[mode].map((q, i) =>
          mode === "person" && i > 0 && !account.trim() ? null : (
            <label key={q}>
              {q}
              {mode === "identifier" && i === 0 ? (
                <select key={to} name="answer0" required defaultValue={input?.mode === mode ? input.answers[0] : ""}>
                  <option value="">Choose a field</option>
                  {eligible(to).map(({ key, label }) => <option key={key} value={key}>{label}</option>)}
                </select>
              ) : mode === "link" ? (
                <select name={"answer" + i} required defaultValue={input?.answers[i]}>
                  {(i === 0 ? ["up", "down"] : ["weak", "medium", "strong"]).map((v) => (
                    <option key={v}>{v}</option>
                  ))}
                </select>
              ) : (
                <input
                  name={"answer" + i}
                  required
                  defaultValue={input?.mode === mode ? input.answers[i] : ""}
                  type={mode === "number" && i > 0 ? "number" : "text"}
                  step="any"
                  onChange={mode === "person" && !i ? (e) => setAccount(e.target.value) : undefined}
                />
              )}
            </label>
          ),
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
      {intake.pending?.map(({ input: d, id }, n) => (
        <div key={id} className="stack">
          {n > 0 && <div className="hr" />}
          <div>
            <b>{d.name}</b> · {d.mode === "identifier" ? "Record identifier" : d.kind || "link"} <GroundingBadge grounding="assumed" />
          </div>
          {d.mode !== "identifier" && <span>{d.sentence}</span>}
          <dl className="review">
            {d.mode === "link" && (
              <>
                <dt>Relation</dt>
                <dd>
                  {entityName(d.from)} → {entityName(d.to)}
                </dd>
              </>
            )}
            {d.identifiers?.map((field) => (
              <div key={JSON.stringify(field)}>
                <dt>{field.key.replaceAll("_", " ")}</dt>
                <dd>{field.value} · {field.source}</dd>
              </div>
            ))}
            {prompts[d.mode].map((q, k) => (
              <div key={q}>
                <dt>{q}</dt>
                <dd>{d.answers[k]}</dd>
              </div>
            ))}
          </dl>
          {d.mode === "number" && <span className="src">Each end of the range will widen by 10% of its width.</span>}
          <div className="actions">
            <button type="button" disabled={busy} className="btn btn-p" onClick={async () => {
              if (await act("confirm", { id })) onConfirmed(d.mode);
            }}>
              Confirm
            </button>
            <button type="button" disabled={busy} className="btn" onClick={() => open({ draft: intake.pending![n] })}>
              Edit
            </button>
            <button type="button" disabled={busy} className="btn" onClick={() => act("ignore", { id })}>
              Discard
            </button>
          </div>
        </div>
      ))}
      <small className="src">{intake.footnote}</small>
    </div>
  );
}
