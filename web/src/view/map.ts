// The map: one model of every entity, what links them and the groups they fall in,
// whatever pack they come from (issue 172). The server works it out; crates/server/src/map
// says how. The screens draw it and work out no count, cap, order, state or score.
import type { At, Panel, Text } from "./common";
import type { Insight } from "./entity";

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
  /** Rows on a page of anything attached to it. */
  page: Count;
  records: Count;
  topics: Count;
  /** Entities drawn in a group before "show all". */
  group: Count;
  /** Entities of other groups drawn at its edge. */
  outside: Count;
  /** Of each type of what is attached to an expanded entity. */
  attached: Count;
  /** The most entities on one record, or with one thing in common, that links each pair of them. */
  crowd: Count;
  /** Pairs seen in records in `links`. */
  pairs: Count;
}

/** The entities of one kind, or of the kinds a pack puts in one group. */
export interface GraphGroup {
  /** The kind, such as `pack/kind`, or the name a pack gives the group. */
  id: Text;
  name: Text;
  about: string;
  /** The kinds inside, as a filter names them. */
  kinds: Text[];
  entities: Count;
  active: Count;
  quiet: Count;
  /**
   * Its entities by place. The first `caps.group` are the active ones that matter most. A
   * new one takes the next place, or that of the one it replaces there, so no other moves.
   */
  inside: Text[];
  /** The entities of other groups with a link into this one, placed the same way. */
  outside: Text[];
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
  /** The names of what was merged into it. A search finds it by these too. */
  also?: Text[];
  /** The kind without its pack's prefix, as the address of a card has it. */
  kind: Text;
  /** The id of its group. */
  group: Text;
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
  /** Its place among them all by that score, from 1. */
  place: Count;
  totals: Totals;
  /** When its last record is dated (`At`), as of the app's clock. Empty if it has none yet. */
  last: string;
  /** When you last exchanged something with it (`At`). Left out if you have not. */
  exchanged?: string;
  /**
   * When its quiet counts from (`At`): its last record or, with none yet, when you added it
   * or last changed it. A quiet entity is quiet since then.
   */
  since: string;
  sources: string[];
  /** The person using the app. */
  you?: boolean;
}

/**
 * How a link is known. You confirmed it, or both ends are on the same records or their
 * records hold the same thing, and nothing more is claimed, or it is a draft you have
 * neither confirmed nor ignored. Only confirmed links reach a simulation.
 */
export type Known = "confirmed" | "observed" | "assumed";

/** How strong you said a link is. */
export type Strength = "weak" | "medium" | "strong";

/** What other records of two entities both hold: a file, a link address, a channel or a meeting series. */
export interface Common {
  /** In words: "same channel in 3 records". */
  label: Text;
  /** The records that hold it, without those that name both. */
  records: Count;
}

export interface GraphLink {
  from: Text;
  to: Text;
  kind: Text;
  /** The link in words. */
  label: Text;
  /** What a link of this kind means. */
  about: string;
  known: Known;
  direction: "up" | "down" | null;
  strength: Strength | null;
  /** When it began: the time you gave, the first record with both, when both were first on
   * what they have in common, or when you drafted it. */
  since: Text;
  /** Records that name both ends. */
  records: Count;
  /** What those are about: each subject or chat once. */
  topics: Count;
  /** The same in words: "3 shared topics". */
  together: Text | null;
  /** They all went to more people than `caps.crowd`, which says little about these two. */
  crowd: boolean;
  /** With no record that names both, this is what links them. */
  common: Common | null;
  /** What says most of the two, by name: of what both are on, the subject or chat with the
   * fewest others or, with none, what the two have in common. */
  on: Text | null;
  /** The filters in the address keep it. Without any, every link is drawn. */
  drawn: boolean;
}

/** How the score works: what it counts and what it does not say. The server writes it. */
export interface Importance {
  about: Text;
  signals: {
    counts: Text;
    /** The most it adds to the score. */
    worth: Count;
    /** What it takes to add all of that. */
    full: Text;
  }[];
  limits: Text[];
}

export interface Graph {
  /** Goes up when a name or a meaning here changes. */
  version: 9;
  /** The groups in words, for a screen reader. */
  description: Text;
  /** Prefer active entities, then the last exchange, then the newest record. */
  start: Text | null;
  caps: MapCaps;
  importance: Importance;
  /** The one that had an entity first comes first, so a new group takes the next place. */
  groups: GraphGroup[];
  nodes: GraphNode[];
  /** Every confirmed link, then every assumed one, then the pairs with the most topics together, then those with the most in common. */
  links: GraphLink[];
  /** The kinds of link there are, for a filter to name. */
  relations: Text[];
  /** Links the filters in the address leave undrawn, in `links` or not. */
  hidden: Count;
  /** The other pairs seen in records. The card of each end still lists them. */
  unlisted: Count;
  /** Those you exchange messages with, most messages first. */
  contacts: Text[];
  /** What your agent concluded of the entities and of how two of them relate. */
  knows?: Insight[];
}

/** What a kind declares about an entity, with what its records say. */
export interface Details {
  about: string;
  /** Those its pack says lead, those its kind's behaviours read, then the rest by name. */
  attributes: {
    name: Text;
    about: string;
    unit: Text | null;
    value: string | null;
    known: "observed" | "stated" | "unknown";
    /** It is counted from events that are `read`. */
    read?: boolean;
  }[];
  /** Most often first, then those no record shows yet. `read`: the app read each of these
   * off a record, so `totals` has told of that record. */
  events: { kind: Text; name: Text; about: string; count: Count; last: string; read?: boolean }[];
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
export interface PlaceList {
  total: Count;
  items: { name: Text; at: At; source: string; records: Count }[];
}

/** Where to read more about an entity. */
export interface Places {
  threads: PlaceList;
  files: PlaceList;
  links: PlaceList;
}

interface RecordExcerpt {
  at: At;
  direction: string;
  /** Who wrote it, in a list that says so. A row for several has each of them once. */
  by?: Text[];
  /** How many records a row stands for, when that is more than one. */
  records?: Count;
  source: string;
  title: string;
  body: string;
  /** It went to more than `caps.crowd` people, so its words are not said to you. */
  crowd?: boolean;
}

/** One entity's part of the map. */
export interface GraphEntity {
  node: GraphNode;
  /** Why it ranks where it does, in counts: "3 of 40. 2 outgoing links." */
  why: Text;
  details: Details;
  /** Those waiting for you first, then those seen together, then the links you confirmed, then those with only something in common. */
  links: Linked[];
  recent: RecordExcerpt[];
  /** The newest message between you, which can be older than all of those. */
  last_message?: RecordExcerpt;
  topics: { name: string; count: number }[];
  /** The threads, files and links its records name. */
  places: Places;
  /** A reply in the same thread as a message you sent at `sent`. */
  observation?: { sent: At; then: string };
}

/** One page of an entity's records, newest first. */
export interface RecordPage {
  total: Count;
  /** From 1. */
  page: Count;
  pages: Count;
  items: GraphEntity["recent"];
}

/** An entity by name, where an answer points to it. */
export interface Named {
  id: Text;
  name: Text;
  kind: Text;
}

/** The topics a search of the map finds, and how many there are. */
export interface FoundTopics {
  /** The words asked for. */
  words: string;
  total: Count;
  /** Each at the entity with most of its records, and how many those are. */
  items: { name: Text; records: Count; entity: Named }[];
}

/** An entity as a row of an answer. */
export interface FoundEntity extends Named, Pick<GraphNode, "group" | "state" | "last" | "score" | "totals"> {
  /** Its place among every entity, from 1. */
  place: Count;
  /** Why it ranks there, in counts. */
  why: Text;
  /** What held the words asked for. */
  matched_on: ("name" | "kind" | "topic" | "statement")[];
}

/** A link with both its ends. */
export interface Tie extends Omit<GraphLink, "from" | "to" | "kind" | "drawn" | "on" | "topics" | "together" | "crowd"> {
  from: Named;
  to: Named;
  /** What kind of link it is. */
  relation: Text;
}

/** Worth a look, and not a fact. */
export interface Lead {
  lead: "missing_link" | "not_in_world" | "much_depends" | "should_talk";
  entities: Named[];
  /** What is not in World yet, in the words of the records. */
  name: Text | null;
  count: Count;
  why: Text;
  /** The newest statement about what much depends on. Null for another lead, or with none. */
  said: At | null;
  /** The newest records behind it. */
  records: { id: Text; at: At; kind: Text; source: string }[];
}

/** Open asks in either direction, with the time of the last exchange if known. */
export interface BothWays {
  entity: Named;
  you_owe: Count;
  owed_to_you: Count;
  last_exchange: string;
  /** You are waiting on them and they have no open ask of you. */
  one_way: boolean;
}

/** Someone on records with the same intermediary. */
export interface SharedWith {
  entity: Named;
  count: Count;
  records: Lead["records"];
}

/** A lead. Count distinct pairs who share no record, with examples from each side. */
export interface Passage {
  via: Named;
  count: Count;
  pairs: [SharedWith, SharedWith][];
}

/**
 * The answer to a question about the map (issue 173). The CLI and the agent tools get the
 * same one, without what is kept on this machine.
 */
export interface MapAnswer {
  /** The version of the model it was read from. */
  version: 9;
  ask: "find" | "about" | "links" | "path" | "top" | "quiet" | "leads" | "both_ways" | "passes_through";
  /** The question and its filters, in words. */
  asked: Text;
  /** How many match, listed here or not. For `about`, how many links it has. */
  matched: Count;
  /** Those kept on this machine. The address shows them. */
  withheld: Count;
  /** The entity asked about. */
  entity: FoundEntity | null;
  about: {
    summary: string;
    details: Details;
    /** The key ones. `totals.statements` counts them all. */
    statements: {
      text: Text;
      /** From records, stated by you, or modelled for every entity of its kind. */
      known: "inferred" | "stated" | "modelled";
      /** It waits for more evidence. */
      candidate: boolean;
      /** Records behind it. */
      records: Count;
      last: string;
    }[];
  } | null;
  entities: FoundEntity[];
  links: Tie[];
  /** Each chain of links in order, from the first entity to the second. */
  paths: Tie[][];
  leads: Lead[];
  both_ways: BothWays[];
  passes_through: Passage[];
  /** The entities a name may mean, when it names no entity or more than one. */
  candidates: Named[];
  /** What a reader should know that the rows do not say. */
  note: Text | null;
  /** The same answer on the map. */
  address: Text;
}

/** What `/view/map` sends the screen. */
export type MapView = Panel<MapAnswer>;
