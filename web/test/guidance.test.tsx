import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { ReactNode } from "react";
import { NextMeeting } from "../src/screens/Connections";
import { AwayNote, Facts, factWords, type Away, type Fact } from "../src/screens/decision/Facts";
import { ForYou } from "../src/screens/decision/ForYou";
import type { TodayData } from "../src/screens/decision/Today";
import { Closest, Points, inShort, type Point } from "../src/screens/decision/Guidance";
import { counted } from "../src/screens/decision/Library";
import { day } from "../src/time";

const drawn = (node: ReactNode) => renderToStaticMarkup(node);
const words = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();

const METHOD = [
  "Ask what waits for the date.",
  "Give the range.",
  "You can say: Between the 10th and the 20th.",
  "Avoid: Naming the hopeful day.",
].join("\n");
const point = (id: string, more: Partial<Point>): Point => ({
  id, name: "Reply field guide", passage: null, label: "From the text", sources: [],
  title: "", text: "", choices: [], legacy: false, ...more,
});

test("a method is drawn as its steps in order, then the words to use and what to avoid", () => {
  const html = drawn(<Points points={[point("a", { text: METHOD })]} />);
  expect(html).toContain("<ol><li>Ask what waits for the date.</li><li>Give the range.</li></ol>");
  expect(html).toContain("<p><b>You can say: </b>Between the 10th and the 20th.</p><p><b>Avoid: </b>Naming the hopeful day.</p>");
  // One sentence is no list.
  expect(drawn(<Points points={[point("b", { text: "Ask in two steps." })]} />)).toContain("<p>Ask in two steps.</p>");
});

test("the best fit is open, the methods after it open on a click, and a reason is said once", () => {
  const why = "They ask when it will be done";
  const html = drawn(<Points points={[
    point("a", { text: METHOD, why }),
    point("c", { text: "Ask in two steps.", why: "On the same thing: relay" }),
    point("b", { text: METHOD, why, section: "Typical situations / Your lead wants a date for the relay by tonight" }),
  ]} />);
  expect(html.split(why).length - 1).toBe(1);
  expect(html).toContain("<details><summary>Your lead wants a date for the relay by tonight</summary><ol>");
  // Only a whole method is folded. The first is read without a click.
  expect(html.indexOf("<ol>")).toBeLessThan(html.indexOf("<details>"));
  // What is given for one reason stands together under it.
  expect(html).toContain("On the same thing: relay</p><p>Ask in two steps.</p>");
  expect(html.indexOf("Your lead wants")).toBeLessThan(html.indexOf("On the same thing: relay"));
});

test("with one line of room, a method goes by its situation, or by its first step", () => {
  const section = "Typical situations / Your lead wants a date for the relay by tonight";
  expect(inShort({ text: METHOD, section })).toBe("Your lead wants a date for the relay by tonight");
  // "How to do it" heads a part of every chapter and tells no situation.
  expect(inShort({ text: METHOD, section: "How to do it" })).toBe("Ask what waits for the date. …");
  expect(inShort({ text: "Ask in two steps.", section })).toBe("Ask in two steps.");
  // The heading of a foul move alone would read as advice to make it.
  const defence = "The defence:\nAsk for the state of the work a week before.";
  expect(inShort({ text: defence, section: "Foul: hiding a delay" })).toBe("The defence · Foul: hiding a delay");
});

test("a library of several guides is counted in thousands", () => {
  expect(words(drawn(<Closest given={3} more={1397} />))).toMatch(/^The closest fits of 1,400 points you accepted\./);
  expect(counted(1258, "draft", "drafts")).toBe("1,258 drafts");
});

test("each fact says what it is and where it comes from, and leads there", () => {
  const facts: Fact[] = [
    { fact: "said", shares: ["relay", "budget"], text: "The relay budget went up.",
      source: { record: "rec/1", at: "2026-11-20T09:00:00Z", from: "tomas", source: "outlook" } },
    { fact: "open", way: "you_owe", what: "Could you send the map?", due: "2026-12-04T23:59:59Z", item: "ai-1" },
    { fact: "open", way: "owed_to_you", what: "I will send the plan.", item: "ai-2" },
    { fact: "meets", title: "Harbour walk", at: "2026-12-02T10:00:00Z" },
  ];
  const html = drawn(<Facts facts={facts} person="maya" name="Maya" />);
  const [said, owed, owing, meets] = html.split("<li>").slice(1).map(words);
  expect(said).toBe("The relay budget went up. Tomas · outlook · " + day("2026-11-20T09:00:00Z") + " · also about relay, budget");
  expect(owed).toBe("You owe Maya: Could you send the map? Due " + day("2026-12-04T23:59:59Z") + " · Rehearse a reply");
  expect(owing).toBe("Maya owes you: I will send the plan. No date");
  expect(meets).toMatch(/^You meet Maya on .*2 Dec.*\. Calendar · Harbour walk$/);
  expect(html).toContain('href="/sources?record=rec%2F1"');
  expect(html).toContain('href="/chat/maya?ask=ai-1"');
  expect(html).not.toContain("ask=ai-2");
});

test("days away are said with their words and what no estimate knows, on the same day in every zone", () => {
  const source = { record: "rec/2", at: "2026-12-03T09:00:00Z", source: "outlook" };
  const away: Fact = { fact: "away", from: "2026-12-14", until: "2027-01-10", text: "OOO Dec 14 - Jan 10", source };
  const [said] = drawn(<Facts facts={[away]} person="maya" name="Maya" />).split("<li>").slice(1).map(words);
  expect(said).toMatch(/^Maya is away 14 Dec to 10 Jan.* Reply estimates do not allow for that\. OOO Dec 14 - Jan 10 outlook · /);
  expect(factWords({ ...away, until: away.from }, "Maya")).toMatch(/^Maya is away 14 Dec( 2026)?\.$/);
});

test("what you plan while they are away is said beside those days, and a meeting then says so", () => {
  const source = { record: "rec/2", at: "2026-12-03T09:00:00Z", source: "outlook" };
  const days = { from: "2026-12-07", until: "2026-12-10" };
  const call = { said: "Call Maya on 8-9 December", from: "2026-12-08", until: "2026-12-09", whole: true };
  const note = (clashes: Away["clashes"], estimates?: boolean) =>
    words(drawn(<AwayNote away={{ ...days, text: "Out until 10 December", source, clashes }} name="Maya" estimates={estimates} />));
  expect(note([call], false)).toMatch(
    /^Maya is away 7 Dec.* to 10 Dec.*\. “Call Maya on 8-9 December” falls in those days\. Out until 10 December outlook/,
  );
  expect(note([{ ...call, whole: false }])).toContain("falls partly in those days. Reply estimates do not allow for that.");
  // The decision itself named the day.
  expect(note([{ from: "2026-12-09", until: "2026-12-09", whole: true }])).toMatch(/9 Dec( 2026)?, which you name, falls in those days\./);
  expect(note(undefined)).not.toContain("falls");

  const meets = { title: "Harbour walk", at: "2026-12-09T10:00:00Z", away: days };
  const [fact] = drawn(<Facts facts={[{ fact: "meets", ...meets }]} person="maya" name="Maya" />).split("<li>").slice(1).map(words);
  expect(fact).toMatch(/^You meet Maya on .*9 Dec.*, but Maya is away 7 Dec.* to 10 Dec.*\. Calendar · Harbour walk$/);
  expect(factWords({ fact: "meets", ...meets }, "Maya")).toMatch(/: Harbour walk, but Maya is away 7 Dec/);
  expect(words(drawn(<NextMeeting meets={meets} />))).toMatch(/^You meet next on .* · Harbour walk, but they are away 7 Dec.* to 10 Dec/);
  expect(words(drawn(<NextMeeting meets={{ ...meets, away: undefined }} />))).toMatch(/Harbour walk$/);
});

test("For you brings up that they are away, before or during it", () => {
  const card = { id: "s", subject: "maya", text: "Ask Maya?", canRehearse: true, trigger: "x", deadline: "2026-12-24T09:00:00Z", choices: [] };
  const on = (days: number) => new Date(Date.now() + days * 86_400_000).toLocaleDateString("sv");
  const advice = (from?: string, until = from) => {
    const v = {
      personal: { sent: [0, 0, 0, 1], choices: 0, moves: 0, asked: 0, waited: 0, other: 0, priority: "auto", latest: null },
      people: [], cards: [card], items: { you_owe: [], owed_to_you: [], maybe: [] },
      starters: { subjects: { maya: { kind: "people/person", name: "Maya" } } },
      ...(from && { away: { maya: { from, until, text: "OOTO", source: {} } } }),
    } as unknown as TodayData;
    return words(drawn(<ForYou v={v} visible={v.cards} busy={false} save={() => {}} />));
  };
  expect(advice(on(3), on(5))).toContain(`Leave time for a reply before ${day(on(3))}. Maya is away ${day(on(3))} to ${day(on(5))}.`);
  expect(advice(on(-1), on(5))).toContain("Plan for no reply until they are back. Maya is away ");
  expect(advice()).toContain("Check your latest exchange with Maya before following up.");
});

test("a fact goes to Claude as one line of plain text", () => {
  const at = "2026-11-20T09:00:00Z";
  expect(factWords({ fact: "said", shares: ["relay"], text: "The relay is dry.", source: { at, from: "me", source: "slack" } }, "Maya"))
    .toBe("You · slack · " + day(at) + ": “The relay is dry.”");
  expect(factWords({ fact: "open", way: "owed_to_you", what: "I will send the plan.", item: "ai-2" }, "Maya")).toBe("Maya owes me: I will send the plan.");
  expect(factWords({ fact: "open", way: "you_owe", what: "Could you send the map?", item: "ai-1" }, "Maya")).toBe("I owe Maya: Could you send the map?");
});
