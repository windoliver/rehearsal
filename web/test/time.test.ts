// #201: a screen writes every time through one formatter, in the reader's zone.
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { howKnown } from "../src/screens/Connections";
import { ago, date, datedDay, day } from "../src/time";

beforeEach(() => {
  vi.stubEnv("TZ", "America/Los_Angeles");
  vi.useFakeTimers({ now: new Date("2026-12-20T12:00:00Z") });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
});

it("writes a moment, and its day, in the reader's zone", () => {
  expect(date("2026-12-14T21:44:00Z")).toBe("Mon 14 Dec 13:44");
  // Still the evening of the 14th in Los Angeles.
  expect(date("2026-12-15T04:30:00Z")).toBe("Mon 14 Dec 20:30");
  expect(day("2026-12-15T04:30:00Z")).toBe("14 Dec");
});

it("keeps a day with no time on that day in every zone", () => {
  // A due date given as a day is kept until the last second of that day in UTC.
  for (const at of ["2026-12-15", "2026-12-15T23:59:59Z"]) {
    expect(day(at)).toBe("15 Dec");
    expect(date(at)).toBe(day(at));
  }
});

it("says the year only when it is not this one, unless the words are kept", () => {
  expect(day("2026-12-14")).toBe("14 Dec");
  expect(datedDay("2026-12-14")).toBe("14 Dec 2026");
  expect(day("2027-01-02")).toBe("2 Jan 2027");
  expect(date("2027-01-02T20:00:00Z")).toBe("Sat 2 Jan 2027 12:00");
  // New Year's Eve in Los Angeles, the new year in UTC.
  expect(day("2027-01-01T04:30:00Z")).toBe("31 Dec");
});

it("keeps the day you gave a link, and writes when a record or a draft came in the reader's zone", () => {
  expect(howKnown({ known: "confirmed", since: "2026-11-01T00:00:00Z" })).toBe("Confirmed by you · since 1 Nov");
  expect(howKnown({ known: "observed", since: "2026-12-15T04:30:00Z" })).toBe("Seen in records, not confirmed as a relation · since 14 Dec");
  expect(howKnown({ known: "assumed", since: "2026-12-15T04:30:00Z" })).toBe("Assumed, not confirmed · drafted 14 Dec");
});

// #274: how long a session has waited for your answer, in the terminal's words.
it("says how long ago, as the terminal does", () => {
  const now = Date.parse("2026-12-20T12:00:00Z");
  expect(ago("2026-12-20T11:59:30Z", now)).toBe("just now");
  expect(ago("2026-12-20T11:56:00Z", now)).toBe("4 min ago");
  expect(ago("2026-12-20T09:00:00Z", now)).toBe("3 h ago");
  expect(ago("2026-12-19T09:00:00Z", now)).toBe("1 day ago");
  expect(ago("2026-12-14T12:00:00Z", now)).toBe("6 days ago");
});
