// What a screen says in words, on views the browser tests do not reach.
import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { type Answer, PastEvidence } from "../src/screens/decision/Conversation";
import { NoteSources } from "../src/screens/decision/StatusNote";
import { Items, Review } from "../src/screens/decision/Today";
import { gapWords } from "../src/screens/decision/shared";
import { answersYou } from "../src/screens/Connections";
import { contextSummary, personSummary } from "../src/screens/Insights";

const ask = {
  id: "ai-1", what: "Send the plan.", sentence: "Send the plan.", late: false, at_risk: false, confidence: 1,
  unnamed_speaker: false, source: "mail", owner: { kind: "you" }, to: { kind: "person", handle: "maya@example.org" },
  found_at: "2026-12-08T12:00:00Z", review_at: "2026-12-22T12:00:00Z",
};

// An ask with no date showed when the app would review it, never when it was made.
test("an open ask with no date says since when it is open", () => {
  const text = renderToStaticMarkup(<Items items={[ask]} subjects={{}} />).replace(/<[^>]+>/g, " ");
  expect(text).toMatch(/Since .*8/);
  expect(text).not.toContain("Review");
});

// A weekly review with nothing in it took three headings and said "None this week" twice.
test("an empty weekly review is one line, and one with a forecast keeps its order", () => {
  const read = (forecast: Parameters<typeof Review>[0]["review"]["forecast"]) =>
    renderToStaticMarkup(<Review review={{ forecast, happened: [] }} />);
  expect(read([])).not.toContain("<h3");
  expect(read([])).toContain("No forecast was made or settled this week");
  const full = read([{ subject: "Maya", question: "people/replies_within-v1", said: "0.5" }]);
  expect(full.match(/<h3/g)).toHaveLength(3);
});

test("how often someone writes back is said in counts, with a time only when enough replies have one", () => {
  const said = (counted: object | null) =>
    answersYou({ modelled: [{ part: "people/replied", grounding: "assumed", method: { counted, unit: "hours" } }] } as never);
  expect(said({ asks: 19, replies: 18, days: 2, median: 0.54 })).toBe(
    "They wrote back within 2 days after 18 of the 19 messages you sent only to them, half of those within 32 minutes.",
  );
  expect(said({ asks: 3, replies: 2, days: 2, median: null })).toBe("They wrote back within 2 days after 2 of the 3 messages you sent only to them.");
  // Too few to say anything of them: the figure in use is the pack's.
  expect(said(null)).toBeUndefined();
});

// Issue 323: "1 points". Each other gap keeps the plural.
test("a gap of one point reads as one point", () => {
  expect([0.01, 0.02, 0, 0.4896].map(gapWords)).toEqual(["1 point", "2 points", "0 points", "49 points"]);
});

// "When did Maya last reply?" was answered with a list of what the card holds.
test("asking when someone last wrote is answered with the day and their message", () => {
  const line = { record: "r1", at: "2026-12-14T12:00:00Z", source: "mail", from: "maya@example.org", text: "I read section two." };
  const answer = { question: "When did Maya last reply?", as_of: "2026-12-22T12:00:00Z", answer: "", rows: [], words: [line], last: line.at };
  const text = renderToStaticMarkup(<PastEvidence answer={answer as unknown as Answer} name="Maya" />).replace(/<[^>]+>/g, " ");
  expect(text).toMatch(/Maya last wrote on .*14/);
  expect(text).toContain("I read section two.");
});

// Thirteen open asks filled Today. The server puts the soonest due first, so those stay.
test("Today shows five open asks and offers the rest", () => {
  const asks = [1, 2, 3, 4, 5, 6, 7].map((n) => ({ ...ask, id: "ai-" + n, what: "Ask " + n + "." }));
  const html = renderToStaticMarkup(<Items items={asks} subjects={{}} />);
  expect(html.match(/<li/g)).toHaveLength(5);
  expect(html).toContain("Show all 7");
  expect(renderToStaticMarkup(<Items items={asks.slice(0, 5)} subjects={{}} />)).not.toContain("Show all");
});

// An answer listed every message that bears on it, eleven at once.
test("an answer shows its newest three messages and folds the rest", () => {
  const words = [1, 2, 3, 4, 5].map((n) => ({ record: "r" + n, at: `2026-12-0${n}T12:00:00Z`, source: "mail", from: "maya@example.org", text: "Note " + n }));
  const answer = { question: "What about the survey?", as_of: "2026-12-22T12:00:00Z", answer: "", rows: [], words };
  const [shown, folded] = renderToStaticMarkup(<PastEvidence answer={answer as unknown as Answer} name="Maya" />).split("2 more messages");
  expect(shown.match(/Note \d/g)).toEqual(["Note 5", "Note 4", "Note 3"]);
  expect(folded.match(/Note \d/g)).toEqual(["Note 2", "Note 1"]);
});

// "What we know" on a project's card read "Described", the app's note of your own question.
test("a project's card leads with what a source said, not with a decision you described", () => {
  const at = "2026-12-14T12:00:00Z";
  const mine = { at, title: "Described", body: "Should I ask Maya?", direction: "Event", source: "you, in the app" };
  const said = { at, title: "River survey", body: "I left notes on section one.", direction: "Message", source: "mail" };
  const know = (recent: object[]) =>
    contextSummary({ kind: "project", modelled: [], overview: { links: [], recent } } as unknown as Parameters<typeof contextSummary>[0], "understand").fact;
  expect(know([mine, said])).toBe("I left notes on section one.");
  expect(know([mine])).toBe("No recent source excerpt on this card.");
});

// Twelve source lines sat under the draft of a busy week.
test("a status note folds its sources when there are more than three", () => {
  const note = (n: number) => renderToStaticMarkup(<NoteSources sources={Array.from({ length: n }, () => null)} />);
  expect(note(0)).toBe("");
  expect(note(3)).not.toContain("<details");
  expect(note(4)).toMatch(/^<details class="src"><summary>4 sources<\/summary>/);
});

// A weekly report to a long list stood as what we know of the one who sent it.
const personCard = (recent: { body: string; crowd?: boolean }[], sent = 0) =>
  ({ overview: { node: { totals: { sent, received: recent.length } }, recent: recent.map((r) => ({ at: "2026-12-14T12:00:00Z", title: "", direction: "Received", source: "mail", ...r })) } }) as unknown as Parameters<typeof personSummary>[0];
test("a card quotes what someone wrote to you before a report they sent to many", () => {
  const said = (...recent: { body: string; crowd?: boolean }[]) => personSummary(personCard(recent), "understand").fact;
  const report = { body: "Five things this week.", crowd: true };
  expect(said(report, { body: "The map is on your desk." })).toBe("The map is on your desk.");
  expect(said(report)).toBe("Five things this week.");
});

// "What we know" of a colleague read "刚到", their newest message: "just arrived".
test("a card passes over words that tell nothing by themselves, and else counts the messages", () => {
  const known = (...bodies: string[]) => personSummary(personCard(bodies.map((body) => ({ body })), 3), "understand");
  expect(known("On my way", "The map is on your desk.").fact).toBe("The map is on your desk.");
  expect(known("好啊", "河边的水位今天又升了一点").fact).toBe("河边的水位今天又升了一点");
  expect(known("收到", ":wave:")).toMatchObject({ fact: "5 messages between you.", quoted: false });
  expect(personSummary(personCard([]), "understand").fact).toBe("");
});

// "Yes. Please go ahead." was shown as a request to check before the next task.
test("a card does not call a bare approval a request", () => {
  const card = (body: string) => personSummary(personCard([{ body }]), "understand");
  expect(card("Yes. Please go ahead.").fact).toBe("Yes. Please go ahead.");
  expect(card("Yes. Please go ahead.").suggestion).not.toContain("request");
  const asked = card("Thanks. Please go ahead and send the invoice.");
  expect(asked.fact).toBe("Please go ahead and send the invoice.");
  expect(asked.suggestion).toContain("Treat this as a request");
});
