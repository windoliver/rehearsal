// #201: a screen writes every time through one formatter, in the reader's zone.
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { date, datedDay, day } from "../src/app/time";

beforeEach(() => {
  vi.stubEnv("TZ", "America/Los_Angeles");
  vi.useFakeTimers({ now: new Date("2026-12-20T12:00:00Z") });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
});

it("writes a moment, and its day, in the reader's zone", () => {
  expect(date("2026-12-14T21:44:00Z")).toMatch(/14\D.*\b(1|13):44/);
  // Still the evening of the 14th in Los Angeles.
  expect(date("2026-12-15T04:30:00Z")).toMatch(/14\D.*\b(8|20):30/);
  expect(day("2026-12-15T04:30:00Z")).toMatch(/\b14\b/);
});

it("keeps a day with no time on that day in every zone", () => {
  // A due date given as a day is kept until the last second of that day in UTC.
  for (const at of ["2026-12-15", "2026-12-15T23:59:59Z"]) {
    expect(day(at)).toMatch(/\b15\b/);
    expect(date(at)).toBe(day(at));
  }
});

it("says the year only when it is not this one, unless the words are kept", () => {
  expect(day("2026-12-14")).not.toContain("2026");
  expect(datedDay("2026-12-14")).toContain("2026");
  expect(day("2027-01-02")).toContain("2027");
  // New Year's Eve in Los Angeles, the new year in UTC.
  expect(day("2027-01-01T04:30:00Z")).not.toContain("2027");
});
