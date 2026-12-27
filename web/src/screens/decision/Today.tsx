import { ForYou, type Personal } from "./ForYou";
import { StatusNote } from "./StatusNote";
import { Citation, type Source } from "./Citation";
import type { Away } from "./Facts";
import { Thinking } from "./Thinking";
import { RecoveryPhrase } from "./Phrase";
import { Capture, emptyBox } from "../../capture/Capture";
import { Pixel } from "../../parts/Pixel";
import { NextDecision } from "../Connections";
import { WorkingOn, isCurrent } from "../Brief";
import { Concluded } from "../Knows";
import type { Insight, WorksOn } from "../../view/entity";
import { spotUrl } from "../MapLevels";
import { Fragment, useRef, useState } from "react";
import { Frame } from "../../app/App";
import { Head, SettingsLinks } from "../../app/common";
import { Link } from "../../app/Link";
import { ago, date, day } from "../../time";
import { Card } from "../../parts/Panel";
import { CountedList } from "../../parts/CountedList";
import { AgentRequest } from "../../parts/AgentRequest";
import { askToRead, ConnectGmail } from "../../app/Agent";
import { Figures, Swatch } from "../../parts/Lists";
import { Rich } from "../../parts/Rich";
import type { Line } from "../../view";
import {
  type Base,
  type Choice,
  type Verdict,
  due,
  key,
  pretty,
  series,
  sentence,
  rationale,
  simulationNote,
  fidelityReason,
  Pick,
  Screen,
  Section,
  useRemote,
} from "./shared";

type Situation = {
  canRehearse: boolean;
  id: string;
  text: string;
  subject: string;
  trigger: string;
  citation?: Source;
  quote?: string;
  deadline: string;
  verdict?: Verdict;
  choices: Choice[];
  note?: string;
  asked?: string;
  /** The futures the trigger that raised it is an early sign of (issue 258). */
  signs?: { future: string; about: string }[];
};
type Party = { kind: string; label?: string; handle?: string; entity?: string };
type Item = {
  id: string;
  sentence: string;
  what: string;
  due?: string;
  due_from_text?: boolean;
  review_at?: string;
  /** When the message or note that states it was made. */
  found_at?: string;
  owner: Party;
  to: Party;
  late: boolean;
  at_risk: boolean;
  confidence: number;
  unnamed_speaker: boolean;
  source: string;
};
/** A coding-agent session whose last turn is its question to you (issue 274): listed under
 * "You owe" until you answer in the session. */
type WaitingSession = { record: string; thread: string; name: string; question: string; asked_at: string };
type Nudge = { eligible: boolean; of: string; kind: string; due: string };
type ReviewLine = { subject: string; question: string; said: string; found?: string };
type Promised = { what: string; due?: string };
type Raise = { text: string };
type Meeting = {
  title: string;
  start: string;
  people: {
    entity: string;
    name: string;
    asks: { at: string; what?: string }[];
    you_owe: Promised[];
    owed_to_you: Promised[];
    to_raise: Raise[];
  }[];
  to_raise: Raise[];
};
type Check = {
  id: string;
  text: string;
  fires_at: string;
  situation?: string;
  subject?: string;
  kind: string;
  /** What raised it, when a pack's trigger did. */
  trigger?: string;
  question?: { text: string; answers: string[]; voids_at: string };
  compared: { text: string; said: string; happened?: string }[];
  meeting?: Meeting;
  review?: {
    forecast: ReviewLine[];
    happened: ReviewLine[];
    changes?: { reason: string; change: { to: string; fields?: string[]; prompt?: string; instructions?: string }; state: string };
  };
};
/** A meeting, the days somebody is away or the weekly review. */
type Coming = {
  /** A time, or a day alone. */
  from: string;
  until?: string;
  /** None when it is that somebody is away. */
  title?: string;
  with: string[];
};
/** The message a card or a check-in is about. */
type Raised = Pick<Situation, "quote" | "citation">;
export type TodayData = Base & {
  personal?: Personal;
  cards: Situation[];
  /** Whom a decision is about and who is away, now or soon. */
  away?: Record<string, Away>;
  /** Your message each check-in waits on, by the check-in. */
  raised?: Record<string, Raised>;
  /** What people you know say they are working on, the newest first. */
  doing?: { entity: string; items: WorksOn[]; focus?: Insight | null }[];
  /** What the next days hold, soonest first. */
  coming: Coming[];
  titles: Record<string, string>;
  people: string[];
  hasRecords?: boolean;
  starters: {
    subjects: Record<string, { name: string | null; kind: string }>;
    examples: Record<string, string[]>;
    questions?: Record<string, string>;
  };
  sync?: string;
  /** The sources that only an agent reads for the app, and how long ago it last read each. */
  handed?: { name: string; read: string }[];
  pendingRecords: number;
  /** People your records name that you have not confirmed. Asks are read only from
   * people you confirmed (issue 261). */
  unconfirmedPeople: number;
  board: {
    daily_limit: number;
    today: Nudge[];
    grouped: Nudge[];
    later: Nudge[];
    missed: Nudge[];
    check_ins: Check[];
    next_batch?: string;
  };
  items: { you_owe: Item[]; waiting_sessions?: WaitingSession[]; owed_to_you: Item[]; maybe: Item[] };
  triggers: { trigger: string; mode: string; note?: string; of: number; dismissed: number }[];
  health: { name: string; replies: number; why: string }[];
  scored: number;
  score?: number;
  calibration?: number;
  baseline?: [string, number];
  corrected: Line[];
  updates?: Update[];
};
/** What is open before a meeting. The check-in's own `text` says the same, for a reader
 * with no screen. */
/** Today's subtitle: what waits on you, in counts, leaving out a zero. Each held-back
 * card says why. */
export const todayCounts = (decide: number, held: number, items: number) =>
  [
    decide ? decide + " to decide" : "",
    held ? held + " held back" : "",
    decide || held ? "" : "Nothing to decide",
    `${items} open action ${items === 1 ? "item" : "items"}`,
  ].filter(Boolean).join(" · ") + ".";
/** When each source that your agent reads for the app was last read. */
export function lastRead(sources: NonNullable<TodayData["handed"]>) {
  const list = (parts: string[]) => new Intl.ListFormat("en").format(parts);
  const together = (read: string) => sources.filter((s) => s.read === read).map((s) => s.name);
  const times = [...new Set(sources.map((s) => s.read))];
  return "Last read from " + list(times.map((read) => list(together(read)) + " " + read)) + ". ";
}
/** Why "You owe" may be empty: asks from people you have not confirmed are not read.
 * `rehearsal items` prints the same line. */
export const unconfirmedLine = (n: number) =>
  n === 1
    ? "1 person in your records is not confirmed. Asks from them are not listed yet."
    : `${n} people in your records are not confirmed. Asks from them are not listed yet.`;
/** The panel says "Due now" only above a check-in that is. */
export const comingNote = (due: number) => (due > 0 ? "Due now" : "Next 7 days");

/** Whom a check-in says you wait for, and your message to them, as on a decision's card. */
export const Waits = ({ on, who }: { on?: Raised; who?: string | null }) =>
  on?.quote ? (
    <p className="sit-why">
      {who} · <q className="ev">{on.quote}</q>
      {on.citation && <> · <Citation source={on.citation} /></>}
    </p>
  ) : null;

/** The last 30 days of scores, the people models and the triggers. Figures appear once
 * something is scored. A trigger gets a row of its own only when it is not simply active
 * with nothing dismissed. */
export function ModelHealth({ v, busy, on }: {
  v: Pick<TodayData, "scored" | "score" | "baseline" | "calibration" | "health" | "triggers">;
  busy: boolean;
  on: (trigger: string) => void;
}) {
  const routine = v.triggers.filter((t) => t.mode === "active" && t.dismissed === 0 && !t.note);
  const notable = v.triggers.filter((t) => !routine.includes(t));
  return (
    <>
      {v.scored > 0 ? (
        <Figures
          figures={[
            { label: "Forecasts scored", value: String(v.scored) },
            { label: "Brier score", value: v.score?.toFixed(3) ?? "—" },
            { label: v.baseline ? pretty(v.baseline[0]) : "Best baseline", value: v.baseline?.[1].toFixed(3) ?? "—" },
            { label: "Calibration error", value: v.calibration?.toFixed(3) ?? "—" },
          ]}
        />
      ) : (
        <p className="src">No forecast scored in 30 days.</p>
      )}
      <ul className="learn">
        {v.health.map((p) => (
          <li key={p.name}>
            <b>
              <Link href={"/chat/" + key(p.name)}>{sentence(p.name)}</Link> · {p.replies} replies
            </b>
            <span>{fidelityReason(p.why)}</span>
          </li>
        ))}
      </ul>
      <h3 className="ai-h">Triggers</h3>
      {routine.length > 0 && (
        <details className="src">
          <summary>
            {routine.length} active, none dismissed
          </summary>
          {routine.map((t) => sentence(pretty(t.trigger))).join(", ")}.
        </details>
      )}
      <ul className="learn">
        {notable.map((t) => (
          <li key={t.trigger}>
            <b>
              {sentence(pretty(t.trigger))} · {pretty(t.mode)}
            </b>
            <span>
              {t.dismissed} dismissed of {t.of}. {t.note}
            </span>
            {t.mode === "off" && (
              <button className="btn btn-s" disabled={busy} onClick={() => on(t.trigger)}>
                Switch on
              </button>
            )}
          </li>
        ))}
      </ul>
      {!v.triggers.length && <p className="src">No triggers installed.</p>}
    </>
  );
}

function before(m: Meeting) {
  const promise = (how: string, p: Promised) => `${how} "${p.what}"` + (p.due ? " by " + day(p.due) : "");
  const people = m.people.map((p) =>
    [
      ...p.asks.map((a) => `asked you on ${day(a.at)}, not answered` + (a.what ? `: "${a.what}"` : "")),
      ...p.you_owe.map((x) => promise("you owe", x)),
      ...p.owed_to_you.map((x) => promise("owes you", x)),
      ...p.to_raise.map((r) => `"${r.text}" can be raised here`),
    ].join("; "),
  );
  return [
    `Before "${m.title}" at ${date(m.start)}.`,
    ...people.map((said, n) => `${m.people[n]!.name}: ${said}.`),
    ...(m.to_raise.length ? [`To raise here: ${m.to_raise.map((r) => `"${r.text}"`).join("; ")}.`] : []),
  ].join(" ");
}
/** How many open asks show at once. */
const OPEN = 5;
/** Each open ask in either direction. The name of someone you confirmed opens their card
 * at that ask, and an ask you owe a person can be rehearsed (issue 270). Nothing is ticked
 * here: an ask closes when a record answers it. Under "You owe" come the coding-agent
 * sessions waiting for your answer: each by its name, its question and how long it has
 * waited. The first few show, in the order they fall due or come up
 * for review, until you ask for the rest. */
export function Items({ items, subjects, incoming = false, waiting = [] }: {
  items: Item[];
  subjects: TodayData["starters"]["subjects"];
  incoming?: boolean;
  waiting?: WaitingSession[];
}) {
  const [all, showAll] = useState(false);
  const party = (p: Party) => (p.entity && subjects[p.entity]?.name) || p.handle || p.label || p.entity || "You";
  return !items.length && !waiting.length ? (
    <p className="src">Nothing open.</p>
  ) : (
    <>
    <ul className="learn">
      {items.slice(0, all ? undefined : OPEN).map((i) => {
        const them = incoming ? i.owner : i.to;
        const known = them.entity ? subjects[them.entity] : undefined;
        const person = known?.kind.split("/").pop() === "person";
        return (
          <li key={i.id}>
            <b>
              {known ? <Link href={spotUrl("", { focus: them.entity, open: true, item: i.id })}>{party(them)}</Link> : party(them)} · {i.what}
            </b>
            {i.sentence.trim() !== i.what.trim() && <q className="ev">{i.sentence}</q>}
            <span>
              {due(i) ?? (i.found_at ? "Since " + day(i.found_at) : "No date")}
              {i.late ? " · Late" : i.at_risk ? " · At risk" : ""}
              {!incoming && person && <> · <Link href={"/chat/" + key(them.entity!) + "?ask=" + key(i.id)}>Rehearse a reply</Link></>}
            </span>
          </li>
        );
      })}
      {waiting.map((w) => (
        <li key={w.record}>
          <b>{w.name}</b>
          <q className="ev">{w.question}</q>
          <span>Asked {ago(w.asked_at)}</span>
        </li>
      ))}
    </ul>
    {items.length > OPEN && (
      <button type="button" className="btn btn-s show-all" aria-expanded={all} onClick={() => showAll(!all)}>
        {all ? "Show fewer" : "Show all " + items.length}
      </button>
    )}
    </>
  );
}
/** How many people a meeting names. */
const NAMED = 3;
/** What the next days hold, soonest first. A meeting that a check-in above prepares is
 * there already. */
export function ComingUp({ coming, checks, subjects }: {
  coming: Coming[];
  checks: Pick<Check, "meeting">[];
  subjects: TodayData["starters"]["subjects"];
}) {
  const [all, showAll] = useState(false);
  const rows = coming.filter((c) => !checks.some(({ meeting: m }) => m && m.start === c.from && m.title === c.title));
  const names = (ids: string[]) =>
    ids.slice(0, NAMED).map((id, n) => (
      <Fragment key={id}>
        {n > 0 && ", "}
        <Link href={spotUrl("", { focus: id, open: true })}>{subjects[id]?.name ?? sentence(id)}</Link>
      </Fragment>
    ));
  return !rows.length ? (
    <p className="src">Nothing in the next 7 days.</p>
  ) : (
    <>
      <ul className="learn">
        {rows.slice(0, all ? undefined : OPEN).map((c) => (
          <li key={[c.from, c.title, ...c.with].join()}>
            <b>
              {date(c.from)}
              {c.until && " to " + date(c.until)}
            </b>
            {c.title ? (
              <span>
                {c.title}
                {c.with.length > 0 && <> · {names(c.with)}</>}
                {c.with.length > NAMED && ` and ${c.with.length - NAMED} more`}
              </span>
            ) : (
              <span>{names(c.with)} is away</span>
            )}
          </li>
        ))}
      </ul>
      {rows.length > OPEN && (
        <button type="button" className="btn btn-s show-all" aria-expanded={all} onClick={() => showAll(!all)}>
          {all ? "Show fewer" : "Show all " + rows.length}
        </button>
      )}
    </>
  );
}
/** Whether a weekly review has anything in it. An empty one asks nothing of you. */
const reviewed = (c: Check) => !c.review || !!c.review.changes || c.review.forecast.length + c.review.happened.length > 0;

export function Review({ review: r }: { review: NonNullable<Check["review"]> }) {
  if (!r.changes && !r.forecast.length && !r.happened.length)
    return <p className="src">No forecast was made or settled this week, and no change is proposed.</p>;
  return (
    <>
      {(
        [
          ["What was forecast", r.forecast],
          ["What happened", r.happened],
        ] as const
      ).map(([title, lines]) => (
        <div key={title}>
          <h3 className="ai-h">{title}</h3>
          {lines.length ? (
            lines.map((l, i) => (
              <p key={i}>
                {l.subject} · {pretty(l.question)} · {title === "What happened" ? l.found : l.said}
              </p>
            ))
          ) : (
            <p className="src">None this week.</p>
          )}
        </div>
      ))}
      <h3 className="ai-h">What changes</h3>
      <p>
        {r.changes ? (
          <>
            {r.changes.reason} · {r.changes.state} <br />
            {r.changes.change.to === "card_fields"
              ? "Show these card fields · " + r.changes.change.fields?.join(", ")
              : r.changes.change.prompt + " · " + r.changes.change.instructions}
          </>
        ) : (
          "No proposal this week."
        )}
      </p>
    </>
  );
}

/** What the people you know are working on, each with where they said it. */
function Doing({ doing, subjects }: { doing: NonNullable<TodayData["doing"]>; subjects: TodayData["starters"]["subjects"] }) {
  const [all, showAll] = useState(false);
  // An old report is not what they work on today. It waits behind the button.
  const current = doing.filter(({ items, focus }) => (focus ? !focus.old : items.some((i) => isCurrent(i.at)))).slice(0, OPEN);
  return (
    <Section id="today.doing" title="What people are working on" note={doing.some((d) => d.focus) ? undefined : "In their own words"}>
      {!current.length && !all && <p>No one has said it in the last two weeks.</p>}
      <ul className="learn">
        {(all ? doing : current).map(({ entity, items, focus }) => (
          <li key={entity}>
            <b><Link href={"/world/" + key(subjects[entity]?.kind.split("/").pop() ?? "person") + "/" + key(entity)}>{subjects[entity]?.name ?? sentence(entity)}</Link></b>
            {focus ? <Concluded k={focus} /> : <WorkingOn items={items} />}
          </li>
        ))}
      </ul>
      {doing.length > current.length && (
        <button type="button" className="btn btn-s show-all" aria-expanded={all} onClick={() => showAll(!all)}>
          {all ? "Show fewer" : doing.length > OPEN ? "Show all " + doing.length : "Show older reports · " + (doing.length - current.length)}
        </button>
      )}
    </Section>
  );
}

type Update = {token:string;entity:string;kind:string;name:string;reason:string;detail:string;at:string};
function Changes({updates,busy,mark}:{updates:Update[];busy:boolean;mark:(ids:string[])=>void}) {
  const [all,showAll] = useState(false);
  const line=(n:Update) => <div className="update-row" key={n.token}>
    <span className="update-reason" data-urgent={n.reason==="Outside the range"}>{n.reason}</span>
    <div>
      <Link href={"/world/"+key(n.kind)+"/"+key(n.entity)}>{n.name}</Link> <small> · {date(n.at)}</small>
      <p>{n.detail}</p>
    </div>
  </div>;
  return <section className="updates" aria-label="What changed">
    <header><h2>What changed</h2><button className="btn btn-s" disabled={busy} onClick={()=>mark(updates.slice(0, all ? updates.length : 3).map(n=>n.token))}>Mark reviewed</button></header>
    <div aria-live="polite">{updates.slice(0,3).map(line)}</div>
    {updates.length>3 && <details onToggle={e=>showAll(e.currentTarget.open)}><summary>{updates.length-3} more {updates.length===4 ? "update" : "updates"}</summary>{updates.slice(3).map(line)}</details>}
    <small>Last seven days · Review a source on the card. Marking as reviewed leaves the model unchanged.</small>
  </section>
}

export function LiveToday() {
  const { vs, data: v, busy, post, notice, refresh } = useRemote<TodayData>("/view/today");
  const [describe, open] = useState(() => new URLSearchParams(location.search).has("describe"));
  const [box, setBox] = useState(emptyBox);
  const [sample, trySample] = useState(false);
  const handoff = useRef<HTMLDetailsElement>(null);
  const board = v?.board;
  // The delivery schedule controls unsolicited suggestions. Keep a question
  // the user just asked visible while its simulation runs, even between batches.
  const described = new Set(v?.cards.filter((c) => c.trigger === "advisor/described").map((c) => c.id));
  const grouped = board?.grouped.filter((n) => n.kind !== "situation" || !described.has(n.of)) ?? [];
  const later = board?.later.filter((n) => n.kind === "situation" && n.eligible && !described.has(n.of)) ?? [];
  const missed = board?.missed ?? [];
  const held = v?.cards.filter((c) => c.verdict?.shown === "held_back") ?? [];
  const cards = v?.cards.filter((c) => !held.includes(c) && ![...later, ...missed, ...grouped].some((n) => n.of === c.id)) ?? [];
  const items = v ? v.items.you_owe.length + (v.items.waiting_sessions?.length ?? 0) + v.items.owed_to_you.length : 0;
  const capture = v && {
    box,
    set: setBox,
    known: v.people.map((id) => ({ id, name: v.starters.subjects[id].name || sentence(id), kind: v.starters.subjects[id].kind })),
    examples: v.starters.examples,
    // The first person saved ends the first run. The box stays open with the rest.
    onSave: () => open(true),
    onSaved: () => refresh(),
  };
  // An empty weekly review can already exist on first launch. Never cover a
  // decision, commitment or check-in that needs an answer.
  if (
    v && !v.people.length && !Object.keys(v.titles).length && !v.scored && !v.corrected.length &&
    !Object.values(v.items).some((list) => list.length) &&
    v.board.check_ins.every((c) => c.review && !c.question && !c.review.changes && !c.review.forecast.length && !c.review.happened.length)
  ) {
    return (
      <Frame vs={vs} title="Today">
        <Head title="Today" summary="Compare your options and practise a message before you decide." />
        <RecoveryPhrase />
        <Capture {...capture!} primary={!v.hasRecords} />
        <Section id="today.situations" title="Start with your sources" note="You choose what to share">
          <ol className="first-steps">
            <li><Pixel icon="mail" /><b>Connect your sources</b>Your agent checks what it can already read.<ConnectGmail /></li>
            <li><Pixel icon="map" /><b>Review what it found</b>Confirm the people, projects and links in your records.</li>
            <li><Pixel icon="compare" /><b>Compare choices</b>Pick a decision found there, try two ways to respond, then rehearse one. Nothing is sent.</li>
          </ol>
          <div className="actions">
            {v.hasRecords ? <Link className="btn btn-p" href="/world">Review in World</Link> :
              <Link className="btn" href="/sources">Add a source</Link>}
            {!v.hasRecords && <button className="btn" type="button" onClick={() => {
              trySample(true);
              if (handoff.current) handoff.current.open = true;
              handoff.current?.scrollIntoView({block:"nearest"});
            }}>Try a sample</button>}
            <Link href="/world?add=person">Add a person</Link>
          </div>
          <details className="agent-import" ref={handoff} onToggle={e=>{if(!e.currentTarget.open) trySample(false);}}>
            <summary>{sample ? "Try the demo with an agent" : "Start with an agent"}</summary>
            <p>{sample ? "Try Maya’s review request in a separate folder. Your own data stays untouched." : "Your agent says which sources are connected, asks which to set up and shows what it found before saving."}</p>
            <AgentRequest task={sample ? "demo" : "intake"} />
          </details>
        </Section>
        {v.hasRecords && <ForYou v={v} visible={[]} busy={busy} save={goal=>void post("/decision/priority",goal)} />}
        <Thinking />
        <details className="note">
          <summary>Settings for Today</summary>
          <SettingsLinks settings={v.settings} />
        </details>
      </Frame>
    );
  }
  // Whom something is open with. A new message alone gives you nothing to decide.
  const opened = new Set(v ? [...v.items.you_owe.map((i) => i.to.entity), ...v.items.owed_to_you.map((i) => i.owner.entity)] : []);
  // A recent change can identify one useful subject. Without that signal,
  // offer a comparison only if the choice of subject is unambiguous.
  const candidates = v && !v.cards.length && !describe
    ? v.people.filter(id => v.starters.questions?.[v.starters.subjects[id]?.kind])
    : [];
  const subject = v?.updates?.find(u => candidates.includes(u.entity) && (u.reason !== "New message" || opened.has(u.entity)))?.entity ??
    (candidates.length === 1 ? candidates[0] : undefined);
  const starter = subject && v?.starters.subjects[subject];
  const suggest = subject && starter && v?.starters.questions?.[starter.kind];
  const action = (
    <>
      <button
        className="btn"
        disabled={busy}
        onClick={async () => {
          const done = await post<{ handed?: string[] }>("/sync");
          if (done) await post("/recommend", { wait_ms: 0 });
          if (done?.handed) askToRead(done.handed);
        }}
      >
        Sync now
      </button>
      <button className={suggest ? "btn" : "btn btn-p"} onClick={() => open(!describe)} aria-expanded={describe}>
        Describe what happened
      </button>
    </>
  );
  // A decision's card and its held-back row name it the same way.
  const title = (s: Situation) => (s.quote === s.text ? <q>{s.text}</q> : s.text);
  const card = (s: Situation) => (
    <Card key={s.id} className="sit" as="article">
      <div className="sit-top">
        <h3>{title(s)}</h3>
        <span className="tag">Decide by {date(s.deadline)}</span>
      </div>
      <p className="sit-why" data-why="">
        {v?.starters.subjects[s.subject]?.name ?? sentence(s.subject)} · {s.trigger === "advisor/described" ? "Described by you" : "Surfaced by " + pretty(s.trigger)}
        {s.quote && s.quote !== s.text && <> · <q className="ev">{s.quote}</q></>}
        {s.citation && <> · <Citation source={s.citation} /></>}
        {s.signs?.map((f) => (
          <span key={f.future}> · An early sign of “{f.about}”</span>
        ))}
      </p>
      <div className="choices">
        {s.choices.map((c, i) => (
          <div key={c.choice} className={s.verdict?.choice === c.choice ? "choice rec" : "choice"}>
            <div className="choice-h">
              <Swatch series={series(i)} />
              {sentence(c.said ?? c.about)}
            </div>
            {rationale(c) && <p>{rationale(c)}</p>}
          </div>
        ))}
      </div>
      <p className="sit-why">
        {(s.verdict || !s.note) && <Pick verdict={s.verdict} choices={s.choices} />}
        {s.note && s.note !== s.verdict?.why && (s.verdict ? " · " : "") + simulationNote(s.note)}
      </p>
      {s.asked && <p>Which choice did your message carry out? Choose it in Compare.</p>}
      <div className="sit-foot">
        <button disabled={busy} className="btn btn-s" onClick={() => post("/situations/" + key(s.id) + "/dismiss")}>
          Dismiss
        </button>
        <Link href={"/world?focus=" + key(s.subject)}>Open map</Link>
        <Link className="btn btn-p" href={"/s/" + key(s.id)}>
          Compare choices
        </Link>
      </div>
    </Card>
  );
  const nudge = (n: Nudge) => (
    <p key={n.of}>
      {v?.titles[n.of] ? (
        <Link href={"/s/" + key(n.of)}>{v.titles[n.of]}</Link>
      ) : (
        (board?.check_ins.find((c) => c.id === n.of)?.text ?? pretty(n.kind))
      )}{" "}
      · {date(n.due)}
    </p>
  );
  return (
    <Screen
      vs={vs}
      title="Today"
      actions={v && action}
      notice={notice}
      summary={
        v && (
          <>
            {todayCounts(cards.length, held.length, items)}{" "}
            {v.pendingRecords > 0 ? (
              <span role="status">
                {v.pendingRecords} {v.pendingRecords === 1 ? "record" : "records"} waiting to be read.{" "}
                Model reads, if enabled, wait for the next scheduled run.{" "}
              </span>
            ) : v.handed?.length
              ? lastRead(v.handed)
              : v.sync && "Last sync " + v.sync + ". "}
            {(!v.sync || !v.people.length) && <Link href="/sources">Add a source</Link>}
          </>
        )
      }
    >
      <RecoveryPhrase />
      {capture && describe && (
        <Capture
          {...capture}
          primary
          focus
          onClose={() => {
            open(false);
            setBox(emptyBox);
          }}
        />
      )}
      {v && board && (
        <div className="cols">
          <div className="stack">
            {/* An open decision comes first, then a held-back one, each as a card (#271). */}
            {(cards.length + held.length > 0 || !describe) && (
              <Section id="today.situations" title="Decisions" bare empty={!cards.length && !held.length && !suggest ? "No decision is waiting today." : undefined}>
                {subject && starter && suggest && <NextDecision id={subject} name={starter.name ?? sentence(subject)}
                  comparison={starter.kind === "people/person" ? undefined : {question:suggest, moves:v.starters.examples[starter.kind]}} />}
                {[...cards, ...held].map(card)}
              </Section>
            )}
            <ForYou v={v} visible={[...cards, ...held]} busy={busy} save={goal=>void post("/decision/priority",goal)} />
            {!!v.doing?.length && <Doing doing={v.doing} subjects={v.starters.subjects} />}
            {!!v.updates?.length && <Changes updates={v.updates} busy={busy} mark={ids=>void post("/decision/seen",ids)} />}
            {grouped.length + later.length + held.length + missed.length > 0 && (
              <Section id="today.more" title="More decisions" note={board.daily_limit + " a day"}>
                <CountedList name="Due soon" count={grouped.length} note="Grouped for today">
                  {grouped.map(nudge)}
                </CountedList>
                <CountedList
                  name="Later"
                  count={later.length}
                  note={board.next_batch ? "Next batch " + date(board.next_batch) : "Waiting for delivery"}
                >
                  {later.map(nudge)}
                </CountedList>
                <CountedList name="Held back" count={held.length} note="Kept for up to 14 days">
                  {held.map((s) => (
                    <p key={s.id}>
                      <Link href={"/s/" + key(s.id)}>{title(s)}</Link> · {date(s.deadline)}
                    </p>
                  ))}
                </CountedList>
                <CountedList name="Missed" count={missed.length} note="Past the deadline">
                  {missed.map(nudge)}
                </CountedList>
              </Section>
            )}
            <Section id="today.actions" title="Action items" note="From your records">
              {v.unconfirmedPeople > 0 && (
                <p className="src" role="note">
                  {unconfirmedLine(v.unconfirmedPeople)} <Link href="/world">Review in World</Link>
                </p>
              )}
              {items > 0 ? (
                <div id="my-actions" className="ai2">
                  <div>
                    <h3 className="ai-h">You owe</h3>
                    <Items items={v.items.you_owe} subjects={v.starters.subjects} waiting={v.items.waiting_sessions} />
                  </div>
                  <div>
                    <h3 className="ai-h">Owed to you</h3>
                    <Items items={v.items.owed_to_you} subjects={v.starters.subjects} incoming />
                  </div>
                </div>
              ) : (
                <p className="src">Nothing open.</p>
              )}
              <CountedList name="Maybe" count={v.items.maybe.length} note="Dropped after 14 days">
                {v.items.maybe.map((i) => (
                  <form
                    key={i.id}
                    className="interview"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void post("/items/" + key(i.id) + "/confirm", { owner: new FormData(e.currentTarget).get("owner") || undefined });
                    }}
                  >
                    <q className="ev">{i.sentence}</q>
                    <span className="src">
                      {i.source} · confidence {i.confidence.toFixed(2)}
                    </span>
                    {i.unnamed_speaker && (
                      <label>
                        Name speaker
                        <input required name="owner" />
                      </label>
                    )}
                    <div className="actions">
                      <button className="btn btn-s" disabled={busy}>
                        Confirm
                      </button>
                      <button type="button" className="btn btn-s" disabled={busy} onClick={() => post("/items/" + key(i.id) + "/dismiss")}>
                        Dismiss
                      </button>
                    </div>
                  </form>
                ))}
              </CountedList>
            </Section>
          </div>
          <aside className="stack">
            <Section id="today.checkins" title="Coming up" note={comingNote(board.check_ins.filter(reviewed).length)}>
              {board.check_ins.map((c) => (
                <div key={c.id} className="ask">
                  <h3 className="ai-h">
                    {date(c.fires_at)} · {pretty(c.trigger ?? c.kind)}
                  </h3>
                  {/* A review's own headings say what it holds. */}
                  {!c.review && <p>{c.meeting ? before(c.meeting) : c.text}</p>}
                  <Waits on={v.raised?.[c.id]} who={c.subject && (v.starters.subjects[c.subject]?.name ?? sentence(c.subject))} />
                  {c.compared.map((f, i) => (
                    <p key={i}>
                      {f.text} · forecast {f.said} · {f.happened ?? "No result yet"}
                    </p>
                  ))}
                  {c.situation && <Link href={"/s/" + key(c.situation)}>Compare choices</Link>}
                  {c.review && <Review review={c.review} />}
                  {c.question && (
                    <>
                      <p>{sentence(c.question.text)}</p>
                      <div className="actions">
                        {c.question.answers.map((answer) => (
                          <button
                            className="btn btn-s"
                            key={answer}
                            disabled={busy}
                            onClick={() => post(c.review ? "/decision/review/" + key(c.id) : "/checkins/" + key(c.id) + "/answer", { answer })}
                          >
                            {answer}
                          </button>
                        ))}
                      </div>
                      <p className="src">Answer by {date(c.question.voids_at)}.</p>
                    </>
                  )}
                </div>
              ))}
              <ComingUp coming={v.coming} checks={board.check_ins} subjects={v.starters.subjects} />
            </Section>
            <StatusNote />
            <details className="panel fold" data-panel="today.model" aria-labelledby="today-model-title">
              <summary className="panel-h">
                <h2 id="today-model-title">How the model is doing</h2>
              </summary>
              <div className="panel-b">
                <h3 className="ai-h">Model health · 30 days</h3>
                <ModelHealth v={v} busy={busy} on={(trigger) => post("/triggers/" + key(trigger) + "/on")} />
                <h3 className="ai-h">Corrected this week</h3>
                {v.corrected.length ? (
                  <ul className="learn">
                    {v.corrected.map((c, i) => (
                      <li key={i}><Rich value={c} /></li>
                    ))}
                  </ul>
                ) : (
                  <p className="src">Nothing was corrected this week.</p>
                )}
              </div>
            </details>
          </aside>
        </div>
      )}
    </Screen>
  );
}
