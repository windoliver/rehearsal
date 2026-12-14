import type { Figure, Grounding, Item, Panel, Percent, ScreenBase, StateBadge, Text } from "./common";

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

export interface Activity {
  id: string;
  sent: number;
  received: number;
  meetings: number;
  turns: number;
  shared: Record<string, number>;
  sources: string[];
  last: string;
}

/** One statement about an entity, with how it is grounded. A modelled part has no date. */
export interface Statement {
  when?: Text;
  then: Text;
  grounding: Grounding;
  basis?: Text;
  at?: Text;
}

/** Threads, files or links the records name. Text from a record: the app never opens one. */
export interface Places {
  /**
   * @minimum 0
   * @TJS-type integer
   */
  total: number;
  items: { name: Text; at: Text; source: string; records: number }[];
}

/** The details beside the map: is it active, what is attached, where to read more. */
export interface Details {
  /** Null when nothing is open and no record gives a date. */
  state: "active" | "quiet" | null;
  /** When its newest record is dated. */
  last: string | null;
  /** Why it may need attention, in counts. */
  why: Text;
  totals: { records: number; statements: number; links: number; questions: number; requests: number; promises: number };
  statements: Statement[];
  more: { threads: Places; files: Places; links: Places };
}

/** One page of an entity's records, newest first. */
export interface RecordPage {
  total: number;
  page: number;
  pages: number;
  items: { at: string; source: string; what: string; title: string }[];
}

export interface Overview extends Activity {
  details?: Details;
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
  recent: { at: string; direction: string; source: string; title: string; body: string }[];
  links: { id: string; name: string; kind: string; label: string; incoming: boolean; observed: boolean; since?: string | null }[];
  topics: { name: string; count: number }[];
  observation?: { when: string; then: string };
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
