// The one place a screen writes a time: in the reader's time zone, in one style. The
// server sends the time itself (`At` in view/common.ts), never words for it.
import type { At } from "../view";

/** A day with no time is the same day in every zone. A due date given as a day is kept
 * until the last second of that day in UTC. */
const dayOnly = (at: At) => at.length === 10 || at.endsWith("T23:59:59Z");

function write(at: At, time: Intl.DateTimeFormatOptions, year = false) {
  const d = new Date(at);
  const whole = dayOnly(at);
  const other = (whole ? d.getUTCFullYear() : d.getFullYear()) !== new Date().getFullYear();
  return d.toLocaleString(undefined, {
    year: year || other ? "numeric" : undefined,
    month: "short",
    day: "numeric",
    ...(whole ? { timeZone: "UTC" } : time),
  });
}

/** A date and time, such as `Dec 14, 1:44 PM`. The year is said only when it is not this year. */
export const date = (at: At) => write(at, { hour: "numeric", minute: "2-digit" });

/** The day alone, such as `Dec 14`, where a line has no room for the time. */
export const day = (at: At) => write(at, {});

/** The day with its year, for words that are kept and read in a later year. */
export const datedDay = (at: At) => write(at, {}, true);
