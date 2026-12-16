// Compare · other futures (issue 258), from `/view/compare/{situation}/futures`. The
// checks above move one saved number. A future changes the kind of day: the same choices
// are played again under it, only when you ask, and each future gets one row that says
// whether the lead holds.
import { useState } from "react";
import { key, percent, pretty, sentence, Section, useRemote } from "./shared";

type Change =
  | { set: { behaviour: string; input: string; value: number } }
  | { inject: { event: string; after: string; fields?: Record<string, unknown> } };
type Future = { future: string; for: string; about: string; changes: Change[]; sign?: string | null };
type Says =
  | { says: "running" }
  | { says: "holds"; leader: string }
  | { says: "changes"; from: string | null; to: string }
  | { says: "no_lead"; tied: string[] };
type Order = { leader: string; runner_up: string; pairs: number; low: number; identical: boolean };
type Row = {
  future: Future;
  job: string;
  state: string;
  needs_budget?: string | null;
  done: number;
  asked: number;
  /** Left out while what the runs found is withheld. */
  says?: Says;
  shares?: [string, number][];
  order?: Order | null;
};
type Settable = { behaviour: string; input: string; about: string; now?: number | null; unit?: string | null };
type Puttable = { event: string; about: string };
type FuturesView = {
  kind: string;
  most: number;
  changes: number;
  named: (Future & { yours: boolean; sign_text?: string | null })[];
  allowed: { set: Settable[]; inject: Puttable[]; signs: { trigger: string; text: string }[] };
  rows: Row[];
  withheld?: string | null;
  unplayed: number;
  held?: string | null;
  problems: string[];
};

/** One change being written: which allowed change, and its value or its delay. */
type Writing = { pick: string; value: string; count: string; unit: "m" | "h" | "d" };
type Draft = { for: string; about: string; changes: Writing[]; sign: string };

const UNITS: Record<string, [string, string]> = {
  s: ["second", "seconds"],
  m: ["minute", "minutes"],
  h: ["hour", "hours"],
  d: ["day", "days"],
  w: ["week", "weeks"],
};

/** A length of time as the server writes it, `90m` or `2d`, in words. */
function later(span: string) {
  const n = Number(span.slice(0, -1));
  const unit = UNITS[span.slice(-1)];
  if (!unit || !Number.isFinite(n)) return span;
  return n === 0 ? "at once" : "after " + n + " " + unit[n === 1 ? 0 : 1];
}

const blank = (kind: string): Draft => ({
  for: kind,
  about: "",
  changes: [{ pick: "", value: "", count: "0", unit: "h" }],
  sign: "",
});

const running = (v: FuturesView) => v.rows.some((r) => r.state !== "done" && !r.needs_budget);

export function Futures({ id, name }: { id: string; name: (choice: string) => string }) {
  const { data: v, busy, post, notice } = useRemote<FuturesView>("/view/compare/" + key(id) + "/futures", true, running);
  // What you are writing, kept for this kind so a refresh does not lose it.
  const [writing, write] = useState<Draft>();
  if (!v) return null;
  const draft = writing?.for === v.kind ? writing : blank(v.kind);
  const set = (d: Partial<Draft>) => write({ ...draft, ...d });
  const change = (i: number, c: Partial<Writing>) =>
    set({ changes: draft.changes.map((w, j) => (j === i ? { ...w, ...c } : w)) });
  const settable = (pick: string) => (pick.startsWith("set:") ? v.allowed.set[Number(pick.slice(4))] : undefined);
  const puttable = (pick: string) => (pick.startsWith("inject:") ? v.allowed.inject[Number(pick.slice(7))] : undefined);
  const words = (c: Change) => {
    if ("set" in c) {
      const a = v.allowed.set.find((s) => s.behaviour === c.set.behaviour && s.input === c.set.input);
      return "Sets " + pretty(c.set.input) + " to " + c.set.value + (a?.unit ? " " + a.unit : "") + " · " + (a?.about ?? pretty(c.set.behaviour));
    }
    const a = v.allowed.inject.find((e) => e.event === c.inject.event);
    return sentence(a?.about ?? pretty(c.inject.event)) + " " + later(c.inject.after);
  };
  const says = (r: Row) => {
    if (r.needs_budget) return "Paused · needs budget · " + r.needs_budget;
    if (r.state !== "done" || !r.says || r.says.says === "running")
      return r.state === "done" ? "Played · " + r.asked + " runs" : "Running · " + r.done + " of " + r.asked + " runs";
    const s = r.says;
    switch (s.says) {
      case "holds":
        return "The lead holds · " + sentence(name(s.leader)) + " leads";
      case "changes":
        return "The lead changes to " + sentence(name(s.to)) + (s.from ? " · " + sentence(name(s.from)) + " led the comparison" : "");
      case "no_lead":
        return s.tied.length
          ? "No single choice leads · " + s.tied.map((c) => sentence(name(c))).join(", ") + " score the same"
          : "No choice has a completed run";
    }
  };
  const evidence = (r: Row) => {
    if (!r.shares || r.state !== "done") return null;
    const order = r.order;
    const pair = order
      ? order.identical
        ? "Same score in all " + order.pairs + " paired runs"
        : (order.low > 0 ? "Clear lead" : "Too close to call") + " after " + order.pairs + " paired runs"
      : null;
    // Each choice plays the same number of runs; `asked` counts them all.
    const each = r.shares.length ? Math.round(r.asked / r.shares.length) : 0;
    return [r.shares.map(([c, share]) => sentence(name(c)) + " " + percent(share) + "%").join(" · "), "each a share of " + each + " runs", pair]
      .filter(Boolean)
      .join(" · ");
  };
  const row = (future: string) => v.rows.find((r) => r.future.future === future);
  // Futures you removed after they were played keep their row.
  const gone = v.rows.filter((r) => !v.named.some((f) => f.future === r.future.future));
  const room = v.named.length < v.most;
  const submit = async () => {
    const changes = draft.changes.flatMap((w): Change[] => {
      const s = settable(w.pick);
      if (s) return [{ set: { behaviour: s.behaviour, input: s.input, value: Number(w.value) } }];
      const e = puttable(w.pick);
      if (e) return [{ inject: { event: e.event, after: (Number(w.count) || 0) + w.unit } }];
      return [];
    });
    const body = { for: v.kind, about: draft.about, changes, sign: draft.sign || null };
    if (await post("/futures", body)) write(undefined);
  };
  const line = (f: Future, yours: boolean, signText?: string | null) => {
    const r = row(f.future);
    return (
      <div key={f.future} className="decision-line future-line">
        <div>
          <b>{sentence(f.about)}</b> <span className="tag">{yours ? "Yours" : "From the pack"}</span>
          {f.changes.map((c, i) => (
            <small key={i}>{words(c)}</small>
          ))}
          {f.sign && <small>Early sign · {signText ?? pretty(f.sign)}</small>}
          <p role="status">{r ? says(r) : "Not played yet"}</p>
          {r && evidence(r) && <small>{evidence(r)}</small>}
        </div>
        {yours && (
          <div className="actions">
            <button type="button" className="btn btn-s" disabled={busy} onClick={() => void post("/futures/remove", { future: f.future })}>
              Remove
            </button>
          </div>
        )}
      </div>
    );
  };
  return (
    <Section
      id="compare.futures"
      title="Other futures"
      note={"Up to " + v.most + " for each kind · played only when you ask"}
    >
      {notice}
      <p>
        The checks above move one saved number. A future changes what kind of day it is. The same choices are played
        again under it, with the same runs. It changes no share above and no recommendation.
      </p>
      {v.withheld && <p className="caveat">{v.withheld}</p>}
      {v.named.map((f) => line(f, f.yours, f.sign_text))}
      {gone.map((r) => line(r.future, false))}
      {!v.named.length && !gone.length && <p>No future is named for this kind yet.</p>}
      {v.unplayed > 0 &&
        (v.held ? (
          <p className="caveat">{sentence(v.held)}.</p>
        ) : (
          <div className="actions">
            <button type="button" className="btn btn-p" disabled={busy} onClick={() => void post("/situations/" + key(id) + "/futures")}>
              {v.unplayed === 1 ? "Play under this future" : "Play under " + v.unplayed + " futures"}
            </button>
          </div>
        ))}
      {v.problems.map((p) => (
        <p key={p} className="caveat">
          Not loaded · {p}
        </p>
      ))}
      {room && (v.allowed.set.length > 0 || v.allowed.inject.length > 0) && (
        <details>
          <summary>Name a future</summary>
          <form
            className="interview"
            aria-label="Name a future"
            onSubmit={(e) => {
              e.preventDefault();
              void submit();
            }}
          >
            <label>
              What is different?
              <input required maxLength={120} value={draft.about} onChange={(e) => set({ about: e.target.value })} />
            </label>
            {draft.changes.map((w, i) => {
              const s = settable(w.pick);
              return (
                <div key={i} className="interview-fields">
                  <label>
                    Change {i + 1}
                    <select required value={w.pick} onChange={(e) => change(i, { pick: e.target.value })}>
                      <option value="">Choose a change</option>
                      {v.allowed.set.length > 0 && (
                        <optgroup label="Set a model input">
                          {v.allowed.set.map((a, j) => (
                            <option key={a.behaviour + a.input} value={"set:" + j}>
                              {sentence(pretty(a.input))} · {a.about}
                            </option>
                          ))}
                        </optgroup>
                      )}
                      {v.allowed.inject.length > 0 && (
                        <optgroup label="Add an event">
                          {v.allowed.inject.map((a, j) => (
                            <option key={a.event} value={"inject:" + j}>
                              {sentence(a.about)}
                            </option>
                          ))}
                        </optgroup>
                      )}
                    </select>
                  </label>
                  {s && (
                    <label>
                      To{s.unit ? " (" + s.unit + ")" : ""}
                      <input
                        type="number"
                        step="any"
                        required
                        placeholder={s.now != null ? "Now " + s.now : undefined}
                        value={w.value}
                        onChange={(e) => change(i, { value: e.target.value })}
                      />
                    </label>
                  )}
                  {puttable(w.pick) && (
                    <label>
                      After
                      <span className="oh">
                        <input type="number" min={0} step={1} required value={w.count} onChange={(e) => change(i, { count: e.target.value })} />
                        <select aria-label="Unit" value={w.unit} onChange={(e) => change(i, { unit: e.target.value as Writing["unit"] })}>
                          <option value="m">minutes</option>
                          <option value="h">hours</option>
                          <option value="d">days</option>
                        </select>
                      </span>
                    </label>
                  )}
                  {draft.changes.length > 1 && (
                    <button type="button" className="btn btn-s" onClick={() => set({ changes: draft.changes.filter((_, j) => j !== i) })}>
                      Remove change
                    </button>
                  )}
                </div>
              );
            })}
            {v.allowed.signs.length > 0 && (
              <label>
                Early sign <small>Optional</small>
                <select value={draft.sign} onChange={(e) => set({ sign: e.target.value })}>
                  <option value="">None</option>
                  {v.allowed.signs.map((t) => (
                    <option key={t.trigger} value={t.trigger}>
                      {t.text}
                    </option>
                  ))}
                </select>
              </label>
            )}
            <div className="actions">
              {draft.changes.length < v.changes && (
                <button
                  type="button"
                  className="btn btn-s"
                  onClick={() => set({ changes: [...draft.changes, { pick: "", value: "", count: "0", unit: "h" }] })}
                >
                  Add a change
                </button>
              )}
              <button className="btn" disabled={busy}>
                Save future
              </button>
            </div>
          </form>
        </details>
      )}
      {!room && <small>This kind has {v.most} futures. Remove one of yours to name another.</small>}
    </Section>
  );
}
