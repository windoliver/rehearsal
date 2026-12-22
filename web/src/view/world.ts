import type { At, Grounding, Item, Panel, ScreenBase, StateBadge, Text, Tier } from "./common";
import type { Graph, Lead } from "./map";

/** How a part of a kind is modelled, with its grounding. */
export interface Modelled {
  part: Text;
  grounding: Grounding;
  detail?: Text;
}

export interface Identifier {
  field: Text;
  value: Text;
  source: Text;
  account_id?: string;
}

export interface IdentifierSuggestion extends Identifier {
  id: Text;
  count: number;
  /** What a thread is about: the subject of its newest record. */
  about?: Text;
}

export interface Kind {
  identifierFields?: Text[];
  about?: string;
  attributes?: Array<{ label: string; value: string }>;
  notes?: Text[];
  name: Text;
  /**
   * @minimum 0
   * @TJS-type integer
   */
  count: number;
  modelled: Modelled[];
  badge: StateBadge;
}

export interface Kinds {
  items: Kind[];
}

export interface Proposal {
  id?: Text;
  /** Identifies the version shown in a review of one kind. */
  review?: string;
  identifier?: string;
  sources?: string[];
  name: Text;
  kind?: Text;
  detail: Text;
  badge?: StateBadge;
  actions?: Text[];
}

/** A lead the map counts (issue 170). Its `id` opens its records, and Ignore takes it. */
export interface FoundLead extends Lead {
  id: Text;
}

export interface LeadList {
  /**
   * @minimum 0
   * @TJS-type integer
   */
  total: number;
  /**
   * How many to draw before "Show all".
   * @minimum 1
   * @TJS-type integer
   */
  first: number;
  /** The most important ones first. */
  items: FoundLead[];
}

/** A thing that two or more records name, drafted by an agent or a model (issue 184). */
export interface DraftedThing {
  id: Text;
  name: Text;
  kind: Text;
  /** In the words of one of its records. */
  summary: Text;
  /**
   * The records behind it.
   * @minimum 2
   * @TJS-type integer
   */
  count: number;
  /** Adding it ties these to it. */
  identifiers: Identifier[];
}

/** What a record said of an entity on its day, for you to confirm (issue 184). */
export interface SaidStatus {
  id: Text;
  entity: Text;
  name: Text;
  status: Text;
  at: At;
  quote: Text;
  source: string;
}

/** Senders who wrote once, when that leaves no one to suggest (issue 332). */
export interface Once {
  /** "Each sender wrote once". */
  why: Text;
  items: Proposal[];
}

export interface Found {
  things?: DraftedThing[];
  statuses?: SaidStatus[];
  identifiers?: IdentifierSuggestion[];
  targets?: Record<string, Text[]>;
  items: Proposal[];
  once?: Once;
  /** One-way addresses are decided on individually. */
  held?: Proposal[];
  /** The same thing twice: merge proposals, and names that are alike. */
  merges: Proposal[];
  /** Things that fit no kind. */
  unclassified: Proposal[];
  /** Recurring names are in `items`, so `not_in_world` has the subjects and files. */
  leads: Record<Lead["lead"], LeadList>;
}

export interface Pack {
  name: Text;
  version?: Text;
  /** What the pack defines, and whether it is data only or carries code. */
  detail: Text;
  tier: Tier;
  tierName: Text;
}

export interface Packs {
  items: Pack[];
}

export interface IntakeMessage {
  from: "you" | "app";
  meta?: Text;
  text: Text;
}

export interface DraftRow {
  term: Text;
  value: Text;
  tag?: Text;
  grounding?: Grounding;
  sub?: Text;
}

export type InterviewMode = "thing" | "kind" | "number" | "person" | "link";

/** Two names that may be one thing, with the choices you have. */
export interface Alike {
  id: Text;
  draft?: Text;
  entity: Text;
  name: Text;
  other: Text;
  other_name: Text;
  why: Text;
  detail: Text;
  actions: Text[];
}

export interface PendingDraft {
  id: Text;
  /** The entities this draft may already be. It waits for a choice on each. */
  alike?: Alike[];
  input: {
    name: Text;
    sentence: Text;
    mode: InterviewMode;
    kind: string;
    answers: Text[];
    identifiers?: Identifier[];
    from: string;
    to: string;
  };
  count: number;
  unclassified: boolean;
  sources: string[];
}

export interface Intake {
  folder?: Text;
  prompts?: Record<InterviewMode, Text[]>;
  pending?: PendingDraft[];
  messages: IntakeMessage[];
  /** The draft shown before anything is saved. */
  draft: DraftRow[];
  footnote: Text;
}

export interface Method {
  name: Text;
  source: Text;
  detail: Text;
  badge: StateBadge;
}

export interface Methods {
  items: Method[];
  /** Playbook lessons with their helped and harmed counts. */
  playbook: Item[];
}

export interface WorldView extends ScreenBase {
  screen: "world";
  summary: Text;
  panels: {
    graph: Panel<Graph>;
    kinds: Panel<Kinds>;
    found: Panel<Found>;
    packs: Panel<Packs>;
    intake: Panel<Intake>;
    methods: Panel<Methods>;
  };
}
