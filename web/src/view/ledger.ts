import type { At, Figure, Line, Panel, Percent, ScreenBase, Text } from "./common";

export interface Tile {
  label: Text;
  value: Text;
  note: Line;
}

export interface Tiles {
  tiles: Tile[];
}

/** What the forecast said, in its answer shape. */
export type Said =
  | { shape: "outcomes"; p: Percent }
  | { shape: "decimal"; lo: Text; hi: Text; unit: Text }
  | { shape: "number"; lo: number; hi: number; unit: Text };

interface RowBase {
  /** Stable across live refreshes, including a correction to an older entry. */
  rowKey?: Text;
  text: Text;
  context?: Text;
  /** `you`: whether you will act on a suggestion, listed apart from forecasts about the world. */
  about?: "you";
  said: Said;
  due: At;
}

export interface OpenRow extends RowBase {
  result: "open";
}

/** A forecast for a choice not taken: closed as void, never scored. */
export interface VoidRow extends RowBase {
  result: "void";
  reason: Text;
}

/** Exact amounts, each a decimal string in `unit`, a currency's code. */
export interface ExactMoney {
  unit: Text;
  outcome: Text;
  score?: Text;
  best?: { name: Text; score: Text };
}

export interface ScoredRow extends RowBase {
  /** `value`: a number question, settled on the value read. */
  result: "yes" | "no" | "silent" | "value";
  outcome: Text;
  outcomeNote?: Line;
  score: Text;
  /** The best baseline's score on the same forecast, and which baseline it is. */
  baseline?: Text;
  /** A forecast of money: the amounts behind `outcome`, `score` and `baseline`, for the
   * screen to write in the currency's format. */
  money?: ExactMoney;
  changed: Text;
  /** A correction that replaced an earlier row in every score. */
  correction?: boolean;
  /** Kept, but no longer scored: replaced by a correction. */
  superseded?: boolean;
}

export type LedgerRow = OpenRow | VoidRow | ScoredRow;

/** Forecast counts, independent of how many correction rows each has. */
export interface ForecastPage {
  /** Newest forecast on this page, counting from the oldest (one-based). */
  through: number;
  total: number;
  size: number;
}

/** Only facts the live server can establish, with no message or identity details. */
export type ForecastGuidance =
  | {
      state: "empty";
      messages: "none" | "unrecognized" | "sent";
      setup: "noPack" | "noRecipient" | "available" | "unknown";
    }
  | { state: "historical" | "awaitingReply" };

export interface Forecasts {
  page?: ForecastPage;
  guidance?: ForecastGuidance;
  rows: LedgerRow[];
}

export interface Bin {
  stated: Percent;
  observed: Percent;
  /**
   * @minimum 0
   * @TJS-type integer
   */
  n: number;
}

export interface CalibrationMonth {
  month: Text;
  count: number;
  error: number;
  brier: number;
  bins: Bin[];
}

export interface CalibrationTrack {
  setup: Text;
  question: Text;
  count: number;
  months: CalibrationMonth[];
}

export interface Reliability {
  tracks?: CalibrationTrack[];
  note: Text;
  bins: Bin[];
  caption: Text;
}

export interface Detection {
  /** Absent until a choice is detected. */
  text?: Line;
}

/** One judged result in twenty, put to you. */
export interface Judge {
  /** Absent when no judged result is waiting for a check. */
  reading?: Text;
  quote?: Text;
  answers: Text[];
  figures: Figure[];
}

/** Your own guesses (issue 257): whether Compare asks them before it shows the shares, and
 * once enough are scored, your mean score beside the simulation's and your past
 * frequency's on the same questions. Scores are as written, lower is closer. */
export interface Guesses {
  on: boolean;
  /**
   * Guesses whose question settled and was scored.
   * @minimum 0
   * @TJS-type integer
   */
  scored: number;
  /**
   * How many scored guesses the side-by-side row needs.
   * @minimum 1
   * @TJS-type integer
   */
  needed: number;
  sideBySide?: { you: Text; simulation: Text; pastFrequency: Text };
}

export interface LedgerView extends ScreenBase {
  screen: "ledger";
  panels: {
    tiles: Panel<Tiles>;
    forecasts: Panel<Forecasts>;
    reliability: Panel<Reliability>;
    detection: Panel<Detection>;
    judge: Panel<Judge>;
    /** Served live only: the switch writes settings.toml. */
    guesses?: Panel<Guesses>;
  };
}
