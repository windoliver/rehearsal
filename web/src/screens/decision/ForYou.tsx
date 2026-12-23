import { Link } from "../../app/Link";
import { Pixel } from "../../parts/Pixel";
import { day } from "../../time";
import { isAway } from "./Facts";
import { date, due, key, sentence } from "./shared";
import type { TodayData } from "./Today";
import "../../styles/insights.css";

export type Personal = {
  sent: number[];
  choices: number;
  moves: number;
  asked: number;
  waited: number;
  other: number;
  priority: "auto" | "promises" | "review" | "follow_up";
  latest?: { id: string; label?: string; at: string } | null;
};

// A suggestion for the owner of this folder, independent of the simulator's
// verdict. Only use decisions that Today can already show.
function suggest(v: TodayData, me: Personal, visible: TodayData["cards"]) {
  const owed = v.items.you_owe;
  const promise = owed.find((i) => i.late) ?? owed.find((i) => i.at_risk) ?? owed[0];
  const next =
    visible.find((c) => v.updates?.some((n) => n.entity === c.subject && n.reason === "New message")) ??
    visible.find((c) => c.canRehearse) ??
    visible[0];
  const automatic = promise && (promise.late || promise.at_risk) ? "promises"
    : next ? "follow_up" : promise ? "promises" : "review";
  const focus = me.priority === "auto" ? automatic : me.priority;
  const target = { promises: "commitments", follow_up: "follow-up", review: "choice history" }[focus];
  const label = me.priority === "auto" ? "Automatic · " + target : "Suggested next step";
  if (focus === "promises") {
    if (!promise)
      return {
        label,
        step: "No confirmed commitments are open.",
        why: "Check your latest conversation for a promise or a changed deadline.",
        link: "Review sources",
        href: "/sources",
      };
    return {
      label,
      step: promise.late ? "This is overdue. Reply, or agree a new date." : "Check that you can still do this in time.",
      why: promise.what + " · " + (due(promise) ?? "No due date"),
      link: "Review action items",
      href: "#my-actions",
    };
  }
  if (focus === "follow_up") {
    if (!next)
      return {
        label,
        step: "Check for an unanswered request.",
        why: "No open decision is ready for a follow-up here. Look at your latest exchange.",
        link: "Open card",
        href: "/world",
      };
    const who = v.starters.subjects[next.subject];
    const name = who?.name ?? "this decision";
    const changed = v.updates?.find((n) => n.entity === next.subject);
    const away = v.away?.[next.subject];
    return {
      label,
      step: away
        ? new Date(away.from + "T00:00") > new Date()
          ? "Leave time for a reply before " + day(away.from) + "."
          : "Plan for no reply until they are back."
        : changed?.reason === "Model updated"
          ? "Check the changed assumption for " + name + " before acting."
          : changed
            ? "Recheck the latest evidence for " + name + " before acting."
            : next.canRehearse
              ? owed.some((i) => i.to.entity === next.subject)
                ? "Check what " + name + " asked for before following up."
                : "Check your latest exchange with " + name + " before following up."
              : "Check the key assumption for " + name + ".",
      // The card above asks it already when it is the only one.
      why: away ? isAway(away, name) : changed ? changed.reason + " · " + date(changed.at) : visible.length > 1 ? next.text : "",
      link: "Open card",
      href: who?.name
        ? "/world/" + key(who.kind.split("/").pop()!) + "/" + key(next.subject)
        : "/world?focus=" + key(next.subject),
    };
  }
  if (me.latest)
    return {
      label,
      step:
        me.asked >= 2 && me.asked > me.choices / 2
          ? "You often chose to ask first here. Check whether the extra information changed your next move."
          : me.waited >= 2 && me.waited > me.choices / 2
            ? "You often chose to wait here. Check whether waiting helped or cost time."
            : "Check what happened after your last choice.",
      why: "You chose “" + (me.latest.label || "another option") + "” · " + date(me.latest.at),
      link: "Open Ledger",
      href: "/ledger",
    };
  return {
    label,
    step: "No choices recorded in the last 28 days.",
    why: "Record a choice when you make it. Then compare the forecast with what actually happened.",
    link: "See forecasts",
    href: "/ledger",
  };
}

export function ForYou({
  v,
  visible,
  save,
  busy,
}: {
  v: TodayData;
  visible: TodayData["cards"];
  save: (priority: string) => void;
  busy: boolean;
}) {
  const me = v.personal;
  if (!me) return null;
  const total = me.sent.reduce((n, x) => n + x, 0);
  const max = Math.max(1, ...me.sent);
  const { label, step, why, link, href } = suggest(v, me, visible);
  return (
    <section aria-label="For you" className="personal card">
      <h2>
        <Pixel icon="you" /> For you
      </h2>
      <div className="my-advice" aria-live="polite">
        <small>{label}</small>
        <b>{step}</b>
        {why && <p>{why}</p>}
        {href.startsWith("#") ? <a href={href}>{link}</a> : <Link href={href}>{link}</Link>}
      </div>
      <details>
        <summary>What shaped this suggestion?</summary>
        <div className="my-basis">
          <label>
            My priority
            <select disabled={busy} value={me.priority} onChange={(e) => save(e.target.value)}>
              <option value="auto">What needs attention (automatic)</option>
              <option value="follow_up">Plan a follow-up</option>
              <option value="promises">Keep my commitments</option>
              <option value="review">Learn from my choices</option>
            </select>
          </label>
          <div className="my-weeks" role="img" aria-label={"Sent messages per week, oldest first. " + me.sent.join(", ")}>
            {me.sent.map((n, i) => (
              <span key={i} title={n + " sent"} style={{ height: Math.max(5, (100 * n) / max) + "%" }} data-empty={!n} />
            ))}
          </div>
          <div>
            <small>Last 28 days</small>
            <b data-sent={total}>
              {total} sent · {me.choices} choice{me.choices === 1 ? "" : "s"}
            </b>
            {me.choices > 0 && (
              <small>
                {me.moves} move{me.moves === 1 ? "" : "s"} · {me.asked} asked first · {me.waited} waited
                {me.other > 0 && " · " + me.other + " other"}
              </small>
            )}
            {v.people.length > 0 && <Link href="/world?me">My connections</Link>}
          </div>
        </div>
        <p>
          Each bar covers seven days of imported messages marked as sent by you, oldest first. Only choices you confirmed here
          count. Missing sources can leave gaps.
        </p>
        <p>
          Automatic priority checks overdue or at-risk commitments, then open decisions, other promises and your latest choice. If
          you repeatedly chose to ask first or wait in more than half your recorded choices, review whether it helped. Change My
          priority to steer the suggestion. This folder remembers it. Simulation results stay the same.
        </p>
        <p>
          {me.latest && (
            <>
              <Link href={"/s/" + key(me.latest.id)}>Review your last choice</Link> ·{" "}
              {sentence(me.latest.label || "Another choice")} · {date(me.latest.at)}.{" "}
            </>
          )}
          <Link href="/sources">Check sources</Link>
        </p>
      </details>
    </section>
  );
}
