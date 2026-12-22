import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import type { ReactNode } from "react";
import { Facts, type Fact } from "../src/screens/decision/Facts";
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
