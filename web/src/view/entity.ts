import type { Guidance } from "../screens/decision/Guidance";
import type { Away } from "../screens/decision/Facts";
import type { Source } from "../screens/decision/Citation";
import type { At, Figure, Grounding, Item, Line, Panel, Percent, ScreenBase, StateBadge, Text } from "./common";
import type { GraphEntity, Linked } from "./map";
import type { Identifier } from "./world";

/** A belief, written as situation and behaviour. No type labels and no trait scores. */
export interface Belief {
  id?: Text;
  citations?: Line[];
  when: Text;
  then: Text;
  /**
   * @minimum 0
   * @maximum 1
   */
  confidence: number;
  evidence: Text;
  lastSeen: At;
  /** You stated it long ago, and nobody has said since that it still holds. */
  old?: boolean;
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
  source: Line;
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
  basis: Line;
  /** When it was last seen or stated. Null if its kind models it. */
  at: At | null;
}

/** A question you have not answered yet. */
export interface OpenQuestion {
  id: string;
  text: string;
  at: string;
  simulated: boolean;
}

/** An open request or promise between you and the entity. */
export interface Promised {
  id: string;
  way: "you_owe" | "owed_to_you";
  what: string;
  /** The sentence it came from. */
  sentence: string;
  due: string | null;
  source: string;
  at: string;
}

/** A forecast about the entity that has no answer yet. */
export interface Forecasted {
  id: string;
  text: string;
  said:
    | { shape: "outcomes"; p: Percent }
    | { shape: "decimal"; lo: string; hi: string; unit: string }
    | { shape: "number"; lo: number; hi: number; unit: string };
  at: string;
  due: string;
}

interface Counted {
  /** The order the list is in, in words to show beside it. */
  sorted: Text;
  /**
   * All there are, however many `items` has.
   * @minimum 0
   * @TJS-type integer
   */
  total: number;
}

/** One type of what is attached to an entity (issue 165): its total and its first few. */
export type Attached =
  | (Counted & { type: "records"; items: GraphEntity["recent"] })
  | (Counted & { type: "statements"; items: Statement[] })
  | (Counted & {
      type: "links";
      items: Linked[];
      /** The same window after hiding quiet neighbours. Absent when the lists agree. */
      active?: { total: Counted["total"]; items: Linked[] };
    })
  | (Counted & { type: "topics"; items: GraphEntity["topics"] })
  | (Counted & { type: "decisions"; items: OpenQuestion[] })
  | (Counted & { type: "promises"; items: Promised[] })
  | (Counted & { type: "forecasts"; items: Forecasted[] });

/** Words of a report. `passed`: the day in them that was ahead then and is over now. */
export interface Told {
  what: string;
  passed?: string;
}

/** One thing somebody works on, copied from a record. */
export interface WorksOn extends Told {
  /** What they say of it. */
  under?: Told[];
  /** Whom their report names as its owner, when it is somebody else. */
  owner?: string;
  /** The sentence it is part of, when your agent handed it in. */
  quote?: string;
  at: string;
  source: Source;
  /** Your agent handed it in under this ID. You can take it back. */
  draft?: string;
}

/** What records add up to about an entity, as your agent concluded it. The words are its
 * own. `behind` are the words of the records it went by. */
export interface Insight {
  /** Takes it back. */
  id: string;
  about: string;
  name: Text;
  topic: "role" | "focus" | "style" | "cares" | "purpose" | "state" | "risk" | "between";
  /** The topic as a heading of the card it is shown on. */
  label: Text;
  says: Text;
  /** The same for the map. On a line it reads from `about` to `with`, or to you. */
  short: Text;
  /** The other entity. A `between` without one is about you. */
  with?: { id: string; name: Text };
  /** When its newest record is dated. */
  at: string;
  /** It may be out of date. */
  old?: boolean;
  behind: { words: Text; source: Source }[];
}

/** A page, a change or a ticket that a source handed in with its author. */
export interface Made {
  what: Text;
  title: Text;
  /** The repository, the folder or the space it is in. */
  container: Text;
  state: Text;
  link: string | null;
  /** Who made it, on the card of a thing. */
  by?: Text;
  at: string;
  source: Text;
  record: string;
}

export interface Overview extends GraphEntity {
  /** What a person made, or what was made about a thing: the newest few of `total`. */
  work?: {
    /**
     * @minimum 0
     * @TJS-type integer
     */
    total: number;
    items: Made[];
  };
  /** What a directory says of this person. */
  profile?: { text: Text; at: string; source: Text; record: string };
  /** One line on each topic: who or what it is, how it is with you, then with others. */
  knows?: Insight[];
  /** What this person says they are working on. Absent when no recent record says it. */
  doing?: WorksOn[];
  /** What their report gives to you. */
  yours?: WorksOn[];
  identifierFields?: Text[];
  identifiers?: { key: Identifier; since: At }[];
  /** What records said of it that you confirmed, the newest first (issue 184). */
  statuses?: { status: Text; at: At; source: string }[];
  /** Every one its total counts: the most confident first, then what its kind models. */
  statements: Statement[];
  /** Every type, also those with nothing attached. */
  attached: Attached[];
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
  /** The guidance you accepted that applies to this person, and what disagrees (issue 337). */
  guidance?: Guidance;
  /** The days this person writes that they are away, now or soon. */
  away?: Away;
  /** The next meeting with this person, as far ahead as your calendar was read. */
  meets?: Meets;
}

/** Days in a row, both included. */
export type Days = { from: string; until: string };
/** The next meeting that they are in too, with the days they are away when it falls in them. */
export type Meets = { title: string; at: string; away?: Days };

export interface EntityView extends ScreenBase {
  screen: "entity";
  overview?: Overview;
  name: Text;
  initials: Text;
  kind: Text;
  summary: Text;
  /** The line that says what this is, as you gave it. */
  about?: Text;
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
      /** Their own answers to you, once there are enough of them: the chance and the range
       * come from these. `days` is how long an ask had; `median` is in `unit`. */
      counted?: { asks: number; replies: number; days: number; median: number | null } | null;
      unit: string | null;
      range: { param: string; low: number; high: number; best: number; sure: number } | null;
      /** The name of the estimate `range` is for. */
      measure: string | null;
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
