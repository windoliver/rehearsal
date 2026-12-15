import { expect, it } from "vitest";
import type { Comparison } from "../src/screens/decision/Compare";
import type { LedgerRow } from "../src/view";
import { comparisonStory, formatSaid, ledgerStory, planFor, resolvePlan } from "../src/stage/story";
import { date } from "../src/time";

const choices = ["person_send_now", "person_ask_them", "person_do_nothing"].map((name, i) => ({
  choice: "people/" + name,
  about: ["Send now", "Ask first", "Wait"][i],
  why: "",
  role: "",
  opens: [],
  not_forecast: [],
}));
const example: Comparison = {
  id: "s1",
  job: "run-a",
  text: "Ask about a review?",
  subject: "maya",
  subjectName: "Maya",
  canRehearse: true,
  open: true,
  settings: [],
  methods: [],
  choices,
  basis: { classes: ["assumed"], sharedReply: true },
  verdict: { shown: "held_back", why: "No history" },
  progress: { state: "done", partial: false, runs: { done: 120, asked: 120, failed: 0, stopped_early: false } },
  shown: {
    lead: { question: "people/replies_within-v1", outcome: "yes" },
    unread: [],
    choices: choices.map(({ choice }, i) => ({
      choice,
      lead: { share: i === 2 ? 0 : 0.45, low: 0, high: 0.55 },
      questions: [],
      failed: 0,
      asked: 40,
      done: 40,
      seeds_done: [7],
      paths: { groups: [] },
    })),
  },
};
const row: LedgerRow = {
  rowKey: "s1",
  text: "A reply?",
  due: "2026-12-16T23:47:00Z",
  said: { shape: "outcomes", p: 45 },
  result: "yes",
  outcome: "Yes, 2 h",
  score: "0.30",
  changed: "none",
};

it("a plan references one run, rejects forged facts and keeps a held recommendation intact", async () => {
  const story = comparisonStory(example)!;
  const plan = await planFor(story);
  expect(story.scenes.map((s) => s.kind)).toEqual([
    "record",
    "options",
    "rehearsal",
    "comparison",
    "assumption",
    "choice",
  ]);
  expect(story.scenes.at(-1)?.title).toBe("Recommendation held back");
  expect(story.scenes.at(-1)?.caption).toContain("No history");
  expect(story.scenes[3].bars?.map((b) => b.share)).toEqual([0.45, 0.45, 0]);
  expect(JSON.stringify(plan)).not.toMatch(/Maya|No history|0\.45/);
  for (const bad of [
    null,
    {},
    { ...plan, caption: "invented" },
    { ...plan, scenes: ["real", "score"] },
    { ...plan, skin: "custom.css" },
    { ...plan, scenes: plan.scenes.slice(0, -1) },
    { ...plan, choice: "other" },
  ]) {
    expect(() => resolvePlan(story, plan, bad)).toThrow();
  }
  const other = comparisonStory({ ...example, job: "run-b" })!;
  expect(() => resolvePlan(other, { ...plan, revision: "different" }, plan)).toThrow();
  expect((await planFor(other)).revision).not.toEqual(plan.revision);
  expect(resolvePlan(story, plan, { ...plan, skin: "office" }).scenes).toEqual(story.scenes);
});
it("a stale or partial result cannot acquire a pick, a sender or a real outcome", async () => {
  for (const v of [
    { ...example, withheld: "out of scope" },
    { ...example, progress: { ...example.progress!, partial: true } },
    { ...example, progress: { ...example.progress!, state: "running" } },
    { ...example, shown: undefined },
  ])
    expect(comparisonStory(v)).toBeNull();
  expect(ledgerStory({ ...row, superseded: true })).toBeNull();
  expect(ledgerStory({ text: "test", due: row.due, said: row.said, result: "open" })).toBeNull();
  const s = ledgerStory(row)!;
  expect(s.scenes.map((x) => x.kind)).toEqual(["record", "rehearsal", "real", "score"]);
  expect(s.scenes[0].caption).toBe("Due · " + date(row.due));
  const found = "2026-12-15T04:30:00Z";
  const noted = ledgerStory({ ...row, outcomeNote: ["found ", { at: found }] })!;
  expect(noted.scenes[2].caption).toBe("Yes, 2 h · found " + date(found));
  expect(s.scenes[2].caption).toContain("Yes, 2 h");
  expect(s.scenes[3].title).toContain("0.30");
  expect((await planFor(s)).revision).not.toEqual(
    (await planFor(ledgerStory({ ...row, outcome: "Yes, 15 m", correction: true })!)).revision,
  );
});

it("a tied result explains the tie even if the recorded verdict has not arrived", () => {
  const order = {
    leader: choices[0].choice,
    runner_up: choices[1].choice,
    pairs: 40,
    estimate: 0,
    low: 0,
    high: 0,
    identical: true,
  };
  const story = comparisonStory({
    ...example,
    subjectName: undefined,
    verdict: undefined,
    shown: { ...example.shown!, order },
  })!;
  expect(story.initials).toBe("M");
  expect(story.scenes.at(-1)?.caption).toContain("40 paired runs");
  expect(story.scenes.at(-1)?.caption).not.toContain("tie for first"); // A tie is not a pick.
});

it("a clear simulated lead with no verdict or track record explains why it cannot recommend", () => {
  const order = {
    leader: choices[0].choice,
    runner_up: choices[1].choice,
    pairs: 40,
    estimate: 0.16,
    low: 0.04,
    high: 0.27,
    identical: false,
  };
  const story = comparisonStory({
    ...example,
    verdict: undefined,
    record: { scored: 0, compared: 0, beats_baselines: false },
    shown: { ...example.shown!, order },
  })!;
  expect(story.scenes.at(-1)?.caption).toMatch(/no past results|no scored history/i);
});

// #218. A story opened from a reply-time score said "0.34305 to 17.2167 hours".
it("writes a range of time in words, and any other unit as it was sent", () => {
  const said = { shape: "number" as const, lo: 0.34305, hi: 17.2167 };
  expect(formatSaid({ ...said, unit: "hours" })).toBe("21 minutes to 17 hours 13 minutes");
  expect(formatSaid({ ...said, unit: "litres" })).toBe("0.34305 to 17.2167 litres");
});

it("shows dollar forecasts and scores to cents, keeping exact decimals until display", () => {
  const said = { shape: "decimal" as const, unit: "USD", lo: "6845.3", hi: "6845.30" };
  expect.soft(formatSaid(said)).toBe("$6,845.30");
  expect.soft(formatSaid({ ...said, lo: "-1234.565", hi: "9007199254740993.01" }))
    .toBe("-$1,234.57 to $9,007,199,254,740,993.01");
  const story = ledgerStory({ ...row, said, result: "value", outcome: "6535.15 USD", score: "155.075 USD",
    baseline: "best baseline 32.955 USD (last outcome)" })!;
  expect.soft(story.scenes[2].right).toBe("$6,535.15");
  expect.soft(story.scenes[3].title).toBe("Score · $155.08");
  expect.soft(story.scenes[3].caption).toContain("$32.96");
  expect(formatSaid({ ...said, lo: "1.124", hi: "1.126", unit: "kg" })).toBe("1.124 to 1.126 kg");
});
