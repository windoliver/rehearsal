import { StoryButton } from "../../stage/Stage";
import { comparisonStory } from "../../stage/story";
import { Fragment, useCallback, useRef, useState, type ReactNode } from "react";
import { Link } from "../../app/Link";
import { navigate } from "../../app/router";
import { date, day } from "../../time";
import { Fold } from "../../parts/Fold";
import { SourceHint } from "../../parts/SourceHint";
import { Reasoning } from "../../parts/Reasoning";
import { IntervalBar } from "../../parts/IntervalBar";
import { Swatch } from "../../parts/Lists";
import { Table } from "../../parts/Table";
import {
  type Base,
  type Choice,
  type Verdict,
  key,
  pretty,
  percent,
  amount,
  range,
  series,
  sentence,
  said,
  rationale,
  leadWord,
  simulationNote,
  pathSummary,
  repliesChecked,
  gapWords,
  practise,
  Pick,
  worded,
  Screen,
  Section,
  request,
  useRemote,
} from "./shared";
import type { ViewState } from "../../data/source";
import { countedIn, startsFrom, type Counted } from "../../view/estimate";
import { MoneyPaths, type Money } from "./Money";
import { Futures } from "./Futures";
import { Rounds } from "./Rounds";
import { MissingList, firstToFetch, type Missing } from "./Missing";
import { AwayNote, butAway, type Away } from "./Facts";
import { Citation, type Source } from "./Citation";
import type { Insight, Meets, WorksOn } from "../../view/entity";
import { Knows } from "../Knows";
import { Advice, Closest, GUIDE_NOTE, GuideCitation, inShort, type Conflict, type Point } from "./Guidance";
import { RunMatrix } from "./StoryScene";

const GUIDANCE_LIMIT = 3;
/** The date on this machine, `days` from today, as a date field reads it. */
const dayIn = (days: number, at = new Date()) => {
  at.setDate(at.getDate() + days);
  return [at.getFullYear(), at.getMonth() + 1, at.getDate()].map((n) => String(n).padStart(2, "0")).join("-");
};

/** The completed runs that missed the goal, and up to three steps that set them apart. */
type Missed = { runs: number; of: number; reasons: { step: string; happened: boolean; runs: number }[]; untold: number };
/** One ask put to several people: who they are, and what each is after or works on. */
type Compared = { entity: string; name: string; doing: WorksOn[]; focus?: Insight }[];
/** What this page is for, in one line under the question. */
export function purpose(v: Pick<Comparison, "person" | "compared" | "answers" | "open" | "taken">) {
  if (v.taken) return "What you decided, and what it was compared with.";
  if (!v.open) return "This is closed. Here is what was compared.";
  const what = v.compared ? "whom to ask" : v.person ? (v.answers ? "how to answer " : "what to do about ") + v.person : "what to do";
  return `Choose ${what}. Your choice is only written down. Nothing is sent.`;
}
/** What the runs found, in one sentence: how often each choice gets a reply in time. */
export function found(choices: { name: string; share: number }[]) {
  const same = new Map<number, string[]>();
  for (const c of choices) {
    const n = Math.round(c.share * 100);
    same.set(n, [...(same.get(n) ?? []), `“${c.name}”`]);
  }
  const times = (n: number) => (n === 0 ? "no reply in time" : `a reply in time about ${n} times in 100`);
  if (choices.length > 1 && same.size === 1) return `The runs see no difference. Each choice gets ${times([...same.keys()][0])}.`;
  return [...same].sort(([a], [b]) => b - a).map(([n, all]) =>
    `${new Intl.ListFormat("en").format(all)} ${all.length > 1 ? "each get" : "gets"} ${times(n)}.`).join(" ");
}
/** What one of them works on, in short. Work their report gives to others is only reported. */
function worksOn(doing: WorksOn[], focus?: Insight) {
  if (focus) return focus.says;
  const own = doing.filter((d) => !d.owner);
  const said = (items: WorksOn[]) => items.slice(0, 2).map((d) => d.what).join("; ");
  return own.length ? "working on " + said(own) : doing.length ? "reports on " + said(doing) : "not known what they work on";
}
/** Why a comparison is on the screen. */
export type Raised = { by: "you" | "record"; at: string; quote?: string | null };

/** The message a decision answers, in their words. */
type Answered = { text: string; source: Source };

/** Whether nothing that was tried moves the lead, so that there is nothing to look for. */
export const nothingMoves = (tried?: { effect: string }[]) => !!tried?.length && tried.every((e) => e.effect === "holds");

/** What is compared and why, before any number. It names what the numbers do not say. */
export function Why({ raised, compared, name, answers, person, subject, meets, knows, dismiss }: {
  raised?: Raised; compared?: Compared; name?: string; dismiss?: ReactNode;
  /** The person it is about, the message of theirs it answers and when you meet. */
  person?: string; subject?: string; answers?: Answered | null; meets?: Meets;
  /** What to keep in mind of them. */
  knows?: Insight[];
}) {
  if (!raised) return null;
  const card = subject && <Link href={"/world/person/" + key(subject)}>Open {person}’s card</Link>;
  // With something to know of them, a message that is not there says nothing more.
  const known = !answers && !!knows?.length;
  const names = compared && new Intl.ListFormat("en").format(compared.map((c) => c.name));
  return (
    <section className="compare-why" aria-label="Why you see this">
      {person && !compared && (!known || meets) && (
        <div className="answering">
          {!known && <h2>{answers ? "What you are answering" : "What this is about"}</h2>}
          {answers ? (
            <>
              <blockquote>{answers.text}</blockquote>
              <p className="src"><Citation source={answers.source} /></p>
            </>
          ) : !known && (
            <p>No message from {person} in your records matches this decision. {card}</p>
          )}
          {meets && <p>You meet {person} on {date(meets.at)}: {meets.title}{butAway(meets, person + " is")}.</p>}
        </div>
      )}
      {person && !compared && knows && <Knows title={"What to know about " + person} items={knows} heading="h2" />}
      {person && !compared && known && <p>{card}</p>}
      <p>
        <b>Why you see this</b> ·{" "}
        {raised.by === "you" ? "You or your agent asked it on " + day(raised.at) + "."
          : (name ? "A record about " + name : "A record") + " raised it on " + day(raised.at) + "."}
        {raised.quote && !answers && <> <q className="ev">{raised.quote}</q></>}
      </p>
      {compared && (
        <>
          <p>
            {names} are together because the same ask could go to {compared.length === 2 ? "either" : "any"} of them. This compares only who is
            likely to reply in time. It does not say who knows the answer.
          </p>
          <ul>
            {compared.map((c) => (
              <li key={c.entity}>
                <b>{c.name}</b> · {worksOn(c.doing, c.focus)}
              </li>
            ))}
          </ul>
        </>
      )}
      {dismiss}
    </section>
  );
}

export type Paths = { groups: { steps: string[]; runs: number; share: number; lead: number }[]; why?: string; missed?: Missed };
type Shares = Record<string, number>;
type Question = {
  template: string;
  shares: Shares;
  not_yet: number;
  void: number;
  spread?: { unit: string; low: number; median: number; high: number };
  /** One stated chance alone decides it: worked out, not counted over runs. */
  stated?: boolean;
};
type Anchor = { shares: Shares; scored: number };
type Result = {
  choice: string;
  /** The question it is ranked on, and your record for it, when not the lead's: a team beside a person. */
  question?: string;
  anchor?: Anchor;
  /** `stated`: worked out from your starting estimate, or from their own answers to you once
   * there are enough (`counted`), not a share of runs (issue 267). */
  lead: { raw?: number; share: number; low: number; high: number; stated?: { follows: number; inside: number; counted?: Counted } };
  questions: Question[];
  failed: number;
  asked: number;
  done: number;
  seeds_done: number[];
  paths: Paths;
};
export type Comparison = Base & {
  id: string;
  job?: string;
  subject: string;
  canRehearse: boolean;
  /** The choices for a person: a team cannot be rehearsed with. */
  rehearsable?: string[];
  subjectName?: string;
  raised?: Raised;
  /** The person it is about, the message of theirs it answers and when you meet next. */
  person?: string;
  answers?: Answered | null;
  meets?: Meets;
  knows?: Insight[];
  compared?: Compared;
  participants?: Record<string, string>;
  text: string;
  open: boolean;
  taken?: {
    choice?: string | null;
    by: "you" | "message" | "deadline";
    /** How many forecasts it recorded, when the app checks back, and until when it can be undone. */
    forecasts?: number;
    checksBack?: string | null;
    undoUntil?: string | null;
    /** What would make you stop or change course, and the day Rehearsal asks (issue 255). */
    stop?: { line: string; on: string } | null;
  } | null;
  choices: Choice[];
  verdict?: Verdict;
  withheld?: string;
  /** It is withheld because the simulation cannot choose between your options. */
  cannotChoose?: boolean;
  note?: string;
  /** Options your words named that are not among the choices, each with why (issue 266). */
  unplayed?: { said: string; why: string; same_as?: string }[];
  /** What you wrote you want to predict: the question that answers it, or why none can. */
  predict?: { text: string; answered_by?: string; nearest?: string; why?: string } | null;
  /** The guidance you accepted that applies, less the side of a conflict not followed. */
  methods: Point[];
  /** How many other points you accepted apply. */
  moreMethods?: number;
  /** Whom a choice asks, and the days they write that they are away. */
  away?: (Away & { name: string })[];
  /** Where two points, or a point and what is known about a person, disagree (issue 337). */
  conflicts?: Conflict[];
  progress?: {
    state: string;
    partial: boolean;
    budget?: string;
    runs: { asked: number; done: number; failed: number; stopped_early: boolean };
  };
  record?: { scored: number; compared: number; beats_baselines: boolean };
  weakest?: { name: string; why: string; replies: number };
  gaps?: { lead: string; other: string; gap: number; untested: boolean; why?: string }[];
  basis?: { classes: string[]; measure?: string | null; sharedReply?: boolean; timing?: { delay: number; unit: string; chance: number | null } | null };
  sensitivity?: string;
  /** What the decision is missing (issue 299), once the runs are done. */
  missing?: Missing | null;
  questionText?: Record<string, string>;
  goals?: { question: string; outcome: string }[];
  /** Issue 257: your guess is asked before any share is sent. */
  guess?: { question: string; outcome: string; text?: string | null };
  /** Your guess, saved before the shares were shown. */
  guessed?: { answer: string; words: string; chance: number };
  shown?: {
    choices: Result[];
    lead: { question: string; outcome: string };
    order?: { leader: string; runner_up: string; pairs: number; estimate: number; low: number; high: number; identical: boolean; rates?: boolean };
    anchor?: Anchor;
    unread: string[];
  };
};
const REPLIES = ["people/replies_within-v1", "people/team_replies_within-v1"];
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
function shares(s: Shares) {
  return Object.entries(s)
    .map(([k, v]) => pretty(k) + " " + percent(v) + "%")
    .join(" · ");
}
function answers(q: Question, except?: string) {
  const others = Object.entries(q.shares).filter(([name]) => name !== except);
  return [
    // Beside the share of a yes, the share of the no says nothing new.
    ...(except && others.length === 1 ? [] : others)
      .map(([name, value]) => sentence(pretty(name)) + " " + percent(value) + "%"),
    q.not_yet > 0 && "Pending " + percent(q.not_yet) + "%",
    q.void > 0 && "Void " + percent(q.void) + "%",
  ]
    .filter(Boolean)
    .join(" · ");
}

/** Options of yours that are one step for the simulation, in your words. */
const sameAs = (v: Pick<Comparison, "unplayed">, id: string) =>
  v.unplayed?.filter((u) => u.same_as === id).map((u) => u.said) ?? [];

export function Outcomes({ v }: { v: Comparison }) {
  const [expanded, show] = useState(false);
  const shown = v.shown!;
  const name = (id: string) => {
    const c = v.choices.find((c) => c.choice === id);
    return [c?.said ?? c?.about ?? pretty(id), ...sameAs(v, id)].map(sentence).join(" or ");
  };
  const question = (id: string) => sentence(v.questionText?.[id] ?? pretty(id));
  // Your own question first, when a rule answers it.
  const yours = v.predict?.answered_by === shown.lead.question ? v.predict.text : undefined;
  // The first row has each choice's own ranked question. The rest are listed below it.
  const ranked = (c: Result) => c.question ?? shown.lead.question;
  const other = [
    ...new Set(shown.choices.flatMap((c) => c.questions.map((q) => q.template).filter((id) => id !== ranked(c)))),
  ];
  const sharedReply =
    v.basis?.sharedReply && shown.lead.question === "people/replies_within-v1" &&
    ["people/person_send_now", "people/person_ask_them"].every(id => shown.choices.some(c => c.choice === id));
  const failures = shown.choices.some((c) => c.failed);
  const pending = v.progress?.state === "done" ? "No successful runs" : "Waiting";
  // One stated chance alone decides a figure: it is worked out from your starting estimate,
  // or from their own answers to you, the same for any seed. Label each cell only when the row mixes the two kinds.
  const played = shown.choices.filter((c) => c.done);
  const stated = played.length > 0 && played.every((c) => c.lead.stated);
  const mixed = !stated && played.some((c) => c.lead.stated);
  const reply = REPLIES.includes(shown.lead.question);
  const basis = shown.anchor?.scored
    ? " · adjusted for past outcomes"
    : stated
      ? " · " + startsFrom(countedIn(shown.choices))
      : mixed
        ? ""
        : " · share of runs";
  const from = (c: Result) => {
    const s = c.lead.stated;
    if (!s) return mixed && !shown.anchor?.scored ? <small>Share of runs</small> : null;
    const before = shown.anchor?.scored && c.lead.raw != null ? " before adjustment · " + percent(c.lead.raw) + "%" : "";
    const late = s.follows > 0 && percent(1 - s.inside) > 0
      ? (reply
          ? percent(s.follows) + "% reply chance · " + percent(1 - s.inside) + "% of replies come too late"
          : percent(s.follows) + "% starting chance · " + percent(1 - s.inside) + "% come too late")
      : "";
    return (
      <>
        {(mixed || before) && <small>{sentence(startsFrom(s.counted))}{before}</small>}
        {late && <small>{late}</small>}
      </>
    );
  };
  const label = (c: Result, i: number) => (
    <span className="oh">
      <Swatch series={series(i)} />
      {name(c.choice)}
    </span>
  );
  // The same cells stack under their outcome on narrow screens. Keep the
  // choice beside each figure there so the reader never has to pan back.
  const row = (id: string, title: string, note: string, cell: (c: Result, i: number) => React.ReactNode) => (
    <tr key={id}>
      <td>
        <b>{title}</b>
        <small>{note}</small>
      </td>
      {shown.choices.map((c, i) => (
        <td key={c.choice}>
          <div className="mobile-label" aria-hidden="true">
            {label(c, i)}
          </div>
          {cell(c, i)}
        </td>
      ))}
    </tr>
  );
  return (
    <Table
      className={expanded ? "cmp expanded" : "cmp"}
      label="Outcomes by choice"
      head={["Outcome", ...shown.choices.map((c, i) => ({ label: label(c, i) }))]}
    >
      {row(
        "lead",
        yours ?? question(shown.lead.question),
        (yours ? "Answered as “" + question(shown.lead.question) + "” · " : "") +
          sentence(shown.lead.outcome) + basis +
          (sharedReply ? ". Sending now and asking first use the same reply model. It gives both the same chance of a reply." : ""),
        (c, i) =>
          c.done ? (
            <>
              {c.question && <small>{question(c.question)}</small>}
              <div className="cell">
                <IntervalBar
                  series={series(i)}
                  label={name(c.choice)}
                  estimate={percent(c.lead.share)}
                  lo={percent(c.lead.low)}
                  hi={percent(c.lead.high)}
                />
                <b>{percent(c.lead.share)}%</b>
              </div>
              {!c.lead.stated && shown.anchor?.scored && c.lead.raw != null ? <small>Before adjustment · {percent(c.lead.raw)}%</small> : null}
              {from(c)}
              <small>
                80% interval{c.lead.stated ? " for a share of " + c.done + " runs" : ""} ·{" "}
                <span className="whole">{percent(c.lead.low)}–{percent(c.lead.high)}%</span>
              </small>
              {c.questions
                .filter((q) => q.template === ranked(c))
                .map((q) => answers(q, shown.lead.outcome))
                .map((others) => others && <small key={others}>{others}</small>)}
            </>
          ) : pending,
      )}
      {(other.length > 0 || failures) && (
        <tr className="outcome-toggle">
          <td colSpan={shown.choices.length + 1}>
            <button className="btn" aria-expanded={expanded} onClick={() => show(!expanded)}>
              {expanded ? "Hide" : "Show"} other outcomes
            </button>
          </td>
        </tr>
      )}
      {other.map((id) => {
        const timing = shown.choices.some((c) => c.questions.some((q) => q.template === id && q.spread));
        const asked = shown.choices.flatMap((c) => c.questions.filter((q) => q.template === id));
        const counted = countedIn(shown.choices);
        const stated = asked.every((q) => q.stated) && sentence(startsFrom(timing && !counted?.timed ? null : counted));
        const median = id === "people/reply_after-v1" ? "Median among replies" : "Median across answered runs";
        const note = timing ? [median, stated].filter(Boolean).join(" · ") : stated || "Share of runs";
        return row(id, question(id), note, (c) => {
          const q = c.questions.find((q) => q.template === id);
          if (!q) return "Not forecast";
          if (!c.done) return pending;
          if (!q.spread) return answers(q);
          return (
            <>
              <b>{amount(q.spread.median, q.spread.unit)}</b>
              <small>80% interval · {range(q.spread.low, q.spread.high, q.spread.unit)}</small>
            </>
          );
        });
      })}
      {failures &&
        row("failures", "Failed runs", "After one retry", (c) => (
          <>
            {c.failed} of {c.asked} · {percent(c.failed / (c.asked || 1))}%
          </>
        ))}
    </Table>
  );
}

const GUESSES = [
  ["very_unlikely", "Very unlikely"],
  ["unlikely", "Unlikely"],
  ["even", "About even"],
  ["likely", "Likely"],
  ["very_likely", "Very likely"],
] as const;

/** Issue 257: one question before the shares, so your own estimate is not anchored on them. */
function GuessFirst({ v, busy, answer }: { v: Comparison; busy: boolean; answer: (a: string) => void }) {
  const g = v.guess!;
  const question = sentence(g.text || v.questionText?.[g.question] || pretty(g.question));
  return (
    <div className="panel-b guess-first" role="group" aria-labelledby="guess-first-q">
      <p id="guess-first-q">
        <b>Before you see the runs: how likely do you think this is, with the choice you mean to take?</b>
        <br />
        {question} · {sentence(pretty(g.outcome))}
      </p>
      <div className="actions">
        {GUESSES.map(([id, words]) => (
          <button key={id} type="button" className="btn" disabled={busy} onClick={() => answer(id)}>
            {words}
          </button>
        ))}
        <button type="button" className="btn btn-s" disabled={busy} onClick={() => answer("skip")}>
          Skip
        </button>
      </div>
      <small>
        Your answer is saved before the shares appear and cannot be changed. Ledger scores it beside the simulation when the
        question settles. It never changes the simulation.
      </small>
    </div>
  );
}

const runCount = (n: number) => n + (n === 1 ? " run" : " runs");

/**
 * What the squares under "Why the runs split" are. A figure above worked out from your
 * starting estimate, or their answers, is not their count, so the note says why the two
 * differ (issue 275).
 */
export function squaresNote(choices: { lead: Result["lead"] }[]): string {
  const squares = "One square per completed simulation. Blue marks the outcome before adjustment.";
  return choices.some((c) => c.lead.stated)
    ? squares +
        (countedIn(choices)
          ? " A figure above worked out from how they wrote back is what these runs draw from, so their count differs from it by chance."
          : " Where a figure above is your starting estimate, these runs draw from it, so their count differs from it by chance.")
    : squares;
}

/** What the runs that missed the goal had in common. Information only: the ranking never reads it. */
function WhenItMissed({ m, miss, names }: { m: Missed; miss: string; names?: Record<string, string> }) {
  const listed = m.reasons.reduce((sum, r) => sum + r.runs, 0);
  const rest = m.runs - m.untold - listed;
  return (
    <div className="missed">
      <small>When it missed · in the simulation</small>
      {m.reasons.length === 0 ? (
        <p>
          {m.runs === m.of
            ? `${miss} in all ${m.of} runs. No run met the goal, so the runs cannot say why.`
            : `${miss} in ${m.runs} of ${m.of} runs. This model has no input that says why.`}
        </p>
      ) : (
        <>
          <p>{miss} in {m.runs} of {m.of} runs. Those runs had:</p>
          <ul>
            {m.reasons.map((r) => (
              <li key={r.step + r.happened}>
                {pathSummary(r.step, names)}{!r.happened && " does not happen"} · {runCount(r.runs)}
              </li>
            ))}
            {rest > 0 && <li>Other steps · {runCount(rest)}</li>}
            {m.untold > 0 && <li>Nothing in the run says why · {runCount(m.untold)}</li>}
          </ul>
        </>
      )}
    </div>
  );
}

function GoalPicker({ v, busy, run }: { v: Comparison; busy: boolean; run: (key: string) => void }) {
  const [picked, choose] = useState("");
  if (!v.shown || !v.open || v.progress?.state !== "done" || !v.goals || v.goals.length < 2) return null;
  const { question, outcome } = v.shown.lead;
  const current = question + "/" + outcome;
  return (
    <details className="comparison-guide">
      <summary>Change goal</summary>
      <form
        className="interview"
        onSubmit={(e) => {
          e.preventDefault();
          if (picked && picked !== current) run(picked);
        }}
      >
        <label>
          Desired outcome
          <select value={picked || current} onChange={(e) => choose(e.target.value)}>
            {v.goals.map((g) => (
              <option key={g.question + "/" + g.outcome} value={g.question + "/" + g.outcome}>
                {sentence(v.questionText?.[g.question] ?? pretty(g.question))} · {sentence(pretty(g.outcome))}
              </option>
            ))}
          </select>
        </label>
        <small>
          Run the same choices again, ranked by this outcome. The new comparison replaces the one shown here. Nothing is sent.
        </small>
        <button className="btn" disabled={busy || !picked || picked === current}>
          Run with this goal
        </button>
      </form>
    </details>
  );
}

function ComparisonBasis({ v, played, touching, toggle, settled }: {
  v: Comparison;
  /** Whether it has runs to explain. */
  played: boolean;
  touching?: Touching;
  toggle: (open: boolean) => void;
  settled: () => void;
}) {
  const shown = v.shown;
  const conflicts = v.conflicts && (
    <Advice guidance={{ points: [], conflicts: v.conflicts, note: "" }} title="What disagrees" situation={v.id} done={settled} />
  );
  if (!played || !shown || v.withheld) {
    return conflicts ? (
      <section className="card explain-comparison" aria-label="Behind this comparison">
        <h2>Behind this comparison</h2>
        {conflicts}
      </section>
    ) : null;
  }
  const timing = v.basis?.timing;
  const classes = v.basis?.classes ?? [];
  const goal = sentence(v.questionText?.[shown.lead.question] || pretty(shown.lead.question));
  const reply = REPLIES.includes(shown.lead.question) || (v.canRehearse && shown.lead.question.startsWith("people/repl"));
  const assumed = classes.includes("assumed");
  const unit = timing && (timing.delay === 1 ? timing.unit.replace(/s$/, "") : timing.unit);
  const counted = countedIn(shown.choices);
  const assumption = timing && counted
    ? `They wrote back in time after ${counted.replies} of the ${counted.asks} messages you sent only to them` +
      (counted.timed ? ", half of those within " : ". How long a reply takes is still your starting estimate, ") +
      amount(timing.delay, timing.unit) + ". The next one may differ."
    : timing
    ? (timing.chance != null ? percent(timing.chance) + "% is the starting " + (reply ? "reply " : "") + "chance. " : "") +
      v.basis?.measure +
      " · " +
      number.format(timing.delay) +
      " " +
      unit +
      ". Times vary across runs."
    : assumed
      ? "This comparison uses a stated estimate. Check its range before relying on it."
      : classes.includes("fitted")
        ? "Past patterns may carry over to this decision."
        : classes.includes("rule")
          ? "The inputs and rules are assumed to hold for the period shown."
          : "Each option is tested under the conditions saved with this comparison.";
  const scored = shown.anchor?.scored ?? 0;
  const check = reply
    ? "Anything they write back counts as a reply, even when it leaves your question open. Is a reply the outcome you want?"
    : timing
      ? `Would a higher estimate for “${v.basis?.measure}” change your choice?`
      : "Which missing input could change the result?";
  // The need comes from the first open entry of what the decision is missing.
  const first = firstToFetch(v.missing);
  const next = !v.open
    ? "Compare the recorded forecast with the outcome in Ledger."
    : v.progress?.state !== "done"
      ? "Wait for the comparison to finish before deciding."
      : first
        ? <SourceHint need={first.settle} />
        : reply
          ? "Check the latest exchange and deadline in Open map."
          : "Check the assumptions in Open map before recording your choice.";
  return (
    <section className="card explain-comparison" aria-label="Behind this comparison">
      <h2>Behind this comparison</h2>
      <Reasoning
        known={
          <>
            Goal · {goal} · {sentence(pretty(shown.lead.outcome))}
          </>
        }
        source={
          scored
            ? scored + " past outcomes for this question help adjust each estimate."
            : counted
              ? "Counted from your messages with them. No forecast for this question has been scored yet."
              : "No scored history for this question. These results come from simulations alone."
        }
        assumption={assumption}
        why={
          counted
            ? "Their own past answers say more than a general estimate. The chance leans a little towards even odds while the count is small."
            : assumed
            ? "Starting estimates let you compare options before you have a reliable track record."
            : classes.includes("fitted")
              ? "A model learned from examples. Check how well they match today."
              : "Replaying each choice lets you see where outcomes differ."
        }
        check={check}
        next={next}
      />
      {conflicts}
      <WhoElse touching={touching} toggle={toggle} />
    </section>
  );
}

type Named = { id: string; name: string; kind: string };
/** The confirmed links of a decision's subject, the first five, and whether the run reads each. */
type Touches = { matched: number; links: { from: Named; to: Named; label: string; played: boolean }[] };

type Touching = { id: string; view: ViewState<Touches> };

/** Closed, it asks the server for nothing. Compare keeps what it read once opened. */
function WhoElse({ touching, toggle }: { touching?: Touching; toggle: (open: boolean) => void }) {
  return (
    <details className="comparison-guide" open={!!touching} onToggle={(e) => toggle(e.currentTarget.open)}>
      <summary>Who else this touches</summary>
      {touching && <Touched vs={touching.view} />}
    </details>
  );
}

function Touched({ vs }: { vs: ViewState<Touches> }) {
  if (vs.status === "loading") return <p>Reading the map…</p>;
  if (vs.status === "failed") return <p>{vs.error}</p>;
  const { links, matched } = vs.view;
  return (
    <>
      <p>
        Confirmed links one step from this subject. A link changes these results only when the run plays it. This list
        changes no share, range or ranking.
      </p>
      {links.length ? (
        <ul>
          {links.map((l, n) => (
            <li key={n}>
              {l.from.name} → {l.to.name} · {l.label} · {l.played ? "played in this comparison" : "not modelled"}
            </li>
          ))}
        </ul>
      ) : (
        <p>No confirmed links yet. Add one in Open map.</p>
      )}
      {matched > links.length && <p>{matched - links.length} more in Open map.</p>}
    </>
  );
}

export function LiveCompare({ id }: { id: string }) {
  const { vs, data: v, busy, post, notice, refresh } = useRemote<Comparison>("/view/compare/" + key(id), true);
  // A polling refresh can briefly unmount the form. Keep explicit selections
  // scoped to this situation and choice, and submit only still-applicable IDs.
  const [guidance, remember] = useState<{ for: string; ids: string[]; all?: boolean }>();
  const [exploring, explore] = useState<{ id: string; choice: string }>();
  // The optional stop line (issue 255), kept here so a refresh does not lose what you typed.
  const [stopLine, writeStop] = useState<{ for: string; line: string; on: string }>();
  // What you just did here. Focus moves once to what the screen says about it, not
  // again when a refresh draws it anew.
  const [did, mark] = useState<{ id: string; what: "took" | "undid" }>();
  const done = did?.id === id ? did.what : undefined;
  const focused = useRef<object>(undefined);
  const focus = useCallback(
    (el: HTMLElement | null) => {
      if (el && did && focused.current !== did) {
        focused.current = did;
        el.focus();
      }
    },
    [did],
  );
  // Who else this touches, read when opened and kept here for the same reason.
  const [touching, touch] = useState<Touching>();
  const toggleTouches = (open: boolean) => {
    if (!open) return touch(undefined);
    if (touching?.id === id) return;
    const read = (view: ViewState<Touches>) => touch((t) => (t?.id === id ? { id, view } : t));
    touch({ id, view: { status: "loading" } });
    request<Touches>("/view/compare/" + key(id) + "/touches", {}).then(
      (view) => read({ status: "ready", view }),
      (e: Error) => read({ status: "failed", error: e.message }),
    );
  };
  const selected =
    exploring?.id === id && v?.choices.some((c) => c.choice === exploring.choice) ? exploring.choice
      : v?.taken?.choice ?? v?.choices[0]?.choice;
  const shown = v?.shown,
    p = v?.progress;
  // Your record for each question the choices are ranked on.
  const records: [string, Anchor | undefined][] = shown ? [[shown.lead.question, shown.anchor]] : [];
  for (const { question, anchor } of shown?.choices ?? [])
    if (question && !records.some(([id]) => id === question)) records.push([question, anchor]);
  const played = v?.choices.filter((c) => c.opens.length > 0 && !c.candidate?.held_back) ?? [];
  // Held back, no pick, or nothing shown: taking a choice hard to undo says so once.
  const unbacked = !v?.guess && v?.verdict?.shown !== "recommended";
  const stop = stopLine?.for === id ? stopLine : { for: id, line: "", on: dayIn(7) };
  const failed = p?.state === "done" && p.runs.failed > 0 && !shown?.choices.some(c => c.done > 0);
  const pair = !failed && !p?.partial && p?.state === "done" ? shown?.order : undefined;
  const name = (id: string) => {
    const c = v?.choices.find((c) => c.choice === id);
    return c?.said ?? c?.about ?? pretty(id);
  };
  const also = (id: string) => (v ? sameAs(v, id) : []);
  // Said first when no rule can answer what you want to predict.
  const unanswered = v?.predict?.why;
  const nothingRan = v && (failed
    ? v.withheld ?? "No runs succeeded. Check the subject and its model in Open map, then start a new comparison."
    : v.job ? undefined : simulationNote(v.note || "There are no simulation results for these choices."));
  const explain = (text?: string) => text && worded(text, name, v?.basis?.measure);
  const asks = (question: string) => sentence(v?.questionText?.[question] ?? pretty(question));
  const sensitivity = explain(v?.sensitivity);
  const settled = nothingMoves(v?.missing?.entries);
  const Ranking = settled ? Fold : Section;
  const gapLeader = v?.gaps?.[0]?.lead;
  // What the numbers are about, before any of them.
  const estimates = v?.person && shown && !v.withheld && !v.compared && REPLIES.includes(shown.lead.question)
    ? [
        p?.state === "done" && shown.choices.every((c) => c.done) && found(shown.choices.map((c) => ({ name: sentence(name(c.choice)), share: c.lead.share }))),
        `The runs only estimate whether ${v.person} replies in time. They do not judge which answer is better for you or what to write.`,
      ].filter(Boolean).join(" ")
    : undefined;
  // A situation about an account is drawn in the money view, in place of the outcomes.
  const money = useRemote<Money>("/view/compare/" + key(id) + "/money");
  const paths = money.data?.decision === "paths" ? money.data : undefined;
  const outcomes = !paths && money.vs.status !== "loading";
  const story = v && outcomes ? comparisonStory(v,selected) : null;
  return (
    <Screen
      title={v?.text || "Compare choices"}
      summary={v && purpose(v)}
      vs={vs}
      notice={notice}
      actions={
        <>
          {story && <StoryButton story={story} />}
          {v && <Link href={"/world?focus=" + key(v.subject)}>Open map</Link>}
        </>
      }
    >
      {v && (
        <div className="stack" data-job={p?.state}>
          {p && p.state !== "done" && p.runs.asked > 0 && (
            <div
              className="run-meter"
              role="progressbar"
              aria-label="Runs done"
              aria-valuemin={0}
              aria-valuemax={p.runs.asked}
              aria-valuenow={p.runs.done}
            >
              <i style={{ width: Math.min(100, (100 * p.runs.done) / p.runs.asked) + "%" }} />
            </div>
          )}
          <Why raised={v.raised} compared={v.compared} name={v.subjectName}
            person={v.person} subject={v.subject} answers={v.answers} meets={v.meets} knows={v.knows}
            dismiss={v.open && !v.taken && (
              <button type="button" className="btn btn-s" disabled={busy}
                onClick={async () => { if (await post("/situations/" + key(id) + "/dismiss")) navigate("/today"); }}>
                Not worth deciding
              </button>
            )} />
          {paths && !v.guess && <MoneyPaths m={paths} />}
          {(outcomes || v.guess) && (
            <Section
              id="compare.outcomes"
              title={v.guess ? "Your guess first" : v.cannotChoose ? "No number for these options" : v.job ? "Outcomes across runs" : "No simulation"}
              empty={nothingRan && [unanswered, nothingRan].filter(Boolean).join(" ")}
              note={
                p && !(v.cannotChoose && p.state === "done") && (
                  <span role="status">
                    {p.partial && p.state !== "done" ? "Partial · " : ""}
                    {sentence(pretty(p.state))} · {number.format(p.runs.done)}
                    {p.state !== "done" && " of " + number.format(p.runs.asked)} runs{p.state === "done" && " total"}{p.runs.failed > 0 && " · " + p.runs.failed + " failed"}
                    {pair
                      ? pair.identical
                        ? " · Same score in all " + pair.pairs + " paired runs"
                        : " · " + leadWord(pair) + " after " + pair.pairs + " paired runs"
                      : p.runs.stopped_early && !v.withheld && " · precision target reached"}
                  </span>
                )
              }
              flush
            >
              {v.cannotChoose && <p className="caveat">{v.withheld}</p>}
              {unanswered && <p className="caveat">{unanswered}</p>}
              {v.away?.map((a) => (
                <div className="caveat" key={a.name + a.from}>
                  <AwayNote away={a} name={a.name} estimates={!v.cannotChoose} />
                </div>
              ))}
              {p?.budget && <p className="caveat">Needs budget · {p.budget}</p>}
              {v.guess && <GuessFirst v={v} busy={busy} answer={(a) => void post("/situations/" + key(id) + "/guess", { answer: a })} />}
              {estimates && <p className="panel-b">{estimates}</p>}
              {shown && <Outcomes v={v} />}
              {!v.guess && !v.cannotChoose && <div className="panel-b comparison-summary">
                <div>
                  {v.withheld ?? <Pick verdict={v.verdict} choices={v.choices} complete={p?.state === "done"} scored={v.record?.scored} />}
                  {v.note && <p>{v.note}</p>}
                  <GoalPicker
                    key={v.job}
                    v={v}
                    busy={busy}
                    run={(goal) => void post("/situations/" + key(id) + "/weights", { weights: { [goal]: 1 } })}
                  />
                  {!!shown?.unread.length && (
                    <small>
                      Not forecast ·{" "}
                      {shown.unread.map((id) => (id === "people/stance-v1" ? "whether they agree" : pretty(id))).join(", ")}
                    </small>
                  )}
                </div>
                {v.guessed && (
                  <div>
                    <b>Your guess before the runs</b>
                    <small>{v.guessed.words} · {percent(v.guessed.chance)}%</small>
                  </div>
                )}
                {!!shown?.anchor?.scored && (
                  <div>
                    <b>Your own record</b>
                    {records.map(([id, a]) => (
                      <small key={id}>
                        {records.length > 1 && sentence(v.questionText?.[id] ?? pretty(id)) + " · "}
                        {a!.scored} scored · {shares(a!.shares)}
                      </small>
                    ))}
                  </div>
                )}
                {shown?.choices.some((c) => c.done) && (
                  <details className="comparison-guide">
                    <summary>How to read these numbers</summary>
                    <p>
                      The dot shows how often the outcome occurred
                      {shown.anchor?.scored ? ", adjusted toward your past results" : " in the simulations"}. The 80% interval
                      shows uncertainty in that estimate. A wider bar means less precision. A narrow bar can still be misleading
                      if an assumption is wrong.
                    </p>
                    {pair && (
                      <p>
                        The total counts all choices and checks of changed assumptions. Each pair compares the leading choice
                        with another under the same conditions. A new simulation can produce different estimates. At each
                        check, the 99% interval for their weighted score difference must stay above zero to call a lead.{" "}
                        {pair.rates &&
                          "It also allows for how many asks each reply rate rests on, and the lead must hold against each of the others compared. "}
                        <b>{sentence(name(pair.leader))}</b> vs. <b>{sentence(name(pair.runner_up))}</b>
                        {pair.identical
                          ? " scored alike in every pair. There’s no evidence of a lead here."
                          : " · Mean difference " + number.format(pair.estimate) + " score units · 99% interval " +
                            number.format(pair.low) + " to " + number.format(pair.high) + "."}
                        {" "}A recommendation also needs a reliable track record and a lead that holds up when assumptions change.
                      </p>
                    )}
                  </details>
                )}
              </div>}
            </Section>
          )}
          <Section
            id="compare.take"
            title={v.open ? "Explore a choice" : "Review choices"}
            note={
              v.open &&
              (v.job && !failed
                ? "Taking a choice records it in the Ledger. Nothing is sent."
                : "Taking a choice records your decision without a forecast.")
            }
          >
            {v.taken?.by === "you" && (
              <div className="taken-note" role="status" tabIndex={-1} ref={done === "took" ? focus : undefined}>
                <p>
                  <b>Recorded · {sentence(v.taken.choice ? name(v.taken.choice) : "something not listed")}</b>.{" "}
                  {v.taken.forecasts
                    ? v.taken.forecasts + (v.taken.forecasts === 1 ? " forecast" : " forecasts") + " in the Ledger. "
                    : "No forecast. "}
                  Nothing was sent.{" "}
                  {v.taken.checksBack ? <>Rehearsal checks back on <span className="whole">{day(v.taken.checksBack)}</span>.</> : "There is nothing to check back on."}
                  {v.taken.stop && (
                    <> Rehearsal asks on <span className="whole">{day(v.taken.stop.on)}</span>: “{v.taken.stop.line}”{/[.!?]$/.test(v.taken.stop.line) ? "" : "."}</>
                  )}
                </p>
                <div className="actions">
                  {v.taken.undoUntil && (
                    <button
                      type="button"
                      className="btn"
                      disabled={busy}
                      onClick={async () => {
                        if (await post("/situations/" + key(id) + "/undo")) mark({ id, what: "undid" });
                      }}
                    >
                      Undo
                    </button>
                  )}
                  <Link href="/ledger">Open Ledger</Link>
                </div>
                {v.taken.undoUntil && <small>You can undo it until <span className="whole">{date(v.taken.undoUntil)}</span>.</small>}
              </div>
            )}
            {done === "undid" && v.open && (
              <p className="done-note" role="status" tabIndex={-1} ref={focus}>
                Undone. The choice and its forecasts are removed, as if it had not been taken.
              </p>
            )}
            {v.unplayed?.filter((u) => !u.same_as).map((u) => (
              <p key={u.said}>{u.why}</p>
            ))}
            <div className="choice-picker" role="radiogroup" aria-label="Explore a choice">
              {v.choices.map((c) => (
                <label key={c.choice}>
                  <input
                    type="radio"
                    name="explore"
                    checked={selected === c.choice}
                    onChange={() => explore({ id, choice: c.choice })}
                  />
                  {played.includes(c) && <Swatch series={series(played.indexOf(c))} />}
                  <span>
                    {sentence(c.said ?? c.about)}
                    {also(c.choice).map((said) => <Fragment key={said}> <i>or</i> {sentence(said)}</Fragment>)}
                    {c.said && <small> · {also(c.choice).length > 0 ? (v.cannotChoose ? "" : "The simulation cannot tell these apart. ") + "Both are played as " : "Played as "}{c.about}</small>}
                    {!c.opens.length && <> <b className="tag">Not forecast</b></>}
                    {c.candidate && <small> · {c.candidate.held_back ? "Not ranked. No ask of yours to them has had time for a reply yet." : sentence(c.why)}</small>}
                    {c.undo === "hard" && <> <b className="tag">Hard to undo</b></>}
                  </span>
                  {v.taken?.choice === c.choice && (
                    <b className="tag">
                      {v.taken.by === "deadline" ? "Default at deadline" : v.taken.by === "message" ? "Matched from message" : "Your choice"}
                    </b>
                  )}
                </label>
              ))}
            </div>
            {v.choices.map((c) => {
              if (c.choice !== selected) return null;
              const run = shown?.choices.find((r) => r.choice === c.choice)?.seeds_done[0];
              const scope = id + "/" + c.choice;
              const checked = guidance?.for === scope ? guidance.ids : [];
              const methods = v.methods.filter((m) => m.choices.includes(c.choice));
              const all = guidance?.for === scope && guidance.all;
              const legacy = methods.find((m) => m.legacy);
              return (
                <form
                  aria-label={sentence(c.said ?? c.about)}
                  key={c.choice}
                  className="decision-line"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    const methods = new FormData(e.currentTarget).getAll("method");
                    // Left empty, no stop line is sent.
                    const kept = stop.line.trim() ? { stop: { line: stop.line, on: stop.on } } : {};
                    if (
                      await post(
                        methods.length ? "/decision/" + key(id) + "/take" : "/situations/" + key(id) + "/take",
                        methods.length ? { choice: c.choice, methods, ...kept } : { choice: c.choice, ...kept },
                      )
                    ) {
                      writeStop(undefined);
                      mark({ id, what: "took" });
                    }
                  }}
                >
                  <div>
                    {!c.opens.length && (
                      <p>Not forecast. Add an effect and a shared outcome question to the pack, then reinstall it for new decisions.</p>
                    )}
                    {v.open && methods.length > 0 && (
                      <section className="guide-tick" aria-label="What your guides suggest here">
                        <h3 className="ai-h">What your guides suggest here</h3>
                        {legacy && (
                          <p>
                            Earlier claims still appear on all decisions.{" "}
                            <Link href={"/world?methods=1&claim=" + key(legacy.id)}>Choose where this claim applies</Link>
                          </p>
                        )}
                        {methods.slice(0, all ? undefined : GUIDANCE_LIMIT).map((m, i) => (
                          <Fragment key={m.id}>
                            {m.why && m.why !== methods[i - 1]?.why && <p className="src">{m.why}</p>}
                            <label>
                              <input
                                type="checkbox"
                                name="method"
                                value={m.id}
                                checked={checked.includes(m.id)}
                                onChange={(e) =>
                                  remember({
                                    for: scope,
                                    all,
                                    ids: e.target.checked ? [...checked, m.id] : checked.filter((id) => id !== m.id),
                                  })
                                }
                              />
                              <span>
                                {m.title !== "Advice" && !(m.text === c.about && !c.opens.length) && m.title + " · "}
                                {inShort(m)}
                              </span>
                            </label>
                            <GuideCitation q={m} short />
                          </Fragment>
                        ))}
                        {!all && methods.length > GUIDANCE_LIMIT && (
                          <button type="button" className="btn btn-s"
                            onClick={() => remember({ for: scope, all: true, ids: checked })}>
                            Show all {methods.length}
                          </button>
                        )}
                        <Closest given={new Set(v.methods.map((m) => m.id)).size} more={v.moreMethods} />
                        <p className="src">
                          Tick what you use. The Ledger counts help or harm when the forecast is scored. {GUIDE_NOTE}
                        </p>
                      </section>
                    )}
                    <details>
                      <summary>Forecast details</summary>
                      {rationale(c) && <p>{rationale(c)}</p>}
                      {c.opens
                        .filter((q) => !q.forecast)
                        .map((q) => (
                          <p key={q.template}>
                            {asks(q.template)} · {explain(q.why_not) ?? "Not forecast."}
                          </p>
                        ))}
                      {c.not_forecast.map((q) => (
                        <p key={q}>{asks(q)} · Not forecast.</p>
                      ))}
                    </details>
                    {v.open && (
                      <details
                        className="stop-line"
                        open={stopLine?.for === id}
                        onToggle={(e) => {
                          if (e.currentTarget.open) writeStop(stop);
                        }}
                      >
                        {/* A line with no date stays in view: the form cannot be sent until it has one. */}
                        <summary onClick={(e) => stop.line.trim() && !stop.on && e.preventDefault()}>
                          What would make you stop or change course?
                        </summary>
                        <div className="interview interview-fields">
                          <label>
                            The sign to watch for
                            <input
                              name="stop"
                              value={stop.line}
                              onChange={(e) => writeStop({ ...stop, line: e.target.value })}
                            />
                          </label>
                          <label>
                            Ask me on
                            <input
                              type="date"
                              name="on"
                              min={dayIn(0)}
                              required={stop.line.trim() !== ""}
                              value={stop.on}
                              onChange={(e) => writeStop({ ...stop, on: e.target.value })}
                            />
                          </label>
                        </div>
                      </details>
                    )}
                    {v.open && c.undo === "hard" && unbacked && (
                      <p>This is hard to undo, and the comparison recommends no choice yet.</p>
                    )}
                  </div>
                  <div className="actions">
                    {run !== undefined && (
                      <Link className="btn" href={"/s/" + key(id) + "/runs/" + run + "?job=" + key(v.job!)}>
                        Open the runs
                      </Link>
                    )}
                    {(v.rehearsable?.includes(c.choice) ?? v.canRehearse) && c.role !== "do_nothing" && (
                      <Link className="btn" href={practise(c.candidate?.subject ?? v.subject, id, c)}>
                        Rehearse
                      </Link>
                    )}
                    {v.open && (
                      <button className="btn btn-p" disabled={busy || (p != null && p.state !== "done")}>
                        I’m taking this
                      </button>
                    )}
                  </div>
                </form>
              );
            })}
            {!v.open && v.taken?.by !== "you" && <Link href="/ledger">Open Ledger</Link>}
          </Section>
          <ComparisonBasis v={v} played={outcomes && !failed} touching={touching?.id === id ? touching : undefined}
            toggle={toggleTouches} settled={() => refresh()} />
          {outcomes && !failed && v.job && !v.guess && !v.cannotChoose && (
            <>
              <Ranking id="compare.ranking" title="What would change the ranking" note={settled ? "Nothing to look for" : undefined}>
                {v.missing ? (
                  <MissingList
                    list={v.missing}
                    explain={(text) => explain(text) ?? text}
                    name={name}
                    questionText={v.questionText}
                    open={v.open}
                    busy={busy}
                    mark={(entry, state) => void post("/decision/" + key(id) + "/missing/" + key(entry), { state })}
                  />
                ) : sensitivity?.startsWith("nothing tried changes the lead") ? (
                  <>
                    <p>The tests found no change in the lead.</p>
                    <details>
                      <summary>What was tested</summary>
                      {said(sensitivity)}
                    </details>
                  </>
                ) : (
                  <p>{said(sensitivity ?? v.withheld ?? "Waiting for the sensitivity runs.")}</p>
                )}
              </Ranking>
              {shown && (
                <Fold id="compare.split" title="Why the runs split">
                  {shown.choices.some(c => c.paths.groups.length) && (
                    <p className="src">{squaresNote(shown.choices)}</p>
                  )}
                  <ul className="learn split">
                    {shown.choices.map((c) => (
                      <li key={c.choice}>
                        <b>{sentence(name(c.choice))}</b>
                        <RunMatrix key={v.job} paths={c.paths} outcome={shown.lead.outcome !== "yes"
                          ? sentence(pretty(shown.lead.outcome))
                          : shown.lead.question === "fieldsite/arrived-v1" ? "On time"
                          : REPLIES.includes(c.question ?? shown.lead.question) ? "Reply in time" : "Yes"}/>
                        <span>
                          {c.paths.why
                            ? pathSummary(c.paths.why, v.participants)
                            : c.done
                              ? "No split among completed paths."
                              : c.failed && p?.state === "done" ? "No successful runs." : "Waiting for runs."}
                        </span>
                        {c.paths.missed && (
                          <WhenItMissed
                            m={c.paths.missed}
                            names={v.participants}
                            miss={shown.lead.outcome === "yes" && REPLIES.includes(c.question ?? shown.lead.question)
                              ? "No reply in time"
                              : "Missed the goal"}
                          />
                        )}
                      </li>
                    ))}
                  </ul>
                </Fold>
              )}
              <Fold id="compare.trust" title={v.subjectName && records.length < 2 ? "How far to trust this · " + v.subjectName : "How far to trust this"}>
                {v.canRehearse && v.weakest && (
                  <p>
                    <b>Least certain model · {v.weakest.name}</b>
                    <br />
                    {repliesChecked(v.weakest)}
                  </p>
                )}
                {v.record && (
                  <p>
                    {v.record.scored} scored forecasts under this setup.{" "}
                    {v.record.beats_baselines
                      ? "More accurate than the simple estimates."
                      : "No clear advantage over simple estimates yet."}
                  </p>
                )}
                {gapLeader && <b>Gaps from “{sentence(name(gapLeader))}”</b>}
                {v.gaps?.map((g) => (
                  <details key={g.other} className="comparison-gap">
                    <summary>
                      {sentence(name(g.other))} · {gapWords(g.gap)} {g.untested && <b className="tag">Untested</b>}
                    </summary>
                    {explain(g.why) ?? "Both choices have a settled record."}
                  </details>
                ))}
              </Fold>
              <Fold id="compare.rounds" title="A few rounds" note="Information only" lazy>
                <Rounds id={id} name={name} names={v.participants} questionText={v.questionText} />
              </Fold>
              <Fold id="compare.futures" title="Other futures" note="Played only when you ask" lazy>
                <Futures id={id} name={name} />
              </Fold>
            </>
          )}
        </div>
      )}
    </Screen>
  );
}
