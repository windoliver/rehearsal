import { Fragment, useState } from "react";
import { Panel } from "../../parts/Panel";
import { AgentRequest } from "../../parts/AgentRequest";
import { key, pretty, sentence, useRemote } from "./shared";

type Counts = { text: string; helped: number; harmed: number };
type ClaimTie = { type: "kind" | "trigger" | "person" | "question"; id: string };
export type Library = {
  statements: (Counts & {
    id: string;
    kind: keyof typeof mapping;
    label: string;
    name: string;
    chapter?: string;
    section?: string;
    passage?: string;
    state: string;
    title: string;
    tie: ClaimTie | null;
    legacy: boolean;
  })[];
  kinds: string[];
  templates: Record<string, string[]>;
  people: Record<string, string>;
  lessons: (Counts & { origin: string; retired: boolean })[];
};
type Statement = Library["statements"][number];

// Keep the stable id as the form value. Include the pack in the visible
// label so two templates with the same short name are distinguishable.
function templateName(id: string) {
  const slash = id.lastIndexOf("/");
  if (slash < 0) return id;
  const pack = id.slice(0, slash).replace(/[-_/]/g, " ");
  const move = pretty(id).replace(/^person /, "");
  const version = id.match(/-v(\d+)$/);
  return sentence(move) + " · " + sentence(pack) + (version ? " v" + version[1] : "");
}

function methodTitle(title: string) {
  return title.split(" · ").map(templateName).join(" · ");
}

function PointList({ statements, selected, select }: {
  statements: Statement[];
  selected: string;
  select: (id: string) => void;
}) {
  const chapters = new Map<string, Statement[]>();
  for (const point of statements) {
    const key = JSON.stringify([point.name, point.chapter]);
    const group = chapters.get(key) ?? [];
    group.push(point);
    chapters.set(key, group);
  }
  return (
    <div className="point-list" role="group" aria-label="Ideas by source">
      {Array.from(chapters, ([id, points]) => {
        const { name, chapter } = points[0];
        return (
          <div className="method-chapter" key={id}>
            {chapter && <small>{name}</small>}
            <h3>{chapter || name} · {points.length} {points.length === 1 ? "point" : "points"}</h3>
            {points.map((s, i) => (
              <Fragment key={s.id}>
                {s.section && s.section !== points[i - 1]?.section && <h4>{s.section}</h4>}
                <button type="button" aria-pressed={selected === s.id} onClick={() => select(s.id)}>
                  <small>
                    {s.state === "draft" ? sentence(s.kind) : methodTitle(s.title)}
                    {s.legacy && " · Choose a tie"}
                  </small>
                  <span>{s.text}</span>
                </button>
              </Fragment>
            ))}
          </div>
        );
      })}
    </div>
  );
}

const mapping = {
  claim: ["Assumption", "Choose which decisions this claim applies to. You can change this later."],
  move: ["Possible choice", "Link to an existing choice or keep as a note."],
  cue: ["Trigger", "Link to an existing situation trigger or keep as a note."],
  measure: ["Outcome question", "Link to a question with a resolution rule or keep as a note."],
};

function tieValue(tie: ClaimTie) {
  return tie.type + ":" + tie.id;
}

function selectedTie(value: string): ClaimTie | null {
  const colon = value.indexOf(":");
  if (colon < 0) return null;
  return { type: value.slice(0, colon) as ClaimTie["type"], id: value.slice(colon + 1) };
}

function ClaimScope({ library, value, choose }: {
  library: Library;
  value: string;
  choose: (value: string) => void;
}) {
  const { templates, people } = library;
  const targets = {
    kind: library.kinds,
    trigger: templates.cue,
    person: Object.keys(people),
    question: templates.measure,
  };
  const tie = selectedTie(value);
  return (
    <label>
      Applies to
      <select value={value} onChange={(e) => choose(e.target.value)}>
        {value === "legacy" && <option value="legacy" disabled>All decisions · choose a tie</option>}
        {tie && !targets[tie.type].includes(tie.id) && <option value={value} disabled>Previous tie unavailable</option>}
        <option value="">Methods only</option>
        {Object.entries(targets).map(([type, ids]) => (
          <optgroup key={type} label={sentence(type)}>
            {ids.map((id) => (
              <option key={id} value={type + ":" + id}>
                {sentence(type)} · {type === "person" ? sentence(people[id]) : templateName(id)}
              </option>
            ))}
          </optgroup>
        ))}
      </select>
    </label>
  );
}

function MethodPoint({
  s,
  library,
  busy,
  post,
}: {
  s: Library["statements"][number];
  library: Library;
  busy: boolean;
  post: <R = object>(path: string, body: unknown, reload?: boolean) => Promise<R | undefined>;
}) {
  const [kind, change] = useState(s.kind);
  const [text, write] = useState(s.text);
  const [pack, setPack] = useState<{ folder: string; data: string }>();
  const others = library.statements.filter((p) => p.state === "note" && p.kind !== "claim" && p.id !== s.id);
  const draft = s.state === "draft";
  const path = "/methods/" + key(s.id);
  const current = draft ? kind : s.kind;
  const saved = s.legacy ? "legacy" : s.tie ? tieValue(s.tie) : "";
  const [selection, choose] = useState(saved);
  const tie = selectedTie(selection);
  const applies = current === "claim" && <ClaimScope library={library} value={selection} choose={choose} />;
  return (
    <div className="method">
      <div className="method-head">
        <b>{s.name}</b>
        <span className="tag">{s.state === "in_use" || s.state === "note" ? methodTitle(s.title) : pretty(s.state)}</span>
      </div>
      {s.chapter && <p className="src">{[s.chapter, s.section].filter(Boolean).join(" › ")}</p>}
      <p className="point">{draft ? text : s.text}</p>
      <div className="mapping">
        <b>{sentence(current)}</b> → {mapping[current][0]}
      </div>
      {s.passage ? (
        <details className="method-source">
          <summary>Source passage</summary>
          <small>{s.label} · The wording above is an interpretation.</small>
          <p>
            <q>{s.passage}</q>
          </p>
        </details>
      ) : (
        <p className="src">{s.label}</p>
      )}
      {draft ? (
        <form
          className="interview"
          onSubmit={(e) => {
            e.preventDefault();
            void post(path, {
              accept: true,
              kind,
              text: text !== s.text ? text : undefined,
              tie: kind === "claim" ? tie : undefined,
              target: new FormData(e.currentTarget).get("target") || undefined,
            });
          }}
        >
          <p className="src">{mapping[kind][1]}</p>
          {applies}
          <details>
            <summary>Edit mapping</summary>
            <label>
              Working wording
              <textarea className="method-editor" rows={3} maxLength={700} value={text} onChange={(e) => write(e.target.value)} />
            </label>
            <label>
              Map as
              <select value={kind} onChange={(e) => change(e.target.value as keyof typeof mapping)}>
                {Object.entries(mapping).map(([k, [dest]]) => (
                  <option key={k} value={k}>
                    {sentence(k)} → {dest}
                  </option>
                ))}
              </select>
            </label>
            {kind !== "claim" && (
              <label>
                Pack template
                <select key={kind} name="target">
                  <option value="">Keep as a note</option>
                  {library.templates[kind]?.map((k) => (
                    <option key={k} value={k}>
                      {templateName(k)}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </details>
          <div className="actions">
            <button className="btn btn-p" disabled={busy || !text.trim()}>
              Accept
            </button>
            <button type="button" className="btn btn-s" disabled={busy} onClick={() => post(path, { accept: false })}>
              Reject
            </button>
          </div>
        </form>
      ) : (
        <>
          <p className="src">Helped {s.helped} · harmed {s.harmed}</p>
          {s.kind === "claim" && s.state !== "retired" && (
            <form className="interview" onSubmit={(e) => {
              e.preventDefault();
              void post(path + "/tie", { tie });
            }}>
              {s.legacy && <p>This earlier claim still appears on all decisions. Choose a tie or keep it in Methods only.</p>}
              {applies}
              <button className="btn" disabled={busy || selection === saved}>Save tie</button>
            </form>
          )}
        </>
      )}
      {s.state === "note" && s.kind !== "claim" && library.kinds.length > 0 && (
        <form
          className="interview"
          onSubmit={async (e) => {
            e.preventDefault();
            const fields = new FormData(e.currentTarget);
            const ids = [s.id, ...fields.getAll("include")];
            const result = await post<{ folder: string; data: string }>("/methods/pack", { ids, kind: fields.get("kind") }, false);
            if (result) setPack(result);
          }}
        >
          <p>Draft YAML for this note. Review the files before installing the pack.</p>
          <label>
            Kind for this pack
            <select name="kind" defaultValue={library.kinds.includes("people/person") ? "people/person" : library.kinds[0]}>
              {library.kinds.map((kind) => <option key={kind}>{kind}</option>)}
            </select>
          </label>
          {others.length > 0 && (
            <details>
              <summary>Include other notes</summary>
              {others.map((p) => (
                <label key={p.id} className="pack-note">
                  <input type="checkbox" name="include" value={p.id} />
                  {p.name} · {mapping[p.kind][0]} · {p.text}
                </label>
              ))}
            </details>
          )}
          <button className="btn btn-s" disabled={busy}>Draft pack</button>
        </form>
      )}
      {pack && (
        <div className="guidance interview" role="status">
          <label>
            Draft folder
            <input readOnly value={pack.folder} onFocus={(e) => e.currentTarget.select()} />
          </label>
          <p>
            Review the passages in <code>points.yaml</code>. Follow <code>README.md</code> to fill in effects and questions.
            Choices stay <b>Not forecast</b> until then. Triggers and questions in <code>drafts/</code> stay inactive.
          </p>
          <p>After review, run this command to install or update the pack.</p>
          <code>rehearsal --data {quote(pack.data)} pack add {quote(pack.folder)}</code>
        </div>
      )}
    </div>
  );
}

// Only server-provided paths enter this shell command.
const quote = (path: string) => "'" + path.replaceAll("'", "'\\''") + "'";

export function Methods() {
  const { vs, post, busy, notice } = useRemote<Library>("/methods");
  const [selected, select] = useState(() => new URLSearchParams(location.search).get("claim") ?? "");
  const [given, fromText] = useState(true);
  const [adding, open] = useState(false);
  return (
    <Panel
      id="world.methods"
      title="Methods"
      note="Guidance stays separate from evidence"
      panel={vs.status === "ready" ? { status: "ready", data: vs.view } : vs}
      isEmpty={() => false}
      empty=""
    >
      {(v) => {
        const current =
          v.statements.find((s) => s.id === selected) ?? v.statements[0];
        return (
          <>
            {notice}
            <details className="agent-import">
              <summary>Extract ideas with Claude Code or Codex</summary>
              <AgentRequest task="method" />
            </details>
            <p className="src">
              Review up to seven points per section, with up to 200 new drafts per guide.
              Tie a claim to a kind, trigger, person or question to see it in Compare. Claims remain assumptions until scored.
              Link other points to installed templates or keep them as notes to draft a pack.
            </p>
            {current && (
              <div className={v.statements.length > 1 || current.chapter ? "point-review" : undefined}>
                {(v.statements.length > 1 || current.chapter) && (
                  <PointList statements={v.statements} selected={current.id} select={select} />
                )}
                <MethodPoint
                  key={current.id + current.state + (current.tie ? tieValue(current.tie) : "")}
                  s={current}
                  library={v}
                  busy={busy}
                  post={post}
                />
              </div>
            )}
            {adding ? (
              <form
                className="interview"
                onSubmit={async (e) => {
                  e.preventDefault();
                  const result = await post<{ first: string }>("/methods", Object.fromEntries(new FormData(e.currentTarget)));
                  if (result) {
                    select(result.first);
                    open(false);
                  }
                }}
              >
                <label>
                  Method name
                  <input name="name" required autoFocus />
                </label>
                <label>
                  Source of guidance
                  <select name="origin" onChange={(e) => fromText(e.target.value === "given")}>
                    <option value="given">From the text</option>
                    <option value="named">Named text · recalled</option>
                    <option value="model">Model · no source</option>
                  </select>
                </label>
                <label>
                  Text or recalled guidance
                  <textarea required={given} name="text" rows={5} />
                </label>
                <span className="src">
                  {given
                    ? "Paste HTML, Markdown or plain text. Reuse the method name for an edited guide. Accepted points stay only where their passages still match. "
                    : "With a connected model, leave this blank to recall guidance. "}
                  A measure needs a count or a rule for settling the outcome. For a precise mapping, start each line with Claim, Move, Cue or Measure
                  followed by a colon.
                </span>
                <div className="actions">
                  <button className="btn btn-p" disabled={busy}>
                    Draft statements
                  </button>
                  <button type="button" className="btn" onClick={() => open(false)}>
                    Cancel
                  </button>
                </div>
              </form>
            ) : (
              <button
                className="btn"
                onClick={() => {
                  fromText(true);
                  open(true);
                }}
              >
                Add a method
              </button>
            )}
            <div className="hr" />
            <h3 className="ai-h">Playbook · lessons with their record</h3>
            {!v.lessons.length && <p className="src">No lessons yet.</p>}
            <ul className="learn">
              {v.lessons.map((l, i) => (
                <li key={i}>
                  <b>{l.text}</b>
                  <span>
                    {l.origin} · Helped {l.helped} · harmed {l.harmed}
                    {l.retired && " · retired"}
                  </span>
                </li>
              ))}
            </ul>
          </>
        );
      }}
    </Panel>
  );
}

type Check = {
  id: string;
  about: string;
  reply?: string;
  record: string;
  outcome: string;
  outcomes: { outcome: string; means: string }[];
};
export function SpotCheck() {
  const { vs, post, busy, notice } = useRemote<{ checks: Check[] }>("/judge/checks");
  return (
    <Panel
      id="ledger.judge"
      title="Review a reply"
      note="Check 1 in 20 automatically interpreted replies"
      panel={vs.status === "ready" ? { status: "ready", data: vs.view } : vs}
      isEmpty={(d) => !d.checks.length}
      empty="No replies need a review."
    >
      {({ checks: [c] }) => (
        <div className="ask">
          {notice}
          <p>
            <b>{c.about}</b> · Interpreted as {c.outcome}
          </p>
          <p>{c.reply ? <q className="ev">{c.reply}</q> : "Original reply unavailable"}</p>
          <p>How would you rate this reply?</p>
          {c.outcomes.map((o) => (
            <button
              key={o.outcome}
              disabled={busy}
              className="btn judge-answer"
              onClick={() => post("/judge/checks/" + key(c.id), { said: o.outcome })}
            >
              <b>{o.outcome}</b> <span>{o.means}</span>
            </button>
          ))}
        </div>
      )}
    </Panel>
  );
}
