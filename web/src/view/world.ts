import type { Grounding, Item, Panel, ScreenBase, StateBadge, Text, Tier } from "./common";
import type { Graph, Lead } from "./map";

/** How a part of a kind is modelled, with its grounding. */
export interface Modelled {
  part: Text;
  grounding: Grounding;
  detail?: Text;
}

export interface Kind {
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
  identifier?: string;
  sources?: string[];
  name: Text;
  kind?: Text;
  detail: Text;
  badge?: StateBadge;
  actions?: Text[];
}

/** A map lead on this machine, with the titles of its records and the links behind it. */
export interface Discovery extends Lead {
  id: Text;
  dependencies?: Text[];
  records: { id: Text; at: Text; kind: Text; source: string; title: string }[];
}

export interface Found {
  leads?: Discovery[];
  items: Proposal[];
  /** Merge proposals: the same thing twice. */
  merges: Proposal[];
  /** Things that fit no kind. */
  unclassified: Proposal[];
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

export interface PendingDraft {
  id: Text;
  input: {
    name: Text;
    sentence: Text;
    mode: InterviewMode;
    kind: string;
    answers: Text[];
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
