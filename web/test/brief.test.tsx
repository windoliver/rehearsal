// The short answers that open a card, Today and a comparison.
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Brief, NoStatement } from "../src/screens/Brief";
import { ForYou } from "../src/screens/decision/ForYou";
import { found, purpose, Why, nothingMoves } from "../src/screens/decision/Compare";
import type { TodayData } from "../src/screens/decision/Today";
import { needs } from "../src/screens/World";
import type { EntityView, Found } from "../src/view";

const words = (node: ReactNode) => renderToStaticMarkup(node).replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();
const at = "2026-11-20T09:00:00Z";
const source = { at, from: "Maya", source: "mail", record: "rec-1" };
const view = (overview: object, kind = "person") =>
  ({ name: "Maya", kind, overview: { attached: [], ...overview } }) as unknown as EntityView;

test("a card opens with what they work on and what is open with you", () => {
  const html = renderToStaticMarkup(<Brief view={view({
    doing: [{ what: "Harbor map", at, source }, { what: "Pilot rota", at, source }],
    attached: [{ type: "promises", total: 1, items: [{ id: "i", way: "you_owe", what: "Send the plan", due: null }] }],
  })} />);
  // Two points of one message name it once.
  expect(html.match(/<li>/g)).toHaveLength(3);
  expect(html.match(/Maya · mail/g)).toHaveLength(1);
  expect(html).toContain("<b>You owe</b> · Send the plan");
  expect(html).not.toContain("Nothing is open");
});

test("a report shows its projects, owners, passed days and age", () => {
  const old = new Date(Date.now() - 30 * 86_400_000).toISOString();
  const work = { what: "Harbor map", owner: "Dan Reyes", at: old, source, under: [{ what: "Status: due 10/14.", passed: "2026-10-14" }] };
  const html = words(<Brief view={view({ doing: [work] })} />);
  expect(html).toContain("30 days ago. It may be out of date.");
  expect(html).toContain("Harbor map · owner Dan Reyes");
  expect(html).toMatch(/Status: due 10\/14\. 14 Oct( \d+)? has passed/);
  // A new one says no age.
  expect(words(<Brief view={view({ doing: [{ ...work, at: new Date().toISOString() }] })} />)).not.toContain("out of date");
});

test("what a report gives to you matters to you, and is no work of theirs", () => {
  const work = { what: "Harbor map", owner: "Sam Lee", at, source };
  const html = words(<Brief view={view({ yours: [work] })} />);
  expect(html).toContain("Their newest report names only work of yours.");
  expect(html.split("What matters to you")[1]).toContain("Yours in their report");
  expect(html).not.toContain("Nothing is open");
  expect(html).not.toContain("Not known");
});

test("a card says so when no record tells, and a project has no such line", () => {
  expect(words(<Brief view={view({})} />)).toContain("Not known. No message of theirs");
  expect(words(<Brief view={view({})} />)).toContain("Nothing is open between you and Maya.");
  // A thing with nothing open says only where to look for the work on it.
  expect(words(<Brief view={view({}, "project")} />)).toBe("Work on it Not looked at yet: code, documents and tickets about it. Look it up in my tools");
});

test("a card shows what they made, or says that only messages with them are here", () => {
  expect(words(<Brief view={view({})} />)).toContain("Only messages and meetings with Maya are here, not their code, documents or tickets.");
  const made = { what: "Merge request", title: "Draw the pier", state: "merged", container: "tide/map", at, source: "workshop", record: "rec-2" };
  const work = { total: 9, items: [{ ...made, link: "https://code.example.com/12" }, { ...made, title: null, link: null, by: "Dan Reyes" }] };
  const profile = { text: "Surveyor\nTeam: Harbor", at, source: "directory", record: "rec-3" };
  const html = renderToStaticMarkup(<Brief view={view({ work, profile })} />);
  expect(html).toContain('<a href="https://code.example.com/12" target="_blank" rel="noreferrer">Draw the pier</a>');
  const said = words(<Brief view={view({ work, profile })} />);
  expect(said).toContain("Merge request · merged · tide/map");
  expect(said).toContain("Untitled · Merge request · merged · Dan Reyes · tide/map");
  expect(said).toContain("Surveyor Team: Harbor");
  expect(said).toContain("2 of 9, newest first");
  expect(said).not.toContain("Not looked at yet");
  // What waits for you comes before it.
  expect(said.indexOf("What matters to you")).toBeLessThan(said.indexOf("Their work"));
});

test("a comparison opens with the message it answers, or says there is none", () => {
  const raised = { by: "you" as const, at, quote: null };
  const answers = { text: "Do we start in the chat, or meet?", source };
  const meets = { title: "River week", at: "2026-11-24T09:00:00Z" };
  const found = words(<Why raised={raised} person="Maya" subject="maya" answers={answers} meets={meets} />);
  expect(found).toMatch(/^What you are answering Do we start in the chat, or meet\? Maya · mail · 20 Nov/);
  expect(found).toMatch(/You meet Maya on .*24 Nov.*: River week\./);
  expect(found.indexOf("What you are answering")).toBeLessThan(found.indexOf("Why you see this"));
  const away = { from: "2026-11-23", until: "2026-11-25" };
  expect(words(<Why raised={raised} person="Maya" subject="maya" answers={answers} meets={{ ...meets, away }} />)).toMatch(
    /River week, but Maya is away 23 Nov.* to 25 Nov.*\./,
  );
  const none = words(<Why raised={raised} person="Maya" subject="maya" />);
  expect(none).toMatch(/^What this is about No message from Maya in your records matches this decision\. Open Maya’s card/);
  // What there is to know of them stands in for a message that is not there.
  const focus = { id: "k1", about: "maya", name: "Maya", topic: "focus" as const, label: "Focus now", says: "Wants one table.", short: "one table", old: false, at, behind: [] };
  const known = words(<Why raised={raised} person="Maya" subject="maya" knows={[focus]} />);
  expect(known).toMatch(/^What to know about Maya Focus now Wants one table\./);
  expect(known).not.toContain("No message from Maya");
  expect(known).toContain("Open Maya’s card");
  // A choice about no person has nobody to answer.
  expect(words(<Why raised={raised} />)).toMatch(/^Why you see this/);
});

test("the runs are summed up in a sentence, and equal choices are said together", () => {
  const [send, ask, wait] = [{ name: "Send it", share: 0.49 }, { name: "Ask first", share: 0.491 }, { name: "Wait", share: 0 }];
  expect(found([send, wait, ask])).toBe("“Send it” and “Ask first” each get a reply in time about 49 times in 100. “Wait” gets no reply in time.");
  expect(found([send, ask])).toBe("The runs see no difference. Each choice gets a reply in time about 49 times in 100.");
});

test("nobody's card leaves out statements without saying so, and a project's has none to miss", () => {
  const node = { id: "maya" };
  expect(renderToStaticMarkup(<NoStatement view={view({ node })} />)).toContain('<a href="/world/person/maya">Add what you noticed</a>');
  expect(words(<NoStatement view={view({ node })} />)).toMatch(/^Key statements None yet\./);
  expect(words(<NoStatement view={view({ node }, "project")} />)).toBe("");
});

test("what would change the ranking stays closed only when nothing tried changes it", () => {
  expect(nothingMoves([{ effect: "holds" }, { effect: "holds" }])).toBe(true);
  expect(nothingMoves([{ effect: "holds" }, { effect: "flips" }])).toBe(false);
  expect(nothingMoves([])).toBe(false);
  expect(nothingMoves(undefined)).toBe(false);
});

test("World says what waits for you, and that a lead does not", () => {
  const none = { total: 0, first: 3, items: [] };
  const leads = { missing_link: { ...none, total: 4 }, not_in_world: none, much_depends: none, should_talk: none };
  const found = { items: [], merges: [], unclassified: [], leads } as unknown as Found;
  const ids = [{ id: "a" }, { id: "b" }];
  expect(needs({ ...found, identifiers: ids } as unknown as Found, 0)).toBe("Nothing here needs you. The map shows who is linked to what.");
  expect(needs({ ...found, items: ids, merges: [{ id: "c" }] } as unknown as Found, 1)).toBe(
    "Waiting for you: 1 draft to confirm, 2 names to add or ignore, and 1 possible duplicate.",
  );
});

test("what an agent read can be taken back, and what their own message says cannot", () => {
  const wrong = (id: string) => <button>{"Not right " + id}</button>;
  const item = { what: "the map", quote: "Maya draws the map.", at, source };
  expect(words(<Brief wrong={wrong} view={view({ doing: [{ ...item, draft: "d1" }] })} />)).toContain("Read by your agent Not right d1");
  expect(words(<Brief wrong={wrong} view={view({ doing: [item] })} />)).not.toContain("Not right");
});

const today = (more: object) => ({
  personal: { sent: [1], choices: 0, moves: 0, asked: 0, waited: 0, other: 0, priority: "auto" },
  cards: [], coming: [], people: [], items: { you_owe: [], owed_to_you: [], maybe: [] },
  starters: { subjects: { maya: { name: "Maya", kind: "people/person" } }, examples: {} }, ...more,
}) as unknown as TodayData;
const forYou = (v: TodayData) => words(<ForYou v={v} visible={v.cards} busy={false} save={() => {}} />);

test("For you says nothing needs you, and what comes next, when that is so", () => {
  const quiet = forYou(today({ coming: [{ from: at, title: "Harbor sync", with: ["maya"] }] }));
  expect(quiet).toContain("Nothing needs a reply or a decision from you now. Next · Harbor sync");
  expect(quiet).not.toContain("No choices recorded");
});

test("For you lists what to do, the late one first, and the next two after it", () => {
  const owe = (id: string, what: string, more = {}) => ({ id, what, sentence: what, to: { kind: "person", entity: "maya" }, owner: { kind: "you" }, late: false, at_risk: false, ...more });
  const said = forYou(today({ items: { you_owe: [
    owe("a", "Send the map"), owe("b", "Pay the crane", { late: true, due: at }), owe("c", "Book the hut", { due: "2026-12-01T09:00:00Z" }), owe("d", "Oil the winch", { late: true, due: at }),
  ], owed_to_you: [], maybe: [] } }));
  const order = ["Pay the crane", "Answer Maya: Oil the winch", "Answer Maya: Book the hut"].map((s) => said.indexOf(s));
  expect(order.every((n) => n >= 0)).toBe(true);
  expect([...order].sort((x, y) => x - y)).toEqual(order);
  expect(said).not.toContain("Send the map");
});

test("a comparison of two people says why both are there and what it leaves open", () => {
  const raised = { by: "you" as const, at };
  const doing = [{ what: "Harbor map", at, source }];
  const both = words(<Why raised={raised} compared={[{ entity: "maya", name: "Maya", doing }, { entity: "dan", name: "Dan", doing: [] }]} />);
  expect(both).toContain("Maya and Dan are together because the same ask could go to either of them.");
  expect(both).toContain("It does not say who knows the answer.");
  expect(both).toMatch(/Maya · working on Harbor map/);
  expect(both).toMatch(/Dan · not known what they work on/);
  const one = words(<Why raised={{ by: "record", at, quote: "Can you check it?" }} name="Maya" />);
  expect(one).toContain("A record about Maya raised it on");
  expect(one).toContain("Can you check it?");
  expect(one).not.toContain("together");
});

/** What an agent read of Maya, from the records it names. */
const read = (topic: string, label: string, says: string, records: string[], more: object = {}) =>
  ({ id: topic, about: "maya", name: "Maya", topic, label, says, short: says.slice(0, 20), at: new Date().toISOString(), ...more,
    behind: records.map((record) => ({ words: "Words of " + record, source: { ...source, record } })) });
const knows = [
  read("focus", "Focus now", "Gets every bank onto one set of numbers, so that the log can have a date.", ["r1", "r2"]),
  read("style", "How they work", "Asks for the raw readings first, then decides quickly.", ["r2", "r3"]),
];

test("a card opens with what the records add up to, and folds the report it was read from", () => {
  const doing = [{ what: "Harbor map", at, source }, { what: "Pilot rota", at, source }];
  const wrong = (id: string) => <button>Not right {id}</button>;
  const html = renderToStaticMarkup(<Brief view={view({ knows, doing })} wrong={wrong} />);
  const said = words(<Brief view={view({ knows, doing })} wrong={wrong} />);
  expect(said).toMatch(/^What to know Focus now Gets every bank .* a date\. How they work Asks for the raw readings/);
  // Two sentences on three records. Each has its words and its own way back.
  expect(said).toContain("Read by your agent from 3 records");
  expect(said).toContain("Words of r1");
  expect(said.match(/Not right (focus|style)/g)).toHaveLength(2);
  expect(html).toMatch(/<details[^>]*><summary>Their own report · 2 points<\/summary>/);
  expect(html.indexOf("Harbor map")).toBeGreaterThan(html.indexOf("Their own report"));
  // Without a focus, what they say they work on keeps its place.
  const without = renderToStaticMarkup(<Brief view={view({ knows: knows.slice(1), doing })} />);
  expect(without).not.toContain("Their own report");
  expect(without).toContain("Harbor map");
});

test("what an agent read long ago says how old it is", () => {
  const old = read("focus", "Focus now", "Finishes the weir.", ["r1", "r2"], { old: true, at: "2026-10-01T09:00:00Z" });
  expect(words(<Brief view={view({ knows: [old] })} />)).toMatch(/Finishes the weir\. From 1 Oct.*It may be out of date\./);
  expect(words(<Brief view={view({ knows })} />)).not.toContain("out of date");
});

test("a comparison says what it is for, and what to know about the one it is about", () => {
  const v = { person: "Maya", open: true };
  expect(purpose({ ...v, answers: { text: "Do we meet?", source } })).toBe("Choose how to answer Maya. Your choice is only written down. Nothing is sent.");
  expect(purpose(v)).toMatch(/^Choose what to do about Maya\./);
  expect(purpose({ open: true })).toMatch(/^Choose what to do\./);
  expect(purpose({ open: true, compared: [] })).toMatch(/^Choose whom to ask\./);
  expect(purpose({ ...v, open: false })).toBe("This is closed. Here is what was compared.");
  expect(purpose({ ...v, open: false, taken: {} as never })).toBe("What you decided, and what it was compared with.");
  const raised = { by: "you" as const, at, quote: null };
  const about = words(<Why raised={raised} person="Maya" subject="maya" knows={knows as never} />);
  expect(about).toContain("What to know about Maya Focus now");
  // Of several people, each has one line of their own.
  const several = words(<Why raised={raised} person="Maya" compared={[{ entity: "maya", name: "Maya", doing: [], focus: knows[0] as never }]} knows={knows as never} />);
  expect(several).not.toContain("What to know about");
  expect(several).toContain("Maya · Gets every bank onto one set of numbers");
});
