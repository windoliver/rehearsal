import type { Figure, Grounding, Item, Panel, Percent, ScreenBase, StateBadge, Text } from "./common";
import type { GraphEntity } from "./map";

/** A belief, written as situation and behaviour. No type labels and no trait scores. */
export interface Belief {
  id?: Text;
  citations?: Text[];
  when: Text;
  then: Text;
  /**
   * @minimum 0
   * @maximum 1
   */
  confidence: number;
  evidence: Text;
  lastSeen: Text;
  /** Observed when a record supports it, else assumed. */
  grounding?: Grounding;
  /** Active, candidate, expiring, lowered. */
  state: StateBadge;
}

export interface Beliefs {
  note: Text;
  rows: Belief[];
  quote?: { text: Text; source: Text };
  footnote: Text;
  /** Forecasts that stopped you from asking, so there is no result to score. */
  untested?: {
    /**
     * @minimum 0
     * @TJS-type integer
     */
    count: number;
    text: Text;
  };
}

export interface Goal {
  title: Text;
  quote: Text;
  source: Text;
}

export interface Goals {
  items: Goal[];
}

export interface ChangeLog {
  items: Item[];
}

export interface Communicates {
  figures: Figure[];
  /**
   * Share of messages by hour of day, 24 values.
   * @minItems 24
   * @maxItems 24
   */
  hours: Percent[];
}

export interface Between {
  figures: Figure[];
}

export interface Fidelity {
  note: Text;
  figures: Figure[];
}

/** One statement about an entity, and how it is known. */
export interface Statement {
  when?: Text;
  then: Text;
  grounding: Grounding;
  basis: Text;
  /** The day it was last seen or stated. Null if its kind models it. */
  at: Text | null;
}

export interface Overview extends GraphEntity {
  /** Every one its total counts: the most confident first, then what its kind models. */
  statements: Statement[];
  outgoing?: { name: string; previous: { to: string; label: string; direction: string; strength: string; since: string } }[];
  estimate?: { param: string; low: number; best: number; high: number; sure: number };
  update?: {
    token: string;
    entity: string;
    name: string;
    kind: string;
    reason: string;
    detail: string;
    at: string;
    source: string | null;
    sample: number | null;
  };
  decision?: { id: string; text: string; at: string; simulated: boolean };
  recorded?: { id: string; text: string; at: string; choice: string };
}

export interface EntityView extends ScreenBase {
  screen: "entity";
  overview?: Overview;
  name: Text;
  initials: Text;
  kind: Text;
  summary: Text;
  modelled: Array<{
    part: Text;
    grounding: Grounding;
    range?: boolean;
    method?: {
      id: string;
      form: string;
      about: string;
      reads: string[];
      on: string[];
      chance: number | null;
      unit: string | null;
      range: { param: string; low: number; high: number; best: number; sure: number } | null;
    };
  }>;
  panels: {
    beliefs: Panel<Beliefs>;
    goals: Panel<Goals>;
    changes: Panel<ChangeLog>;
    communicates: Panel<Communicates>;
    between: Panel<Between>;
    fidelity: Panel<Fidelity>;
  };
}

export type { Percent };
