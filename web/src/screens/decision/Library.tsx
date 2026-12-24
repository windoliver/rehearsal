import { Fragment, useEffect, useRef, useState, type ReactNode } from "react";
import { Link } from "../../app/Link";
import { Panel } from "../../parts/Panel";
import { AgentRequest } from "../../parts/AgentRequest";
import { day } from "../../time";
import type { At, LedgerRow } from "../../view";
import { Result } from "../Outcome";
import { PointText, Sources, inShort, type Cited } from "./Guidance";
import { date, key, pretty, sentence, useRemote } from "./shared";

type Counts = { text: string; helped: number; harmed: number };
type ClaimTie = { type: "kind" | "trigger" | "person" | "question"; id: string };
/** What a point in use is tied to. A choice is what a move was linked to. */
export type Target = { type: ClaimTie["type"] | "choice"; id: string };
/** What a point speaks for or against: a side of a topic, or a choice (issue 337). */
type Stance = { on: string; way: string; against?: boolean };
type Topic = { id: string; about: string; ways: { id: string; about: string }[] };
/** A section the caps left points out of. */
type Left = { chapter: string | null; section: string | null; drafted: number; points: number };
type Standing = { drafts: number; accepted: number; notes: number; rejected: number; retired: number; used: number };
export type Guide = {
  name: string;
  origin: "given" | "named" | "model";
  counts: Standing;
  /** The points are ids of statements. A rejected point is counted and not listed. */
  chapters: { chapter: string | null; counts: Standing; points: string[] }[];
};
export type Library = {
  guides: Guide[];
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
    target: Target | null;
    legacy: boolean;
    stance: Stance | null;
    sources: Cited[];
    /** The decisions in which you ticked it, newest first, with each forecast that can credit it. */
    decisions: { id: string; text: string; at: At; choice: string | null; results: { address: string; row: LedgerRow }[] }[];
  })[];
  kinds: string[];
  templates: Record<string, string[]>;
  people: Record<string, string>;
  lessons: Lesson[];
  /** By guide. */
  left: Record<string, Left[]>;
  /** By guide, when you added the text it has. */
  added: Record<string, At>;
  topics: Topic[];
};
export type Statement = Library["statements"][number];
/** `too_few`: fewer than ten scored uses, so not yet judged. */
type Lesson = Counts & { origin: string; retired: boolean; too_few: boolean };

/** A lesson's origin and record, such as "ledger · Helped 0 · harmed 1 · too few to judge". */
export const lessonRecord = (l: Lesson) =>
  [l.origin, "Helped " + l.helped, "harmed " + l.harmed, l.too_few && "too few to judge", l.retired && "retired"]
    .filter(Boolean)
    .join(" · ");

// Keep the stable id as the form value. Include the pack in the visible
// label so two templates with the same short name are distinguishable.
function templateName(id: string) {
  const slash = id.lastIndexOf("/");
  if (slash < 0) return id;
  const pack = id.slice(0, slash).replace(/[-_/]/g, " ");
  const version = id.match(/-v(\d+)$/);
  return shortName(id) + " · " + sentence(pack) + (version ? " v" + version[1] : "");
}

/** A template or kind without its pack, such as "Unanswered ask". */
export const shortName = (id: string) => sentence(pretty(id).replace(/^person /, ""));

function methodTitle(title: string) {
  return title.split(" · ").map(templateName).join(" · ");
}

/** A text and a recollection of it are two sources, even under one name. */
export const guideName = (g: Guide) => g.name + { given: "", named: " · recalled", model: " · from a model" }[g.origin];
export const counted = (n: number, one: string, many = one) => n.toLocaleString("en") + " " + (n === 1 ? one : many);

/** What a source or a chapter has. What it has none of is not said. */
function Counted({ counts: c, added }: { counts: Standing; added?: At }) {
  const words = [
    c.drafts > 0 && counted(c.drafts, "draft", "drafts"),
    c.accepted > 0 && counted(c.accepted, "accepted"),
    c.notes > 0 && counted(c.notes, "note", "notes"),
    c.rejected > 0 && counted(c.rejected, "rejected"),
    c.retired > 0 && counted(c.retired, "retired"),
    added && "added " + day(added),
  ];
  return <small>{words.filter(Boolean).join(" · ")}</small>;
}

type Post = <R = object>(path: string, body: unknown, reload?: boolean) => Promise<R | undefined>;

/** Accept every draft of a chapter, or of a guide by its chapters, once you have read them
 * here. */
function AcceptAll({ title, chapters, library, busy, post }: {
  title: string;
  chapters: { chapter: string | null; drafts: Statement[] }[];
  library: Library;
  busy: boolean;
  post: Post;
}) {
  const [selection, choose] = useState("");
  const [open, show] = useState(false);
  const drafts = chapters.flatMap((c) => c.drafts);
  if (drafts.length < 2) return null;
  const all = counted(drafts.length, "draft", "drafts");
  return (
    <details className="accept-chapter" onToggle={(e) => show(e.currentTarget.open)}>
      <summary>Accept all {all}{chapters.length > 1 && " of this guide"}</summary>
      {open && (
        <form
          className="interview"
          aria-label={"Accept " + title}
          onSubmit={(e) => {
            e.preventDefault();
            void post("/methods/accept", { ids: drafts.map((s) => s.id), tie: selectedTie(selection) });
          }}
        >
          <div className="accept-list">
            {chapters.map(({ chapter, drafts }) => (
              <Fragment key={chapter}>
                {chapters.length > 1 && <b>{chapter ?? title}</b>}
                <ul>
                  {drafts.map((s) => <li key={s.id}><PointText text={s.text} /></li>)}
                </ul>
              </Fragment>
            ))}
          </div>
          <Scope library={library} value={selection} choose={choose} label="All of them apply to" />
          <p className="src">
            {!selection && "They are kept as notes, and no answer uses them. "}You can change where each one applies later.
          </p>
          <button className="btn btn-p" disabled={busy}>Accept {all}</button>
        </form>
      )}
    </details>
  );
}

/** The sections a cap left points out of, and a way to draft them. */
function LeftOut({ name, left, busy, post, select }: {
  name: string;
  left: Left[];
  busy: boolean;
  post: Post;
  select: (id: string) => void;
}) {
  const points = left.reduce((n, l) => n + l.points, 0);
  return (
    <details className="left-out">
      <summary>{counted(points, "point", "points")} left out in {counted(left.length, "section", "sections")}</summary>
      <ul>
        {left.map((l, i) => (
          <li key={i}>
            {[l.chapter, l.section].filter(Boolean).join(" › ") || name} · {l.points} left out
            {l.drafted ? ", " + l.drafted + " drafted" : ", none drafted"}
          </li>
        ))}
      </ul>
      <button
        type="button"
        className="btn btn-s"
        disabled={busy}
        onClick={async () => {
          const result = await post<{ first: string | null }>("/methods/more", { name });
          if (result?.first) select(result.first);
        }}
      >
        Draft what was left out
      </button>
    </details>
  );
}

/** Takes a guide out, with what that means said first. */
function RemoveGuide({ name, busy, post }: { name: string; busy: boolean; post: Post }) {
  return (
    <details className="remove-guide">
      <summary>Remove this guide</summary>
      <p className="src">
        This takes out all its points, also those you accepted. Your decisions stay. If you add the guide again, you review it from the start.
      </p>
      <button type="button" className="btn btn-s" disabled={busy} onClick={() => void post("/methods/remove", { name })}>
        Remove {name}
      </button>
    </details>
  );
}

/** Few enough points to show at once. */
const FEW = 12;

/** A guide or a chapter, closed until you open it or choose a point in it. Its points are
 * drawn only then: a shelf of guides holds more than a thousand. */
function Part({ name, label, head, first, holds, children }: {
  name: string;
  label: string;
  head: ReactNode;
  first: boolean;
  holds: boolean;
  children: ReactNode;
}) {
  const [open, set] = useState(first || holds);
  useEffect(() => {
    if (holds) set(true);
  }, [holds]);
  return (
    <section className={name} aria-label={label}>
      <details open={open} onToggle={(e) => set(e.currentTarget.open)}>
        <summary>{head}</summary>
        {open && children}
      </details>
    </section>
  );
}

function PointList({ library, selected, chosen, select, busy, post }: {
  library: Library;
  selected: string;
  /** You chose it. The first of a few is shown unasked. */
  chosen: boolean;
  select: (id: string) => void;
  busy: boolean;
  post: Post;
}) {
  const byId = new Map(library.statements.map((s) => [s.id, s]));
  const drafts = (ids: string[]) => ids.flatMap((id) => byId.get(id) ?? []).filter((s) => s.state === "draft");
  const few = library.statements.length <= FEW;
  const list = useRef<HTMLDivElement>(null);
  // Beside a point the list is lower than it is alone, so bring back the one you chose.
  useEffect(() => {
    if (chosen) list.current?.querySelector("[aria-pressed=true]")?.scrollIntoView({ block: "nearest" });
  }, [chosen, selected]);
  return (
    <div className="point-list" role="group" aria-label="Ideas by source" ref={list}>
      {library.guides.map((g) => (
        <Part name="method-guide" key={g.origin + g.name} label={guideName(g)} first={few}
          holds={g.chapters.some((c) => c.points.includes(selected))}
          head={<><h3>{guideName(g)}</h3><Counted counts={g.counts} added={g.origin === "given" ? library.added[g.name] : undefined} /></>}>
          {g.origin === "given" && library.left[g.name] && (
            <LeftOut name={g.name} left={library.left[g.name]!} busy={busy} post={post} select={select} />
          )}
          {g.chapters.filter((c) => c.counts.drafts > 0).length > 1 && (
            <AcceptAll title={guideName(g)} library={library} busy={busy} post={post}
              chapters={g.chapters.flatMap((c) => (c.counts.drafts > 0 ? { chapter: c.chapter, drafts: drafts(c.points) } : []))} />
          )}
          {g.chapters.map(({ chapter, counts, points: ids }) => {
            const points = ids.flatMap((id) => byId.get(id) ?? []);
            const inside = (
              <>
                <AcceptAll title={chapter ?? g.name} chapters={[{ chapter, drafts: drafts(ids) }]}
                  library={library} busy={busy} post={post} />
                {points.map((s, i) => (
                  <Fragment key={s.id}>
                    {s.section && s.section !== points[i - 1]?.section && <h5>{s.section}</h5>}
                    <button type="button" aria-pressed={selected === s.id} onClick={() => select(s.id)}>
                      <small>
                        {s.state === "draft" ? sentence(s.kind) : methodTitle(s.title)}
                        {s.legacy && " · Choose a tie"}
                      </small>
                      <span>{s.text}</span>
                    </button>
                  </Fragment>
                ))}
              </>
            );
            return chapter ? (
              <Part name="method-chapter" key={chapter} label={chapter} first={few} holds={ids.includes(selected)}
                head={<><h4>{chapter}</h4><Counted counts={counts} /></>}>
                {inside}
              </Part>
            ) : (
              <Fragment key="">{inside}</Fragment>
            );
          })}
          {g.origin === "given" && <RemoveGuide name={g.name} busy={busy} post={post} />}
        </Part>
      ))}
    </div>
  );
}

/** Where you ticked a point as used, and how each forecast that can credit it came out. */
export function Uses({ s }: { s: Statement }) {
  if (!s.decisions.length) return <p className="src">Not used in a decision yet.</p>;
  return (
    <section className="method-uses" aria-label="Decisions that used this point">
      <b>Used in {counted(s.decisions.length, "decision", "decisions")}</b>
      <ul>
        {s.decisions.map((d) => (
          <li key={d.id}>
            <Link href={"/s/" + key(d.id)}>{d.text}</Link>
            <small>{[date(d.at), d.choice && sentence(d.choice)].filter(Boolean).join(" · ")}</small>
            {d.results.map(({ address, row }) => (
              <div className="method-result" key={address}>
                <span>{row.text}</span>
                <span><Result r={row} /></span>
                <Link href={address} aria-label={"Ledger row for " + row.text}>Ledger row</Link>
              </div>
            ))}
            {!d.results.length && <p className="src">No Ledger row. No forecast of this choice can credit the point.</p>}
          </li>
        ))}
      </ul>
    </section>
  );
}

const mapping = {
  claim: ["Assumption", "Choose which decisions this claim applies to. You can change this later."],
  move: ["Possible choice", "Choose where it applies, link it to an existing choice or keep it as a note."],
  cue: ["Trigger", "Choose where it applies, link it to an existing situation trigger or keep it as a note."],
  measure: ["Outcome question", "Choose where it applies, link it to a question with a resolution rule or keep it as a note."],
};

function tieValue(tie: ClaimTie) {
  return tie.type + ":" + tie.id;
}

function selectedTie(value: string): ClaimTie | null {
  const colon = value.indexOf(":");
  if (colon < 0) return null;
  return { type: value.slice(0, colon) as ClaimTie["type"], id: value.slice(colon + 1) };
}

function Scope({ library, value, choose, label = "Applies to" }: {
  library: Library;
  value: string;
  choose: (value: string) => void;
  label?: string;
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
      {label}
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

const stanceValue = (s: Stance | null) => (s ? JSON.stringify([s.on, s.way, !!s.against]) : "");
function stanceOf(value: string): Stance | null {
  if (!value) return null;
  const [on, way, against] = JSON.parse(value) as [string, string, boolean];
  return against ? { on, way, against } : { on, way };
}
/** The one side of a choice: to take it. */
const TAKE = "take";

function stanceWords({ on, way, against }: Stance, topics: Topic[]) {
  const topic = topics.find((t) => t.id === on);
  const side = topic?.ways.find((w) => w.id === way)?.about ?? templateName(on);
  return (against ? "Against " : "For ") + side;
}

/** What two points are compared on. A plain rule compares them, so you can correct it. */
function StancePicker({ library: { topics, templates }, value, choose }: {
  library: Library;
  value: string;
  choose: (value: string) => void;
}) {
  const sides = [
    ...topics.map((t) => ({ label: t.about, options: t.ways.flatMap((w) => [false, true].map((against) => ({ on: t.id, way: w.id, against }))) })),
    { label: "Choice", options: (templates.move ?? []).flatMap((on) => [false, true].map((against) => ({ on, way: TAKE, against }))) },
  ];
  return (
    <label>
      Speaks for or against
      <select value={value} onChange={(e) => choose(e.target.value)}>
        <option value="">Nothing another point can go against</option>
        {sides.map(({ label, options }) => (
          <optgroup key={label} label={label}>
            {options.map((s) => <option key={stanceValue(s)} value={stanceValue(s)}>{stanceWords(s, topics)}</option>)}
          </optgroup>
        ))}
      </select>
    </label>
  );
}

/** The pack drafted from a point, and its name once it is installed. */
type Drafted = { of: string; folder: string; installed?: string };

function MethodPoint({
  s,
  library,
  busy,
  post,
  pack,
  setPack,
}: {
  s: Library["statements"][number];
  library: Library;
  busy: boolean;
  post: Post;
  pack?: Drafted;
  setPack: (pack: Drafted) => void;
}) {
  const [kind, change] = useState(s.kind);
  const [text, write] = useState(s.text);
  const others = library.statements.filter((p) => p.state === "note" && p.kind !== "claim" && p.id !== s.id);
  const draft = s.state === "draft";
  const path = "/methods/" + key(s.id);
  const current = draft ? kind : s.kind;
  const saved = s.legacy ? "legacy" : s.tie ? tieValue(s.tie) : "";
  const [selection, choose] = useState(saved);
  const tie = selectedTie(selection);
  const [target, link] = useState("");
  const [stance, side] = useState(stanceValue(s.stance));
  const speaks = draft ? stanceOf(stance) : s.stance;
  // A point linked to a template applies where the template does.
  const tieable = s.state === "note" || (s.state === "in_use" && (s.kind === "claim" || !!s.tie));
  const applies = <Scope library={library} value={selection} choose={choose} />;
  return (
    <div className="method">
      <div className="method-head">
        <b>{s.name}</b>
        <span className="tag">{s.state === "in_use" || s.state === "note" ? methodTitle(s.title) : pretty(s.state)}</span>
      </div>
      {s.chapter && <p className="src">{[s.chapter, s.section].filter(Boolean).join(" › ")}</p>}
      <div className="point"><PointText text={draft ? text : s.text} /></div>
      <div className="mapping">
        <b>{sentence(current)}</b> → {mapping[current][0]}
      </div>
      {speaks && <p className="src">{stanceWords(speaks, library.topics)}</p>}
      {s.passage ? (
        <details className="method-source">
          <summary>Source passage</summary>
          <small>{s.label} · The wording above is an interpretation.</small>
          <p>
            <q>{s.passage}</q>
          </p>
          <Sources sources={s.sources} />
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
              tie: target ? undefined : tie,
              target: target || undefined,
              stance: stance !== stanceValue(s.stance) ? stanceOf(stance) : undefined,
            });
          }}
        >
          <p className="src">{mapping[kind][1]}</p>
          {!target && applies}
          <details>
            <summary>Edit mapping</summary>
            <label>
              Working wording
              <textarea className="method-editor" rows={3} maxLength={700} value={text} onChange={(e) => write(e.target.value)} />
            </label>
            <label>
              Map as
              <select value={kind} onChange={(e) => {
                change(e.target.value as keyof typeof mapping);
                link("");
              }}>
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
                <select value={target} onChange={(e) => link(e.target.value)}>
                  <option value="">No template</option>
                  {library.templates[kind]?.map((k) => (
                    <option key={k} value={k}>
                      {templateName(k)}
                    </option>
                  ))}
                </select>
              </label>
            )}
            <StancePicker library={library} value={stance} choose={side} />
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
          {(s.state === "in_use" || s.decisions.length > 0) && <Uses s={s} />}
          {tieable && (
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
            const result = await post<{ folder: string }>("/methods/pack", { ids, kind: fields.get("kind") }, false);
            if (result) setPack({ of: s.id, folder: result.folder });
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
                  {p.name} · {mapping[p.kind][0]} · {inShort(p)}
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
            Before you install it, review the passages in <code>points.yaml</code>. Follow <code>README.md</code> to fill in effects and questions.
            Choices stay <b>Not forecast</b> until then. Triggers and questions in <code>drafts/</code> stay inactive.
          </p>
          <button type="button" className="btn btn-s" disabled={busy} onClick={async () => {
            const done = await post<{ pack: string }>("/pack/add", { folder: pack.folder }, false);
            if (done) setPack({ ...pack, installed: done.pack });
          }}>
            Install or update the pack
          </button>
          {pack.installed && <p>The pack “{pack.installed}” is in use.</p>}
        </div>
      )}
    </div>
  );
}

/** The most one guide can be, in bytes, as the server takes it. */
const LARGEST = 64 << 20;

export function Methods() {
  const { vs, post, busy, notice } = useRemote<Library>("/methods");
  const [selected, select] = useState(() => new URLSearchParams(location.search).get("claim") ?? "");
  const [given, fromText] = useState(true);
  const [adding, open] = useState(false);
  const [file, attach] = useState<File>();
  const [called, call] = useState("");
  // Installing its pack turns a note into a choice, drawn anew. What is said of the pack stays.
  const [pack, setPack] = useState<Drafted>();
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
        // Several long guides are listed first, so that each of them is in sight.
        const shelf = v.guides.length > 1 && v.statements.length > FEW;
        const current = v.statements.find((s) => s.id === selected) ?? (shelf ? undefined : v.statements[0]);
        // One point with no chapter needs no list.
        const listed = v.statements.length > 1 || current?.chapter || v.guides.some((g) => g.counts.rejected > 0);
        return (
          <>
            {notice}
            <details className="agent-import">
              <summary>Extract ideas with Claude Code or Codex</summary>
              <AgentRequest task="method" />
            </details>
            <p className="src">
              Tie a point to a kind, trigger, person or question to see it in Compare and Rehearse, where it fits. A claim stays an
              assumption until it is scored.
            </p>
            <details className="src">
              <summary>How a guide is read</summary>
              Every section is read. Methods come first, each whole: what to do, words to use and what to avoid. Up to seven points per section
              and 200 per guide are drafted at once, and what is left out is listed. Where many points apply, an answer gives the few that
              fit what you are answering or writing. You can also link a point to an installed template, or keep it as a note to draft a pack.
            </details>
            <div className={listed && current ? "point-review" : undefined}>
              {listed && <PointList library={v} selected={current?.id ?? ""} chosen={current?.id === selected} select={select} busy={busy} post={post} />}
              {current && (
                <MethodPoint
                  key={current.id + current.state + (current.tie ? tieValue(current.tie) : "")}
                  s={current}
                  library={v}
                  busy={busy}
                  post={post}
                  pack={pack?.of === current.id ? pack : undefined}
                  setPack={setPack}
                />
              )}
            </div>
            {adding ? (
              <form
                className="interview"
                onSubmit={async (e) => {
                  e.preventDefault();
                  const { file: _, ...fields } = Object.fromEntries(new FormData(e.currentTarget));
                  const text = file ? await file.text() : fields.text;
                  const result = await post<{ first: string }>("/methods", { ...fields, text });
                  if (result) {
                    select(result.first);
                    open(false);
                  }
                }}
              >
                {given && (
                  <label>
                    Guide as saved <small>HTML, Markdown or text, up to {LARGEST >> 20} MB</small>
                    <input
                      type="file"
                      name="file"
                      accept=".html,.htm,.md,.markdown,.txt,text/html,text/markdown,text/plain"
                      onChange={(e) => {
                        const chosen = e.target.files?.[0];
                        const large = !!chosen && chosen.size > LARGEST;
                        e.target.setCustomValidity(large ? `This guide is larger than ${LARGEST >> 20} MB. Save it without its pictures, or split it by chapter.` : "");
                        if (large) e.target.reportValidity();
                        attach(chosen);
                        if (chosen) call((typed) => typed || chosen.name.replace(/\.[^.]+$/, ""));
                      }}
                    />
                  </label>
                )}
                <label>
                  Method name
                  <input name="name" required autoFocus value={called} onChange={(e) => call(e.target.value)} />
                </label>
                <label>
                  Source of guidance
                  <select name="origin" onChange={(e) => {
                    fromText(e.target.value === "given");
                    attach(undefined);
                  }}>
                    <option value="given">From the text</option>
                    <option value="named">Named text · recalled</option>
                    <option value="model">Model · no source</option>
                  </select>
                </label>
                {!file && (
                  <label>
                    Text or recalled guidance
                    <textarea required={given} name="text" rows={5} />
                  </label>
                )}
                <span className="src">
                  {given
                    ? "Choose a file, or paste HTML, Markdown or plain text. Only the text is kept. Reuse the method name for an edited guide. Accepted points stay only where their passages still match. "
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
                  attach(undefined);
                  call("");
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
                  <span>{lessonRecord(l)}</span>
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
/** `waiting` hears how many replies wait for your check. */
export function SpotCheck({ waiting }: { waiting?: (n: number) => void }) {
  const { vs, post, busy, notice } = useRemote<{ checks: Check[] }>("/judge/checks");
  const n = vs.status === "ready" ? vs.view.checks.length : undefined;
  useEffect(() => { if (n !== undefined) waiting?.(n); }, [n, waiting]);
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
