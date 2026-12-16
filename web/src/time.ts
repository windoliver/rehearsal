// The one place a screen writes a time: on the reader's clock, in the same style as the
// terminal's `format::moment`. The server sends the time itself (`At` in view/common.ts),
// never words for it.
import type { At, Line } from "./view";

/** A day with no time is the same day in every zone. A due date given as a day is kept
 * until the last second of that day in UTC. */
const dayOnly = (at: At) => at.length === 10 || at.endsWith("T23:59:59Z");

function write(at: At, { clock = false, year = false }) {
  const d = new Date(at);
  if (!Number.isFinite(d.getTime())) return at;
  const whole = dayOnly(at);
  const part = (options: Intl.DateTimeFormatOptions) =>
    d.toLocaleDateString("en", { ...options, timeZone: whole ? "UTC" : undefined });
  const on = part({ day: "numeric" }) + " " + part({ month: "short" });
  const its = part({ year: "numeric" });
  const dated = year || its !== String(new Date().getFullYear()) ? on + " " + its : on;
  return clock && !whole ? part({ weekday: "short" }) + " " + dated + " " + d.toTimeString().slice(0, 5) : dated;
}

/** A date and time, such as `Mon 14 Dec 13:44`. The year is said only when it is not this year. */
export const date = (at: At) => write(at, { clock: true });

/** The day alone, such as `14 Dec`, where a line has no room for the time. */
export const day = (at: At) => write(at, {});

/** The day with its year, for words that are kept and read in a later year. */
export const datedDay = (at: At) => write(at, { year: true });

/** How long ago, such as `just now`, `4 min ago`, `3 h ago` or `6 days ago`, in the words
 * the terminal uses (`format::ago`). */
export function ago(at: At, now = Date.now()) {
  const s = Math.floor((now - new Date(at).getTime()) / 1000);
  if (!Number.isFinite(s)) return at;
  if (s < 60) return "just now";
  if (s < 3_600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86_400) return `${Math.floor(s / 3_600)} h ago`;
  if (s < 2 * 86_400) return "1 day ago";
  return `${Math.floor(s / 86_400)} days ago`;
}

/** Words and their times as one string, where a screen takes text and no elements. */
export const plain = (line: Line) =>
  typeof line === "string"
    ? line
    : line.map((part) => (typeof part === "string" ? part : "quote" in part ? part.quote : "at" in part ? date(part.at) : day(part.on))).join("");
