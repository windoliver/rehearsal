// Shared shapes for the view models. Each screen reads one JSON document (design
// section 09, "View model"); its JSON Schema is generated from these types by
// `npm run schema` into web/schema/.

/**
 * Text shown to the person. Never empty.
 * @minLength 1
 */
export type Text = string;

/**
 * When something happened, in UTC, or the day alone if that is all that is known. The
 * server sends this and never words for it: the screen writes it in the reader's zone.
 * @pattern ^\d{4}-\d{2}-\d{2}(T\d{2}:\d{2}:\d{2}Z)?$
 */
export type At = string;

/** Text with quoted evidence and times inline: plain runs, quotes from a record and times. */
export type Rich = Array<Text | Quote | Moment | Day>;

export interface Quote {
  /** The words as they appear in the record, without quotation marks. */
  quote: Text;
}

/** A time inside a text, written with its time of day. */
export interface Moment {
  at: At;
}

/** A time inside a text, of which only the day is written. */
export interface Day {
  on: At;
}

/** Text that may have a time or a quote inside it. */
export type Line = Text | Rich;

/** The tone of a state badge. The badge always carries its words as well. */
export type Tone = "neutral" | "good" | "warn" | "serious" | "crit";

/** A state badge: a word or two, with a tone. */
export interface StateBadge {
  text: Line;
  tone: Tone;
}

/** The closed list of groundings (design section 03). */
export type Grounding = "observed" | "rule" | "fitted" | "voice" | "assumed";

/** A pack's tier (design section 03, "What a pack is"). */
export type Tier = 1 | 2 | 3 | 4;

/** Which series colour a choice takes. Every place that uses it also names the choice. */
export type Series = 1 | 2 | 3 | 4;

/**
 * A share in percent.
 * @minimum 0
 * @maximum 100
 */
export type Percent = number;

/** A panel that is still being filled. */
export interface Loading {
  status: "loading";
}

/** A panel whose data could not be read. The error says what failed, in words. */
export interface Failed {
  status: "failed";
  error: Text;
}

/** Data that is partial or stale says so in words. */
export interface Caveat {
  kind: "partial" | "stale";
  text: Text;
}

/** A panel with its data. Empty data renders the panel's empty state. */
export interface Ready<T> {
  status: "ready";
  caveat?: Caveat;
  data: T;
}

/** Every panel is in one of four states: filled or empty (ready), loading, failed. */
export type Panel<T> = Loading | Failed | Ready<T>;

/** One line of settings.toml that governs a screen. */
export interface SettingLine {
  /** The dotted key, such as advisor.daily_limit. */
  key: Text;
  /**
   * The line number in settings.toml, counted from 1.
   * @minimum 1
   * @TJS-type integer
   */
  line: number;
  /** The value as written in the file. */
  value: Text;
}

export interface Person {
  /**
   * @minLength 1
   * @maxLength 3
   */
  initials: string;
  name: Text;
}

/** A button. `href` makes it a link to another screen. */
export interface Action {
  label: Text;
  href?: Text;
  primary?: boolean;
}

/** One entry of a plain list: a bold line and the detail under it. */
export interface Item {
  title: Line;
  detail?: Rich;
  /** Marked as late or ranked down. The detail says which, in words. */
  late?: boolean;
}

/** A measured or stated figure: a label and its value. */
export interface Figure {
  label: Text;
  value: Line;
}

/** A person's fidelity: the share of held-out replies whose stance was predicted. */
export interface FidelityRow {
  person: Person;
  /** Predicted share; absent when the person is not tested. */
  share?: Percent;
  /** Always guessing that person's commonest stance. */
  baseline?: Percent;
  /** The figure printed at the end of the row, such as 64% or n/a. */
  value: Text;
  note?: Text;
}

/** A list with a count, such as "Later 2". */
export interface CountedList {
  name: Text;
  /**
   * @minimum 0
   * @TJS-type integer
   */
  count: number;
  note: Text;
  open?: boolean;
  items: Item[];
}

/** The fields every screen's view model carries. */
export interface ScreenBase {
  /** The settings.toml lines that govern this screen. */
  settings: SettingLine[];
}
