import type { Figure, Line, Panel, ScreenBase, StateBadge, Text } from "./common";

export interface SourceRow {
  name: Text;
  area?: Text;
  how: Text;
  howNote?: Text;
  /** Scope is per person and per channel. */
  scope: Text;
  records: Text;
  /** How many records had a credential masked at ingest, never the credential. */
  recordsNote?: Text;
  lastSync: Text;
  /** Synced, stale, needs sign-in. A stale or signed-out source says so in words. */
  state: StateBadge;
  stateNote?: Line;
}

export interface SourceList {
  rows: SourceRow[];
  /** Why the records suggest no one: "Each sender wrote once" (issue 332). World lists them. */
  once?: Text;
  /** How many people the records suggest that you have neither added nor ignored. */
  people?: number;
  footnote: Text;
}

/** A sender with records marked as a machine's, or one you overruled (issue #128). */
export interface SenderRow {
  sender: Text;
  /** The records from this sender. */
  records: Text;
  /** Why they are read as a machine's, or your word on the sender. */
  why: Text;
  /** How its records are read now. */
  readsAs: "automated" | "person";
  /** You overruled the marks; undoing it lets them stand. */
  yours: boolean;
}

/** Records a machine sent: kept and citable, skipped by promise finding, person suggestions and reply forecasts. */
export interface AutomatedSenders {
  rows: SenderRow[];
  /** "631 records from 4 senders are read as automated". */
  summary: Text;
  footnote: Text;
}

export interface InboxItem {
  name: Text;
  type: Text;
  /** The receipt: what the app made of it. */
  detail: Text;
  badge: StateBadge;
  /** Live only: the item, for your answers to it. */
  id?: string;
  /** Live only: what it waits for from you. */
  answers?: InboxAnswers;
}

/** A route an item can be placed on (design section 10). */
export type InboxRoute = "record" | "method" | "reference" | "definition";

/** What an inbox item waits for from you (package 6.2). */
export interface InboxAnswers {
  /** The route a model proposed: it is filed there only on your yes. */
  confirm?: InboxRoute;
  /** You may name the route yourself. */
  place?: boolean;
  discard?: boolean;
  /** After transcription you choose whether the audio is kept. The consent note. */
  audio?: Text;
  /** Voices no one has named, with the names the calendar invite suggests. */
  speakers?: SpeakerToName[];
}

export interface SpeakerToName {
  speaker: number;
  /** "speaker 2". */
  label: Text;
  /** Only the people on the invite of a meeting held at the same time: invitees whose address is linked to a person. */
  suggestions: NameSuggestion[];
}

export interface NameSuggestion {
  attendee: Text;
  /** The person the address is linked to. */
  entity: string;
}

export interface Inbox {
  items: InboxItem[];
}

export interface DataHome {
  figures: Figure[];
  /** What "Delete everything" would remove, shown before the second ask. */
  deletes: Text[];
}

export interface NeverRead {
  items: Text[];
}

export interface SourcesView extends ScreenBase {
  screen: "sources";
  panels: {
    sources: Panel<SourceList>;
    automated: Panel<AutomatedSenders>;
    inbox: Panel<Inbox>;
    home: Panel<DataHome>;
    never: Panel<NeverRead>;
  };
}
