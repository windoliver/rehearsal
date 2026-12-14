import type { Figure, Grounding, Item, Panel, Percent, ScreenBase, StateBadge, Text } from "./common";
import type { Said } from "./ledger";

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

/** One stored record, or one line of a transcript, as the card and the map show it. */
export interface RecordLine {
  at: string;
  direction: string;
  source: string;
  title: string;
  body: string;
}

/** A link to another entity: stated by you, or observed in shared records. */
export interface LinkLine {
  id: string;
  name: string;
  kind: string;
  label: string;
  incoming: boolean;
  observed: boolean;
  since?: string | null;
}

export interface OpenQuestion {
  id: string;
  text: string;
  at: string;
  simulated: boolean;
}

/** An open item between you and the entity. */
export interface Promised {
  id: string;
  way: "you_owe" | "owed_to_you";
  what: string;
  /** The sentence it came from. */
  sentence: string;
  due: string | null;
  source: string | null;
  at: string | null;
}

/** A live forecast about the entity. */
export interface Forecasted {
  id: string;
  text: string;
  said: Said;
  at: string;
  due: string;
  status: string;
}

interface Counted {
  /**
   * Everything of this type, counted by the server before `items` was cut.
   * @minimum 0
   * @TJS-type integer
   */
  total: number;
  /** The order `items` is in, in the words the map shows. */
  order: Text;
}

/** One type of thing attached to an entity: its total, and the first few in order. */
export type Attached =
  | (Counted & { type: "records"; items: RecordLine[] })
  | (Counted & { type: "statements"; items: ({ belief: Belief } | { part: Text; grounding: Grounding })[] })
  | (Counted & { type: "links"; items: LinkLine[] })
  | (Counted & { type: "topics"; items: { name: string; count: number }[] })
  | (Counted & { type: "questions"; items: OpenQuestion[] })
  | (Counted & { type: "promises"; items: Promised[] })
  | (Counted & { type: "forecasts"; items: Forecasted[] });

export interface Overview extends Activity {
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
  recent: RecordLine[];
  links: LinkLine[];
  topics: { name: string; count: number }[];
  observation?: { when: string; then: string };
  decision?: OpenQuestion;
  recorded?: { id: string; text: string; at: string; choice: string };
  /** What is attached, by type. Every type is present, with a total of 0 when it has none. */
  attached: Attached[];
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
