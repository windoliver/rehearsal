// The map: one model of every entity, what links them and the groups they fall in,
// whatever pack they come from (issue 172). The server works it out; crates/server/src/map
// says how. The screens draw it and work out no count, cap, order, state or score.
import type { Text } from "./common";

/**
 * @minimum 0
 * @TJS-type integer
 */
type Count = number;

/** How many of each thing a reader shows before it says how many more there are. */
export interface MapCaps {
  results: Count;
  contacts: Count;
  links: Count;
  shared: Count;
  /** Statements about one entity, before the whole list. */
  statements: Count;
  /** Threads, files or links its records name. */
  places: Count;
  /** Rows on a page of its statements, links or records. */
  page: Count;
  records: Count;
  topics: Count;
  /** The most entities on one record that links each pair of them. */
  crowd: Count;
  /** Pairs seen together in `links`. */
  pairs: Count;
}

/** The entities of one kind. */
export interface GraphGroup {
  /** The kind, such as `pack/kind`. */
  id: Text;
  name: Text;
  about: string;
  entities: Count;
  active: Count;
  quiet: Count;
}

export interface Totals {
  /** Records that name it. What the app reads off a record is not another one. */
  records: Count;
  /** Messages from you to it alone, and from it. */
  sent: Count;
  received: Count;
  /** Calendar events. */
  meetings: Count;
  /** Turns it speaks in transcripts. */
  turns: Count;
  links: Count;
  /** Statements on its card: from memory, stated by you, and modelled for its kind. */
  statements: Count;
  /** Open decisions about it. */
  decisions: Count;
  /** Open requests and promises between you and it. */
  promises: Count;
  /** Open forecasts about it. */
  forecasts: Count;
}

export interface GraphNode {
  id: Text;
  name: Text;
  /** The kind without its pack's prefix, as the address of a card has it. */
  kind: Text;
  /** The id of its group. */
  group: Text;
  /** Grid column, from 0. */
  col: Count;
  /** Grid row, from 0. */
  row: Count;
  /** Scored or exact (solid), or assumed and not scored yet (dashed). */
  scored: boolean;
  /** It stays on this machine, by the rule the card applies before an agent reads it. */
  local: boolean;
  /** Active with a record in the last 60 days or something open. */
  state: "active" | "quiet";
  /**
   * How much it matters to what is open now.
   * @minimum 0
   * @maximum 100
   * @TJS-type integer
   */
  score: number;
  totals: Totals;
  /** The day of its last record. Empty if it has none. */
  last: string;
  sources: string[];
  /** The person using the app. */
  you?: boolean;
}

/**
 * How a link is known. You confirmed it, or both ends are on the same records and
 * nothing more is claimed. Only confirmed links reach a simulation.
 */
export type Known = "confirmed" | "observed";

export interface GraphLink {
  from: Text;
  to: Text;
  kind: Text;
  /** The link in words. */
  label: Text;
  known: Known;
  direction: "up" | "down" | null;
  strength: "weak" | "medium" | "strong" | null;
  /** When it began: the date you gave, or the first record with both. */
  since: Text;
  /** Records that name both ends. */
  records: Count;
}

export interface Graph {
  /** Goes up when a name or a meaning here changes. */
  version: 2;
  /** The graph in words, for a screen reader. */
  description: Text;
  /** Where the map opens: the last exchange, or with none the newest record. */
  start: Text | null;
  caps: MapCaps;
  groups: GraphGroup[];
  nodes: GraphNode[];
  /** Every confirmed link, then the pairs with the most records together. */
  links: GraphLink[];
  /** The other pairs seen together. The card of each end still lists them. */
  unlisted: Count;
  /** Those you exchange messages with, most messages first. */
  contacts: Text[];
}

/** What a kind declares about an entity, with what its records say. */
export interface Details {
  about: string;
  /** Those its kind's behaviours read, then the rest by name. */
  attributes: {
    name: Text;
    about: string;
    unit: Text | null;
    value: string | null;
    known: "observed" | "stated" | "unknown";
  }[];
  /** Most often first, then those no record shows yet. */
  events: { kind: Text; name: Text; about: string; count: Count; last: string }[];
}

/** A link of one entity, from its side. */
export interface Linked extends Omit<GraphLink, "from" | "to" | "kind"> {
  /** The other end. */
  id: Text;
  name: Text;
  kind: Text;
  /** What kind of link it is. */
  relation: Text;
  incoming: boolean;
}

/** The newest few, and how many there are. Text from a record: the app opens none. */
export interface Named {
  total: Count;
  items: { name: Text; at: Text; source: string; records: Count }[];
}

/** Where to read more about an entity. */
export interface Places {
  threads: Named;
  files: Named;
  links: Named;
}

/** One entity's part of the map. */
export interface GraphEntity {
  node: GraphNode;
  details: Details;
  /** Seen together first, then the links you confirmed. */
  links: Linked[];
  recent: { at: string; direction: string; source: string; title: string; body: string }[];
  topics: { name: string; count: number }[];
  /** The threads, files and links its records name. */
  places: Places;
  observation?: { when: string; then: string };
}

/** One page of an entity's records, newest first. */
export interface RecordPage {
  total: Count;
  /** From 1. */
  page: Count;
  pages: Count;
  items: GraphEntity["recent"];
}
