import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { Link } from "../app/Link";
import { Section, pretty, request } from "../screens/decision/shared";
import { draftable, savable, save, type Done } from "./save";
import { PERSON, addDecision, fill, gaps, heading, questions, remove, sort, type Known, type Question, type Sorted } from "./sort";
import "./capture.css";

/** What the box holds. Today keeps it, because saving the first person replaces the
 * first-run layout, and the box with it, while the rest is still being saved. */
export type Box = {
  text: string;
  /** The subject of the example you started from. */
  about: string;
  sorted?: Sorted;
  asking: boolean;
  busy: boolean;
  done: Done[];
  why: Record<string, string>;
};
export const emptyBox: Box = { text: "", about: "", asking: false, busy: false, done: [], why: {} };

const post = <T,>(path: string, body: unknown) => request<T>(path, { method: "POST", body: JSON.stringify(body) });
const STORY = "I met Maya about the Atlas project. She promised the draft by Friday. Should I ask her to look at section two first?";

function Field({ q, set }: { q: Question; set: (value: string) => void }) {
  const given = { required: q.needed, value: q.value, placeholder: q.hint };
  return (
    <label>
      {q.label}
      {!q.needed && " (optional)"}
      {q.options ? (
        <select required={q.needed} value={q.value} onChange={(e) => set(e.target.value)}>
          <option value="" disabled>
            Choose
          </option>
          {q.options.map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
      ) : /^(?:text|did\d+)$/.test(q.field) ? (
        <textarea rows={2} {...given} ref={(el) => el?.setCustomValidity(q.problem ?? "")} onChange={(e) => set(e.target.value)} />
      ) : (
        <input {...given} ref={(el) => el?.setCustomValidity(q.problem ?? "")} onChange={(e) => set(e.target.value)} />
      )}
      {q.problem && <small className="capture-problem">{q.problem}</small>}
    </label>
  );
}

/** One thing the description was sorted into. The pop-up shows only the fields in `only`. */
function Entry({ x, of, set, only, why }: { x: Sorted; of: string; set: (x: Sorted) => void; only?: Set<string>; why?: string }) {
  const item = x.items.find((i) => i.key === of);
  const name = heading(x, of);
  const fields = questions(x).filter((q) => q.of === of && (!only || only.has(of + q.field)));
  if (only && !fields.length) return null;
  // Each act of a person can be left out alone, except the one a new card starts with.
  const acts = item?.kind === PERSON ? item.acts.length : 0;
  return (
    <fieldset className="capture-entry">
      <legend>{name}</legend>
      {item?.known && <span className="tag">In World</span>}
      {why && (
        <p role="alert" className="capture-problem">
          {why}
        </p>
      )}
      {fields.map((q) => {
        const act = q.field.startsWith("did") && acts > 1 ? +q.field.slice(3) : 0;
        return (
          <div key={q.field}>
            <Field q={q} set={(value) => set(fill(x, q, value))} />
            {act > 0 && (
              <button type="button" className="btn btn-s" aria-label={"Leave this out: " + item!.acts[act].did} onClick={() => set(remove(x, of, act))}>
                Leave this out
              </button>
            )}
          </div>
        );
      })}
      {item?.known && !acts ? (
        <span className="src">Nothing to add to the card.</span>
      ) : (
        <button type="button" className="btn btn-s" aria-label={"Leave out " + name} onClick={() => set(remove(x, of))}>
          Leave out
        </button>
      )}
    </fieldset>
  );
}

/** The pop-up: only what the description did not say. */
function Ask({ x, set, done, cancel }: { x: Sorted; set: (x: Sorted) => void; done: () => void; cancel: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  // A field stays in view once asked, so it does not vanish at the first letter.
  const [asked] = useState(() => new Set<string>());
  gaps(x).forEach((q) => asked.add(q.of + q.field));
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);
  const keys = [...x.items, ...x.links, ...x.decisions].map((i) => i.key);
  const open = keys.filter((k) => questions(x).some((q) => q.of === k && asked.has(k + q.field)));
  return (
    <dialog
      ref={dialog}
      className="capture-ask"
      aria-labelledby="capture-ask-title"
      onCancel={(e) => {
        e.preventDefault();
        cancel();
      }}
    >
      <form
        className="interview"
        onSubmit={(e) => {
          e.preventDefault();
          done();
        }}
      >
        <h2 id="capture-ask-title">A few things it does not say</h2>
        {open.length ? (
          open.map((k) => <Entry key={k} x={x} of={k} set={set} only={asked} />)
        ) : (
          <p>Nothing left to ask.</p>
        )}
        <div className="actions">
          <button className="btn btn-p">Continue</button>
          <button type="button" className="btn" onClick={cancel}>
            Back to my words
          </button>
        </div>
      </form>
    </dialog>
  );
}

const COLUMNS: [string, string, (x: Sorted) => { key: string }[]][] = [
  ["People", "Nobody found.", (x) => x.items.filter((i) => i.kind === PERSON)],
  ["Projects and organizations", "None found.", (x) => x.items.filter((i) => i.kind !== PERSON)],
  ["Links", "None stated.", (x) => x.links],
  ["Decisions", "None found.", (x) => x.decisions],
];

/**
 * "What happened today?" (issue 156): describe a conversation, an event or a decision in
 * your own words. It is sorted here in the browser, only what is missing is asked, and
 * nothing is saved until you choose how.
 */
export function Capture({
  box,
  set,
  known,
  examples,
  focus,
  primary,
  onSave,
  onSaved,
  onClose,
}: {
  box: Box;
  set: Dispatch<SetStateAction<Box>>;
  known: Known[];
  /** Moves each kind can make, offered as questions to start from. */
  examples: Record<string, string[]>;
  focus?: boolean;
  /** Whether sorting is the main thing to do on the screen. */
  primary: boolean;
  onSave: () => void;
  onSaved: () => void;
  onClose?: () => void;
}) {
  const { text, sorted: x, asking, busy, done, why } = box;
  const field = useRef<HTMLTextAreaElement>(null);
  const review = useRef<HTMLFormElement>(null);
  const saved = useRef<HTMLDivElement>(null);
  const about = box.about || (known.length === 1 ? known[0].id : "");
  const subject = known.find((k) => k.id === about);
  const change = (sorted: Sorted) => set((b) => ({ ...b, sorted }));
  const nothing = x && !x.items.length && !x.decisions.length;

  useEffect(() => {
    if (done.length) saved.current?.focus();
  }, [done]);
  // While the pop-up is open the page behind it cannot take the focus, so it moves after.
  const asked = useRef(false);
  useEffect(() => {
    if (asked.current && !asking) (review.current ?? field.current)?.focus();
    asked.current = asking;
  }, [asking]);

  async function store(confirm: boolean) {
    // The fields say what is missing. Enter in one of them never saves.
    if (!x || !review.current?.reportValidity()) return;
    set((b) => ({ ...b, busy: true, why: {} }));
    onSave();
    const r = await save(x, confirm, post);
    const left = r.left.items.length + r.left.links.length + r.left.decisions.length > 0;
    set((b) => ({ ...b, busy: false, done: [...b.done, ...r.done], why: r.why, sorted: left ? r.left : undefined, text: left ? b.text : "", about: "" }));
    onSaved();
  }

  return (
    <Section id="today.capture" title="What happened today?" note="Sorted on this computer. Nothing is sent.">
      <div className="interview">
        <div role="status" tabIndex={-1} ref={saved} className="capture-saved">
          {done.length > 0 && (
            <>
              <b>Saved</b>
              <ul>
                {done.map((d, i) => (
                  <li key={i}>
                    <Link href={d.href}>{d.text}</Link>
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
        <label>
          A conversation, an event or a decision, in your words
          <textarea
            ref={field}
            rows={x ? 2 : 3}
            autoFocus={focus}
            disabled={busy}
            placeholder={STORY}
            value={text}
            onChange={(e) => set((b) => ({ ...b, text: e.target.value, sorted: undefined, why: {}, done: [] }))}
          />
        </label>
        {!text && known.length > 0 && (
          <div className="capture-examples">
            <h3 className="ai-h">Or start with an example</h3>
            <label>
              About whom or what?
              <select value={about} onChange={(e) => set((b) => ({ ...b, about: e.target.value }))}>
                <option value="">Choose a name</option>
                {known.map((k) => (
                  <option key={k.id} value={k.id}>
                    {k.name} · {pretty(k.kind)}
                  </option>
                ))}
              </select>
            </label>
            <div className="chips">
              {(subject ? (examples[subject.kind] ?? []) : []).map((move) => {
                const question = "Should I " + move.replace(/[.?!]+$/, "") + "?";
                return (
                  <button
                    type="button"
                    key={move}
                    className="chip"
                    onClick={() => {
                      set((b) => ({ ...b, text: question, about }));
                      field.current?.focus();
                    }}
                  >
                    {question}
                  </button>
                );
              })}
            </div>
          </div>
        )}
        {nothing && (
          <p role="status">
            No name found. Write people and projects with a capital letter, such as “met Maya” or “the Atlas project”.
          </p>
        )}
        {(!x || nothing) && (
          <div className="actions">
            <button
              type="button"
              className={primary ? "btn btn-p" : "btn"}
              disabled={!text.trim()}
              onClick={() => {
                const sorted = sort(text, known, about);
                set((b) => ({ ...b, sorted, asking: gaps(sorted).length > 0 }));
              }}
            >
              Find people and decisions
            </button>
            {onClose && (
              <button type="button" className="btn" onClick={onClose}>
                Close
              </button>
            )}
          </div>
        )}
      </div>
      {x && asking && (
        <Ask
          x={x}
          set={change}
          done={() => set((b) => ({ ...b, asking: false }))}
          cancel={() => set((b) => ({ ...b, asking: false, sorted: undefined }))}
        />
      )}
      {x && !asking && !nothing && (
        <form ref={review} tabIndex={-1} className="interview capture-review" aria-label="Review before saving" onSubmit={(e) => e.preventDefault()}>
          <fieldset disabled={busy} className="capture-cols">
            {COLUMNS.map(([title, none, list]) => (
              <section key={title} aria-label={title}>
                <h3 className="ai-h">
                  {title} · {list(x).length}
                </h3>
                {list(x).map(({ key }) => (
                  <Entry key={key} x={x} of={key} set={change} why={why[key]} />
                ))}
                {!list(x).length && <p className="src">{none}</p>}
                {title === "Decisions" && (
                  <button type="button" className="btn btn-s" onClick={() => change(addDecision(x, x.decisions.length ? "" : text.trim()))}>
                    Add a decision
                  </button>
                )}
              </section>
            ))}
          </fieldset>
          {x.rest.length > 0 && (
            <details className="note">
              <summary>
                {x.rest.length} {x.rest.length === 1 ? "sentence" : "sentences"} not used
              </summary>
              {x.rest.map((s, i) => (
                <p key={i}>
                  <q>{s}</q>
                </p>
              ))}
            </details>
          )}
          <div className="actions">
            <button type="button" className="btn btn-p" disabled={busy || !savable(x)} data-simulating={busy} onClick={() => void store(true)}>
              {busy ? "Saving…" : "Confirm and save"}
            </button>
            {draftable(x) && (
              <button type="button" className="btn" disabled={busy} onClick={() => void store(false)}>
                Save as drafts
              </button>
            )}
            {onClose && (
              <button type="button" className="btn" disabled={busy} onClick={onClose}>
                Close
              </button>
            )}
            <span>Confirming adds these to World and compares your choices. Drafts wait for review in World.</span>
          </div>
        </form>
      )}
    </Section>
  );
}
