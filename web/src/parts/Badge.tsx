import { Rich } from "./Rich";
import type { Grounding, StateBadge as StateBadgeData, Tier } from "../view";

const GROUNDING_MEANS: Record<Grounding, string> = {
  observed: "a record states it",
  rule: "written as a rule",
  fitted: "estimated from past data",
  voice: "a model generates a possible response for practice",
  assumed: "a starting estimate to check against outcomes",
};

/** A state: a dot for its tone and always its words. */
export function StateBadge({ badge }: { badge: StateBadgeData }) {
  return (
    <span className={`pill ${badge.tone}`}>
      <i aria-hidden="true" />
      <Rich value={badge.text} />
    </span>
  );
}

/** One of the closed list of groundings, printed as its word. */
export function GroundingBadge({ grounding }: { grounding: Grounding }) {
  return (
    <span className={`gb gb-${grounding}`} title={GROUNDING_MEANS[grounding]}>
      {grounding}
    </span>
  );
}

/** A pack's tier: four steps, the number and its name. */
export function TierBadge({ tier, name }: { tier: Tier; name: string }) {
  return (
    <span className="pill">
      <span className="lv" aria-hidden="true">
        {[1, 2, 3, 4].map((i) => (
          <i key={i} className={i <= tier ? "on" : undefined} />
        ))}
      </span>
      Tier {tier} · {name}
    </span>
  );
}
