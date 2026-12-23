import { useState } from "react";
import { Link } from "../../app/Link";
import { day } from "../../time";
import { key, request, sentence } from "./shared";
import "../../styles/guidance.css";

/** Where a guide says it, in its own words, with the sources it gives (issue 337). */
export type Quote = {
  id: string;
  name: string;
  chapter?: string | null;
  section?: string | null;
  text: string;
  passage?: string | null;
  label: string;
  sources: Cited[];
};
export type Cited = { title: string; address?: string };
export type Point = Quote & {
  title: string;
  choices: string[];
  legacy: boolean;
  /** What your draft does on this point, where its words show it. */
  draft?: { fits: boolean; says: string };
  /** Why it is one of the few given, where many apply. */
  why?: string;
};
type Counted = { for: number; against: number; first?: string | null; last?: string | null };
type Voice =
  | { from: "guide"; guide: Quote }
  | { from: "you"; id: string; says: string; at?: string | null; records: Counted }
  | { from: "records"; id: string; says: string; records: Counted; row: boolean };
type Answer = { keep: "both" | "prefer" | "retire"; side?: string; at: string };
export type Conflict = {
  on: string;
  topic: string;
  person?: string | null;
  name?: string | null;
  /** `more`: how many other points of your guides are on that side. */
  sides: { way: string; about: string; voices: Voice[]; more?: number }[];
  follows?: string | null;
  why: string;
  settled?: Answer | null;
  before?: Answer | null;
};
export type Guidance = {
  points: Point[];
  conflicts: Conflict[];
  note: string;
  /** How many other points you accepted apply here. */
  more?: number;
};

/** What a guide is, said where one is cited. */
export const GUIDE_NOTE = "A guide says what tends to work for people in general. It does not change a simulated share.";

/** Where a guide says it. `under` leaves out a heading that stands right above. */
const place = (q: Quote, under = "") => {
  const heading = q.section?.split(" / ").pop();
  return [q.name, q.chapter, heading && under.endsWith(heading) ? undefined : q.section].filter(Boolean).join(" › ");
};

const DEFENCE = /^The defen[cs]e:/;

/** A point where there is one line of room. A whole method goes by the situation its guide
 * names, or by its first step. The answer to a foul move says that it is one: its heading
 * names the move. */
export function inShort({ text, section }: { text: string; section?: string | null }) {
  const [first, ...rest] = text.split("\n");
  if (!rest.length) return text;
  const heading = section?.split(" / ").pop() ?? "";
  if (DEFENCE.test(text)) return "The defence · " + (heading || rest[0] + " …");
  return heading.split(" ").length > 4 ? heading : first + " …";
}

/** A point in its own lines: the steps of a method in order, then the words to use and
 * what to avoid. */
export function PointText({ text }: { text: string }) {
  const lines = text.split("\n");
  const label = /^(You can say|Avoid|The defen[cs]e):\s*/;
  const steps = lines.filter((l) => !label.test(l));
  const said = (l: string) => <p key={l}><b>{l.match(label)![0]}</b>{l.replace(label, "")}</p>;
  return (
    <>
      {DEFENCE.test(text) && said(lines[0]!)}
      {steps.length > 1 ? <ol>{steps.map((l) => <li key={l}>{l}</li>)}</ol> : steps.map((l) => <p key={l}>{l}</p>)}
      {lines.filter((l) => /^(You can say|Avoid):/.test(l)).map(said)}
    </>
  );
}

/** The sources a guide gives. An address is text until you open it. */
export function Sources({ sources }: { sources: Cited[] }) {
  if (!sources.length) return null;
  return (
    <ul className="guide-sources" aria-label="Sources the guide gives">
      {sources.map((s, i) => (
        <li key={i}>
          {s.title}
          {s.address && (
            <>
              {" · "}
              <a href={s.address} target="_blank" rel="noreferrer">{s.address}</a>
            </>
          )}
        </li>
      ))}
    </ul>
  );
}

/** A guide cited: dashed, with its chapter and section, and its passage and source to
 * open. A record is cited with [Citation], solid. */
export function GuideCitation({ q, short = false }: { q: Quote; short?: boolean }) {
  return (
    <details className="guide-cite">
      <summary>
        <b>Guide</b> · {place(q, short ? inShort(q) : "")}
      </summary>
      {/* What stands above in full is not said twice. */}
      {!q.passage ? <p>{q.label}</p> : (short || q.passage !== q.text) && <p><q>{q.passage}</q></p>}
      <Sources sources={q.sources} />
      <Link href={"/world?methods=1&claim=" + key(q.id)}>Open in Methods</Link>
    </details>
  );
}

function OnDraft({ draft }: { draft?: Point["draft"] }) {
  return draft && (
    <p className="src">
      {draft.says}. {draft.fits ? "That fits this point." : "That goes against this point."}
    </p>
  );
}

/** The points an answer used, each with where its guide says it. Those given for one reason
 * stand together under it. The best fit is given in full, and the whole methods after it
 * open on a click. */
export function Points({ points: given }: { points: Point[] }) {
  if (!given.length) return null;
  const reasons = [...new Set(given.map((p) => p.why))];
  const points = reasons.flatMap((why) => given.filter((p) => p.why === why));
  return (
    <ul className="guide-points">
      {points.map((p, i) => {
        const whole = (
          <>
            <PointText text={p.text} />
            <OnDraft draft={p.draft} />
            <GuideCitation q={p} />
          </>
        );
        return (
          <li key={p.id}>
            {p.why && p.why !== points[i - 1]?.why && <p className="src">{p.why}</p>}
            {i > 0 && p.text.includes("\n") ? <details><summary>{inShort(p)}</summary>{whole}</details> : whole}
          </li>
        );
      })}
    </ul>
  );
}

const records = (n: number) => n + (n === 1 ? " record" : " records");
function span({ first, last }: Counted) {
  if (!first || !last) return "";
  const [from, to] = [day(first), day(last)];
  return from === to ? ", " + from : ", " + from + " to " + to;
}

function Said({ voice: v, points }: { voice: Voice; points: Point[] }) {
  if (v.from === "guide") {
    return (
      <>
        <PointText text={v.guide.text} />
        <OnDraft draft={points.find((p) => p.id === v.guide.id)?.draft} />
        <GuideCitation q={v.guide} />
      </>
    );
  }
  const { records: n } = v;
  const counted = n.for + n.against > 0 && records(n.for) + " for, " + n.against + " against" + span(n);
  return (
    <>
      <p>{v.says}</p>
      <span className="record-fact">
        <b>{v.from === "you" ? "You stated" : "Their records"}</b>
        {v.from === "you" && v.at && " · " + day(v.at)}
        {counted && " · " + counted}
      </span>
    </>
  );
}

const kept = (a: Answer, c: Conflict) =>
  a.keep === "both"
    ? "you kept both"
    : a.keep === "retire"
      ? "you retired one point"
      : "you preferred " + (c.sides.find((s) => s.way === a.side)?.about ?? "one side");

/** Two sides that disagree, side by side, with the one followed and why. */
export function Conflicts({ conflicts, points, busy, settle, remove }: {
  conflicts: Conflict[];
  /** The points the answer used, for what your draft does on them. */
  points: Point[];
  busy: boolean;
  settle: (c: Conflict, keep: Answer["keep"], side?: string) => void;
  /** Take a row off a person's card. */
  remove: (c: Conflict, row: string) => void;
}) {
  return conflicts.map((c) => {
    const voices = c.sides.flatMap((s) => s.voices);
    return (
      <section className="guide-conflict" key={c.on + (c.person ?? "")} aria-label={"These disagree: " + c.topic}>
        <h3>These disagree · {c.topic}{c.name && !c.topic.includes(c.name) ? " · " + c.name : ""}</h3>
        <div className="guide-sides">
          {c.sides.map((s) => (
            <div key={s.way} data-followed={c.follows === s.way || undefined}>
              <b>{sentence(s.about)}{c.follows === s.way && <span className="tag">Followed</span>}</b>
              {s.voices.map((v) => <Said key={v.from === "guide" ? v.guide.id : v.id} voice={v} points={points} />)}
              {!!s.more && <p className="src">{s.more} more of your points {s.more === 1 ? "says" : "say"} the same.</p>}
            </div>
          ))}
        </div>
        <p>
          {c.why}{" "}
          {c.settled && <>Settled {day(c.settled.at)}. It is asked again when new evidence arrives.</>}
          {c.before && <>On {day(c.before.at)} {kept(c.before, c)}. There is new evidence since then.</>}
        </p>
        <details>
          <summary>{c.settled ? "Change this" : "Settle this"}</summary>
          <div className="actions">
            <button type="button" className="btn btn-s" disabled={busy} onClick={() => settle(c, "both")}>Keep both</button>
            {c.sides.map((s) => (
              <button type="button" className="btn btn-s" key={s.way} disabled={busy} onClick={() => settle(c, "prefer", s.way)}>
                Prefer {s.about}{c.name ? " for " + c.name : " here"}
              </button>
            ))}
            {voices.map((v) =>
              v.from === "guide" ? (
                <button type="button" className="btn btn-s" key={v.guide.id} disabled={busy} onClick={() => settle(c, "retire", v.guide.id)}>
                  Retire “{inShort(v.guide)}”
                </button>
              ) : c.person && (v.from === "you" || v.row) ? (
                <button type="button" className="btn btn-s" key={v.id} disabled={busy} onClick={() => remove(c, v.id)}>
                  Remove “{v.says}” from the card
                </button>
              ) : null,
            )}
          </div>
        </details>
      </section>
    );
  });
}

/** Says that the points shown are a few of many. */
export function Closest({ given, more }: { given: number; more?: number }) {
  if (!more) return null;
  return (
    <p className="src">
      The closest fits of {(given + more).toLocaleString("en")} points you accepted. <Link href="/world?methods=1">See all in Methods</Link>
    </p>
  );
}

const cited = (conflicts: Conflict[]) =>
  conflicts.flatMap((c) => c.sides.flatMap((s) => s.voices.flatMap((v) => (v.from === "guide" ? [v.guide.id] : []))));

/** Everything the guidance adds to an answer. It draws nothing when nothing applies. */
export function Advice({ guidance, situation, title, done }: {
  guidance?: Guidance;
  situation?: string | null;
  title: string;
  /** Read the answer again after you settle a conflict. */
  done?: () => void;
}) {
  const [busy, mark] = useState(false);
  const [error, report] = useState("");
  // A conflict as you left it, until the answer it came with is read again.
  const [after, answered] = useState<{ of: Conflict[]; conflicts: Conflict[] }>();
  if (!guidance) return null;
  const conflicts = after?.of === guidance.conflicts ? after.conflicts : guidance.conflicts;
  async function post(c: Conflict, path: string, body: object) {
    mark(true);
    report("");
    try {
      const reply = await request<{ conflict?: Conflict | null }>(path, { method: "POST", body: JSON.stringify(body) });
      const left = conflicts.flatMap((x) => (x !== c ? [x] : reply.conflict ? [reply.conflict] : []));
      answered({ of: guidance!.conflicts, conflicts: left });
      done?.();
    } catch (e) {
      report(e instanceof Error ? e.message : "This could not be saved.");
    } finally {
      mark(false);
    }
  }
  // A point that disagrees with something is shown there, beside the other side.
  const torn = new Set(cited(conflicts));
  return (
    <section className="guide-advice" aria-label={title}>
      {guidance.points.length > 0 && <h3 className="ai-h">{title}</h3>}
      <Points points={guidance.points.filter((p) => !torn.has(p.id))} />
      <Conflicts
        conflicts={conflicts}
        points={guidance.points}
        busy={busy}
        settle={(c, keep, side) =>
          void post(c, "/guidance/settle", { on: c.on, person: c.person, keep, side, situation: situation ?? undefined })}
        remove={(c, id) => void post(c, "/intake", { action: "delete", entity: c.person, id })}
      />
      {guidance.points.length > 0 && <Closest given={guidance.points.length} more={guidance.more} />}
      {(guidance.points.length > 0 || torn.size > 0) && <p className="src">{GUIDE_NOTE}</p>}
      {error && <p role="alert">{error}</p>}
    </section>
  );
}
