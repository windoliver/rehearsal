import type { useIntake } from "./intake";
import { useState } from "react";
import { Link } from "../app/Link";
import { date } from "../time";
import { served } from "../data/source";
import { GroundingBadge } from "../parts/Badge";
import { SourceHint } from "../parts/SourceHint";
import { Reasoning } from "../parts/Reasoning";
import { answersYou } from "./Connections";
import type { EntityView, Overview } from "../view";
import { pretty, sentence, useRemote, fidelityReason } from "./decision/shared";
import type { Library } from "./decision/Library";
import { Advice } from "./decision/Guidance";
import { Citation } from "./decision/Citation";
import { isAway } from "./decision/Facts";
import { counted } from "./MapLevels";
import "../styles/insights.css";

type Card = EntityView & { overview: Overview };
type Focus = "understand" | "plan" | "check";

/** "Please go ahead." approves what you asked. It asks for nothing. */
const APPROVAL = /^please (?:go ahead|proceed|carry on|continue|do(?: so)?)(?: as planned| with (?:it|this|that))?[.!]*$/i;

/** Whether words tell something by themselves: more than "On my way" does. A Chinese word has
 * about two letters. */
const tells = (words: string) =>
  (words.match(/\p{Script=Han}/gu)?.length ?? 0) / 2 + (words.match(/[\p{Script=Latin}\d]+/gu)?.length ?? 0) > 3;

// Only quote the source. A single request can prompt a question, never a trait,
// a new belief, or a prediction. A calendar entry has no speaker.
export function personSummary(v: Card, goal: Focus) {
  const a = v.overview;
  const theirs = a.recent.filter((e) => ["Received", "Transcript"].includes(e.direction) && tells(e.body));
  // What they wrote to you says more than a report they sent to many.
  const entry = theirs.find((e) => !e.crowd) ?? theirs[0];
  const request = entry?.body
    .split(/(?<=[.!?])\s+/u)
    .find((s) => /^(please |could you |can you |would you |i prefer |por favor |prefiro )/i.test(s) && !s.endsWith("…") && !APPROVAL.test(s));
  const messages = a.node.totals.sent + a.node.totals.received;
  const fact = entry ? request || entry.body : messages ? counted(messages, "message", "messages") + " between you." : "";
  const source = entry
    ? [entry.source, entry.direction === "Transcript" ? "Imported transcript" : "Received", date(entry.at)].join(" · ")
    : messages
      ? "The newest are too short to say more."
      : "Check the original exchange before relying on a statement.";
  const suggestion = !fact
    ? "Add one exchange in their own words. Include what you asked and what happened next."
    : goal === "check"
      ? "Look for a counterexample in a similar exchange. Compare the deadline and who else was involved."
      : goal === "plan"
        ? request
          ? "Ask “Would the same approach work this time, and by when?” Leave room for a different answer."
          : "Ask one specific question and offer an easy way to suggest another time."
        : request
          ? "Treat this as a request for that exchange. Check whether it applies again before reusing it."
          : entry
            ? "Read the messages around it before you rely on it."
            : "Read the earlier evidence, and add what you notice as an observation.";
  const gap = !fact
    ? "Their own words and the context of the exchange."
    : goal === "plan"
      ? "Current availability, priority and a mutually agreed deadline."
      : goal === "check"
        ? "Would the response change under different conditions?"
        : request
          ? "Does the same request apply to the next task?"
          : entry
            ? "Does this still stand?"
            : "Which exchange shows how they work with you?";
  return {
    fact,
    source,
    suggestion,
    gap,
    quoted: !!entry,
  };
}

export function contextSummary(v: Card, goal: Focus) {
  const input = v.modelled.find((m) => !m.method && m.part !== "Behaviour");
  const link = v.overview.links.find((l) => l.known === "confirmed");
  const range = input?.range;
  const project = v.kind === "project";
  const suggestion =
    goal === "check"
      ? "Look for a counterexample. Compare the estimate with the most recent actual result."
      : range
        ? goal === "plan"
          ? "Check whether the plan still works at the high end of this range."
          : "Take a fresh measurement and compare it with the stated range."
        : project
          ? "Check the start date and planned working days against the latest milestone."
          : link
            ? "Check the direction of this link against a dated example before relying on its effect."
            : "Start with a dated example and the outcome you want to track.";
  const gap = range
    ? "A dated measurement with units and the conditions it was taken under."
    : project
      ? "A dated completion record and any changes to dependencies."
      : "Which event or measurement would confirm the proposed effect?";
  const record = v.overview.update;
  // A decision you described names this card and says nothing about it.
  const recent = v.overview.recent.find((e) => e.title !== "Described");
  return {
    fact: record?.detail || recent?.body || recent?.title || "No recent source excerpt on this card.",
    source: record
      ? [record.reason, record.source, date(record.at)].filter(Boolean).join(" · ")
      : recent
        ? [recent.direction === "Measurement" && "Recorded measurement", recent.source, date(recent.at)].filter(Boolean).join(" · ")
        : "Add a dated observation to check the model.",
    quoted: !!(record?.detail || recent?.body),
    suggestion,
    gap,
  };
}

function basis(v: Card) {
  const estimate = v.overview.estimate;
  const model = v.modelled.find((row) => row.method && row.part === "people/replied") ?? v.modelled.find((row) => row.method);
  const input = v.modelled.find((row) => !row.method && row.part !== "Behaviour");
  const link = v.overview.links.find((l) => l.known === "confirmed");
  if (estimate)
    return {
      assumption: estimate.param + " · " + estimate.low + " to " + estimate.high + ", best " + estimate.best,
      why: model?.method?.reads.includes("estimate")
        ? "This model starts from your estimate and allows for variation."
        : v.overview.update?.sample != null
          ? "Review the new measurement before changing this estimate."
          : "You set this estimate. A measurement is one reading and may differ from your best estimate.",
    };
  const m = model?.method;
  if (model?.grounding === "assumed" && m) {
    const reply = model.part === "people/replied";
    const theirs = reply && answersYou(v);
    if (theirs) return { assumption: theirs, why: "Compare and Rehearse start from this. It leans a little towards even odds while the count is small." };
    return {
      assumption:
        reply && m.chance != null
          ? Math.round(m.chance * 100) + "% is the starting chance of a reply. This is a default."
          : m.about || sentence(pretty(model.part)) + " uses a stated estimate.",
      why: "A starting estimate stays in use until an alternative does better on recorded outcomes.",
    };
  }
  if (model && m) {
    const why = {
      observed: "This comes from a record. Check the original wording.",
      rule: "A fixed rule calculates the result from its inputs.",
      fitted: "A pattern in past data is used to estimate similar cases. Check whose data it learned from.",
      voice: "Practice replies require a check against past exchanges. They cannot tell you someone’s intent.",
      assumed: "An estimate is used until there is better evidence.",
    }[model.grounding];
    return { assumption: m.about || sentence(pretty(model.part)), why };
  }
  if (input) return { assumption: input.part, why: "This is a stated input. Check it against an actual outcome." };
  if (link)
    return { assumption: link.label + " · " + link.name, why: "A proposed link only affects a comparison if a rule uses it." };
  return {
    assumption: "No specific prediction is available.",
    why: "A comparison needs a measurable outcome and a rule for what changes.",
  };
}

function Modeling({ v }: { v: Card }) {
  const fidelity = v.panels.fidelity;
  return (
    <div className="model-explain">
      {v.modelled.map(({ method: m, part, grounding }, i) => (
        <div key={i}>
          <GroundingBadge grounding={grounding} /> <b>{m ? sentence(pretty(part)) : part}</b>
          {m && (
            <>
              <p>{m.about || sentence(pretty(m.form))}</p>
              {(m.chance != null || m.range) && (
                <p>
                  {m.counted ? "From how they wrote back to you" : "Pack defaults"} · {m.chance != null && <>chance {Math.round(m.chance * 100)}% </>}
                  {m.range && (
                    <>
                      {" "}
                      · {m.measure} {m.range.low}–{m.range.high} {m.unit} · best {m.range.best} ·{" "}
                      {Math.round(m.range.sure * 100)}% stated confidence
                    </>
                  )}
                </p>
              )}
              {(m.on.length > 0 || m.reads.length > 0) && <p>Inputs · {[...m.on, ...m.reads].map(pretty).join(", ")}</p>}
              <small>
                {m.id} · {pretty(m.form)}
              </small>
            </>
          )}
        </div>
      ))}
      <div>
        <b>How selection works</b>
        <p>
          A rule follows explicit instructions. An assumption is a starting guess. When a model learns from examples, Rehearsal
          checks its forecasts against real outcomes before switching.
        </p>
        {v.kind === "person" && (
          <p>
            Voice requires a connected model and a fidelity check.{" "}
            {fidelity.status === "ready" && fidelityReason(fidelity.data.note)}
          </p>
        )}
      </div>
    </div>
  );
}

function ReviewGuidance({ subject }: { subject: string }) {
  const { data, vs } = useRemote<Library>("/methods");
  const [id, select] = useState("");
  const options = data?.statements.filter((s) =>
    s.kind === "claim"
      ? s.state === "in_use" && (s.tie?.type !== "person" || s.tie.id === subject)
      : s.state === "in_use" || s.state === "note"
  ) ?? [];
  const selected = options.find((s) => s.id === id);
  return (
    <div className="guidance">
      {vs.status === "failed" && <p role="alert">Guidance is unavailable.</p>}
      {options.length > 0 && (
        <label>
          Review with
          <select value={id} onChange={(e) => select(e.target.value)}>
            <option value="">Card only</option>
            {options.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name} · {s.text.slice(0, 60)}
              </option>
            ))}
          </select>
        </label>
      )}
      {selected && (
        <div aria-live="polite">
          <b>{selected.title}</b> · {selected.text}
          <p>
            {selected.kind === "claim"
              ? "What evidence here would contradict that assumption?"
              : selected.kind === "measure"
                ? "Which dated record would answer this question?"
                : selected.kind === "cue"
                  ? "Did this actually happen here, and when?"
                  : "Would this action fit the current request and constraints?"}
          </p>
          <small>
            {selected.label} {selected.passage && <q>{selected.passage}</q>}
          </small>
        </div>
      )}
      <Link href="/world?methods=1">Review methods</Link> · Guidance here changes only this review.
    </div>
  );
}

function Estimate({ v, intake }: { v: Card; intake: ReturnType<typeof useIntake> }) {
  const estimate = v.overview.estimate;
  const update = v.overview.update;
  if (!estimate) return null;
  const value = update?.sample ?? estimate.best;
  return (
    <details className="estimate" key={JSON.stringify([estimate, update?.token])}>
      <summary>Review estimate</summary>
      <form
        className="interview"
        onSubmit={(e) => {
          e.preventDefault();
          const data = new FormData(e.currentTarget);
          void intake.act("estimate", {
            entity: v.overview.node.id,
            previous: estimate,
            reviewed: update?.token,
            range: {
              param: estimate.param,
              low: Number(data.get("low")),
              best: Number(data.get("best")),
              high: Number(data.get("high")),
              sure: Number(data.get("sure")) / 100,
            },
          });
        }}
      >
        <p>{estimate.param} · Review the effective bounds. Keep the best estimate strictly inside them.</p>
        <div className="interview-fields">
          <label>
            Low
            <input name="low" type="number" step="any" required defaultValue={estimate.low} />
          </label>
          <label>
            Best estimate
            <input name="best" type="number" step="any" required defaultValue={value} />
          </label>
          <label>
            High
            <input name="high" type="number" step="any" required defaultValue={estimate.high} />
          </label>
          <label>
            Confidence (%)
            <input
              name="sure"
              type="number"
              required
              min={0.01}
              max={100}
              step="any"
              defaultValue={Number((estimate.sure * 100).toFixed(8))}
            />
          </label>
        </div>
        <small>This saves an assumption for future use. Previous runs keep their inputs.</small>
        <div>
          <button className="btn btn-p" disabled={intake.busy}>
            Save estimate
          </button>
        </div>
      </form>
    </details>
  );
}

export function Insights({ view, intake }: { view: EntityView; intake: ReturnType<typeof useIntake> }) {
  const [goal, setGoal] = useState<Focus>("understand");
  const [open, setOpen] = useState(false);
  if (!view.overview) return null;
  const v = { ...view, overview: view.overview };
  const person = v.kind === "person";
  const data = person ? personSummary(v, goal) : contextSummary(v, goal);
  const update = v.overview.update;
  if (update && goal === "understand") {
    data.gap =
      update.sample == null
        ? "Is this mention about this one, and not another with the same name?"
        : "Is this measurement representative, or was something different this time?";
    data.suggestion =
      update.sample == null
        ? "Check the source, then add an observation if it changes what you know."
        : "Compare the new value with the existing estimate. Adjust it only if the conditions match.";
  }
  const away = person && v.overview.away;
  if (away && goal === "understand") {
    data.gap = "Who can answer for them on those days?";
    data.suggestion = "Send what needs them before they leave, or leave it until they are back.";
  }
  const missing = !update && goal === "understand" && served("sources")
    ? person ? (!data.fact && "conversation")
      : !v.overview.recent.length && (v.overview.estimate ? "measurement" : "evidence")
    : false;
  return (
    <section aria-label="At a glance" className="insight">
      <header>
        <h2>At a glance · <small>Suggestions only · No simulation</small></h2>
        <label>
          My goal
          <select value={goal} onChange={(e) => setGoal(e.target.value as Focus)}>
            <option value="understand">Understand the context</option>
            <option value="plan">{person ? "Plan a follow-up" : "Plan the next step"}</option>
            <option value="check">Check assumptions</option>
          </select>
        </label>
      </header>
      <div aria-live="polite">
        <Reasoning
          known={
            away ? <>{isAway(away, v.overview.node.name)} Reply estimates do not allow for that. <q>{away.text}</q></>
              : data.quoted ? <q>{data.fact}</q>
              : data.fact || "No incoming excerpt on this card."
          }
          source={away ? <Citation source={away.source} /> : data.source}
          {...basis(v)}
          check={data.gap}
          next={missing ? <SourceHint need={missing} /> : data.suggestion}
        />
      </div>
      <Advice guidance={v.overview.guidance} title="What your guides say about the next step" />
      {update && person && (
        <div className="source-line">
          <b>{update.reason}</b> · <q>{update.detail}</q>
        </div>
      )}

      <Estimate v={v} intake={intake} />
      <details onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary>How this is modeled</summary>
        <Modeling v={v} />
        {open && served("today") && <ReviewGuidance subject={v.overview.node.id} />}
      </details>
    </section>
  );
}
