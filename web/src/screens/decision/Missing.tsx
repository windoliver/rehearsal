import { GroundingBadge } from "../../parts/Badge";
import { day } from "../../time";
import { amount, duration, isTime, percent, pretty, said, sentence } from "./shared";

/** One thing the comparison rests on that is not yet observed (issue 299). */
export type MissingEntry = {
  id: string;
  kind: "input" | "question" | "source";
  entity: string;
  entityName: string;
  name?: string;
  param?: string;
  best?: number;
  unit?: string;
  ends?: { value: number; leader?: string | null; flips: boolean }[];
  question?: string;
  source?: string;
  since?: string;
  effect: "changes" | "untested" | "holds";
  settle: "conversation" | "measurement" | "evidence";
  from: string;
  to: string;
  state: "open" | "declined" | "answered";
  /** What your agent handed in for it, and where your review stands (issue 300). */
  handed?: Handed;
};

/** Records and files handed in for an entry. It waits for your review, then the
 * comparison runs again on the same seed and says whether the lead moved. */
export type Handed = {
  records: number;
  files: number;
  sources: string[];
  state: "waiting" | "comparing" | "compared";
  moved?: boolean | null;
  words?: string;
};

/** What would change the ranking: the line no evidence settles, then the entries. */
export type Missing = { line?: string | null; entries: MissingEntry[] };

/** The entry the next step asks for: the first open one that could change the lead. */
export const firstToFetch = (m?: Missing | null) => m?.entries.find((e) => e.state === "open" && e.effect !== "holds");

const STATE: Record<MissingEntry["state"], string | undefined> = { open: undefined, declined: "Skipped", answered: "Answered" };
const EFFECT: Record<MissingEntry["effect"], string> = {
  changes: "Can change the lead",
  untested: "Not tested",
  holds: "Cannot change the lead",
};

/** A stated value, as exact as it was stated. */
function value(e: MissingEntry, v: number) {
  if (e.unit) return isTime(e.unit) ? duration(v, e.unit) : amount(v, e.unit);
  return e.param === "chance" ? percent(v) + "%" : String(Math.round(v * 100) / 100);
}

function title(e: MissingEntry, questionText?: Record<string, string>) {
  if (e.kind === "input") return e.name + " · " + e.entityName;
  if (e.kind === "question") return sentence(questionText?.[e.question!] || pretty(e.question!)) + " · " + e.entityName;
  return e.source + " · " + e.entityName;
}

/** What the comparison says the entry does to the lead. */
function moves(e: MissingEntry, name: (id: string) => string) {
  if (e.kind === "question") return "No run answers it, so the ranking does not use it.";
  if (e.kind === "source") return `Read up to ${day(e.since!)}. Nothing after that is in this comparison.`;
  const ends = e.ends ?? [];
  const flips = ends.filter((end) => end.flips);
  if (flips.length)
    return flips
      .map((end) => `At ${value(e, end.value)} instead of ${value(e, e.best!)}, “${sentence(name(end.leader ?? ""))}” would lead.`)
      .join(" ");
  if (ends.length) return `Neither ${ends.map((end) => value(e, end.value)).join(" nor ")} changes the lead.`;
  return "The sensitivity runs did not finish, so its effect on the lead is not known.";
}

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** How many records and files came for it, from where, and where your review stands. */
function handedLine(h: Handed) {
  const what = [h.records || !h.files ? count(h.records, "record") : "", h.files ? count(h.files, "file") : ""];
  const from = h.sources.length ? ` from ${h.sources.join(", ")}` : "";
  const came = `${what.filter(Boolean).join(" and ")} handed in${from}.`;
  if (h.state === "waiting") return `${came} Waiting for your review.`;
  if (h.state === "comparing") return `${came} Reviewed. Comparing again on the same seed.`;
  return `${came} ${h.words ?? ""}`;
}

/** What would settle it, and the dates a record must fall in to count. */
function settles(e: MissingEntry) {
  const dates = `from ${day(e.from)} to ${day(e.to)}`;
  if (e.kind === "source") return `Would settle it: ${e.source} read ${dates}, for or against.`;
  if (e.settle === "conversation") return `Would settle it: a comparable request to ${e.entityName} and the reply, ${dates}.`;
  if (e.settle === "measurement") return `Would settle it: a dated measurement of ${e.name}, ${dates}.`;
  return `Would settle it: a dated source for or against, ${dates}.`;
}

function Item({ e, name, questionText, open, busy, mark }: Props & { e: MissingEntry }) {
  const done = e.state === "answered";
  const offer = open && !done && e.effect !== "holds";
  // Under "Cannot change the lead", only a state adds to what the heading says.
  const tag = STATE[e.state] ?? (e.effect === "holds" ? undefined : EFFECT[e.effect]);
  return (
    <li className="decision-line missing-entry" data-entry={e.id} data-state={e.state} data-effect={e.effect}>
      <div>
        <b>{title(e, questionText)}</b> {e.kind === "input" && <GroundingBadge grounding="assumed" />}{" "}
        {tag && <span className="tag">{tag}</span>}
        <p>{moves(e, name)}</p>
        {e.handed && (
          <p className="missing-handed" data-handed={e.handed.state}>
            {handedLine(e.handed)}
          </p>
        )}
        {!done && e.effect !== "holds" && <small>{settles(e)}</small>}
      </div>
      {offer && (
        <div className="actions">
          <button
            type="button"
            className="btn btn-s"
            disabled={busy}
            onClick={() => mark(e.id, e.state === "declined" ? "open" : "declined")}
          >
            {e.state === "declined" ? "Look for it again" : "Skip this"}
          </button>
        </div>
      )}
    </li>
  );
}

type Props = {
  name: (id: string) => string;
  questionText?: Record<string, string>;
  /** The decision is still open: an entry can be skipped or looked for again. */
  open: boolean;
  busy: boolean;
  mark: (entry: string, state: "declined" | "open") => void;
};

/** Compare's "What would change the ranking": what the decision is missing, the entries
 * that could change the lead first. One that cannot change it is marked so, apart, and
 * never offered to look for. */
export function MissingList({ list, explain, ...props }: Props & { list: Missing; explain: (text: string) => string }) {
  const lead = list.entries.filter((e) => e.effect !== "holds");
  const held = list.entries.filter((e) => e.effect === "holds");
  const moved = list.line || list.entries.some((e) => e.effect === "changes");
  return (
    <>
      {list.line ? <p>{said(explain(list.line))}</p> : !moved && <p>The tests found no change in the lead.</p>}
      {lead.length > 0 && (
        <ol className="missing" aria-label="What to check, most likely to change the lead first">
          {lead.map((e) => (
            <Item key={e.id} e={e} {...props} />
          ))}
        </ol>
      )}
      {held.length > 0 && (
        <details className="missing-held">
          <summary>Cannot change the lead · {held.length}</summary>
          <ul className="missing">
            {held.map((e) => (
              <Item key={e.id} e={e} {...props} />
            ))}
          </ul>
        </details>
      )}
    </>
  );
}
