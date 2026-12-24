// Issue 156. "What happened today?": a description in your own words is sorted into
// people, projects and organizations, links and decisions, and only what the words do
// not say is asked. All names are invented.
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { EVERY, HEDGES, TRAITS, addDecision, fill, gaps, questions, remove, sort, type Known, type Sorted } from "../src/capture/sort";
import { draftable, savable, save, type Post } from "../src/capture/save";

const DAN: Known = { id: "dan", name: "Dan", kind: "people/person" };
const named = (x: Sorted, name: string) => x.items.find((i) => i.name === name)!;
const asked = (x: Sorted) => gaps(x).map((q) => [x.items.find((i) => i.key === q.of)?.name ?? q.of[0], q.field]);
const answer = (x: Sorted, field: string, value: string, name?: string) => {
  const q = questions(x).find((q) => q.field === field && (!name || q.of === named(x, name).key));
  if (!q) throw new Error(`no question ${field} ${name ?? ""}`);
  return fill(x, q, value);
};

describe("sorting a description", () => {
  it("reads the issue's own example as a person, what she did and when, and a decision about her", () => {
    const x = sort("I met Maya, she promised the draft by Friday, I'm not sure whether to ask her to look at section two.");
    expect(x.items.map((i) => [i.name, i.kind])).toEqual([["Maya", "people/person"]]);
    expect(x.items[0].acts).toEqual([{ when: "I met Maya", did: "promised the draft by Friday" }]);
    expect(x.decisions).toMatchObject([{ text: "I'm not sure whether to ask her to look at section two", about: x.items[0].key }]);
    expect(x.links).toEqual([]);
    // How to recognise her is the one thing it does not say.
    expect(asked(x)).toEqual([["Maya", "handle"]]);
  });

  it("sorts two people, a project, a link and a decision from one story", () => {
    const x = sort(
      "Had coffee with Priya this morning. She asked for the runbook. Dan leads the Atlas project. " +
        "The Atlas launch might slip a week. Should I follow up with Dan today or wait?",
      [DAN],
    );
    expect(x.items.map((i) => [i.name, i.kind, i.known])).toEqual([
      ["Dan", "people/person", "dan"],
      ["Priya", "people/person", undefined],
      ["Atlas", "work/project", undefined],
    ]);
    // A relative day goes stale on a card, so it stays out of the situation.
    expect(named(x, "Priya").acts).toEqual([{ when: "Had coffee with Priya", did: "asked for the runbook" }]);
    expect(named(x, "Atlas")).toMatchObject({ event: "slip a week", prediction: "Will Atlas slip a week?" });
    expect(x.links).toMatchObject([{ from: named(x, "Dan").key, to: named(x, "Atlas").key, label: "leads", direction: "", strength: "" }]);
    expect(x.decisions).toMatchObject([{ text: "Should I follow up with Dan today or wait?", about: named(x, "Dan").key }]);
    // A link's direction and strength are yours to state, never guessed.
    expect(asked(x)).toEqual([["Priya", "handle"], ["l", "direction"], ["l", "strength"]]);
  });

  it("does not turn people named together into a link", () => {
    const x = sort("Maya told Dan about the Atlas project.", [DAN]);
    expect(x.items).toHaveLength(3);
    expect(x.links).toEqual([]);
  });

  it("asks what a name is when it could be a person or a project, then only what that kind needs", () => {
    let x = sort("We talked about Juniper for an hour.");
    expect(x.items).toMatchObject([{ name: "Juniper", kind: "" }]);
    expect(asked(x)).toEqual([["Juniper", "kind"]]);
    const project = answer(x, "kind", "work/project");
    expect(asked(project)).toEqual([["Juniper", "prediction"]]);
    x = answer(x, "kind", "people/person");
    expect(asked(x)).toEqual([["Juniper", "when0"], ["Juniper", "did0"], ["Juniper", "handle"]]);
  });

  it("never ties a first name to somebody in World without asking", () => {
    const known = [{ id: "maya-chen", name: "Maya Chen", kind: "people/person" }];
    const x = sort("When I asked for the draft, Maya promised it by Friday.", known);
    const kind = gaps(x).find((q) => q.field === "kind")!;
    expect(kind.options?.[0]).toEqual(["known:maya-chen", "Maya Chen, already in World"]);
    const same = fill(x, kind, "known:maya-chen");
    expect(same.items[0]).toMatchObject({ known: "maya-chen", name: "Maya Chen", acts: [{ when: "When I asked for the draft", did: "promised it by Friday" }] });
    expect(gaps(same)).toEqual([]);
    // The full name is the same person.
    expect(sort("Maya Chen promised it by Friday.", known).items).toMatchObject([{ known: "maya-chen" }]);
  });

  it("leaves out a reply it cannot attribute, and says so", () => {
    const x = sort("I met Maya and Priya. She promised the draft.");
    expect(x.items.flatMap((i) => i.acts)).toEqual([]);
    expect(x.rest).toEqual(["She promised the draft."]);
  });

  it("gives an act to both people who did it", () => {
    const x = sort("During the review, Maya and Priya agreed to ship.");
    const act = { when: "During the review", did: "agreed to ship" };
    expect(x.items.map((i) => [i.name, i.acts])).toEqual([["Maya", [act]], ["Priya", [act]]]);
  });

  it("reads no act from a question, a condition or somebody else's doubt", () => {
    for (const text of ["Has Dan replied?", "If Dan agreed we could ship.", "I'm not sure whether Dan agreed."])
      expect(sort(text, [DAN]).items.flatMap((i) => i.acts), text).toEqual([]);
  });

  it("does not read sentence openers, days, months or tools as names", () => {
    const x = sort("Lunch was late. Yesterday I moved the Friday call to Zoom. Don't forget March. Met Maya. Told Dan I'd try.", [DAN]);
    expect(x.items.map((i) => i.name)).toEqual(["Dan", "Maya"]);
  });

  it("reads names with accents, apostrophes and hyphens, and an address given for one", () => {
    const x = sort("When I called, Zoë O'Brien said no. Anne-Marie replied from anne-marie@example.org.");
    expect(x.items.map((i) => i.name)).toEqual(["Zoë O'Brien", "Anne-Marie"]);
    expect(named(x, "Anne-Marie").handle).toBe("anne-marie@example.org");
  });

  it("takes the whole description as the decision when it holds nothing else to save", () => {
    // What the old "Describe a situation" form did with every text.
    for (const text of ["Dan needs a new launch date", "要不要让Dan先看第二节"])
      expect(sort(text, [DAN]).decisions, text).toMatchObject([{ text, about: sort(text, [DAN]).items[0].key }]);
    const x = sort("Should I send the numbers now?", [DAN, { id: "ann", name: "Ann", kind: "people/person" }]);
    expect(asked(x)).toEqual([["d", "about"]]);
    // The one person in World, or the subject of the example you picked, needs no question.
    expect(sort("Should I send the numbers now?", [DAN]).decisions[0].about).toBe("dan");
    expect(sort("Should I send them the message now?", [DAN, { id: "ann", name: "Ann", kind: "people/person" }], "ann").decisions[0].about).toBe("ann");
  });

  it("keeps \"he\" with the person when another name comes up", () => {
    const x = sort("I had lunch with Omar, we talked about Berlin. He asked me to review his proposal.");
    expect(named(x, "Omar").acts).toMatchObject([{ did: "asked me to review his proposal" }]);
    expect(named(x, "Berlin")).toMatchObject({ kind: "", acts: [] });
    const y = sort("I met Alice. She offered to introduce me to Robin. Should I take her up on it?");
    expect(y.decisions[0].about).toBe(named(y, "Alice").key);
    const z = sort("I met Alice. Should I ask her about Juniper? Juniper might slip a month.");
    expect(z.decisions[0].about).toBe(named(z, "Alice").key);
    expect(gaps(answer(z, "kind", "work/project", "Juniper")).map((q) => q.field)).not.toContain("prediction");
  });

  it("credits the person, not where they work", () => {
    const x = sort("After the call, Lena from Cedar said the refund is on its way.");
    expect(named(x, "Lena")).toMatchObject({ kind: "people/person", acts: [{ when: "After the call", did: "said the refund is on its way" }] });
    expect(named(x, "Cedar")).toMatchObject({ kind: "", acts: [] });
  });

  it("reads a role, a title and a message as signs of a person, and a label as a project", () => {
    const x = sort("My manager Sofia moved the review. Dr. Patel called. Got an email from Lena. Kai hasn't replied. Notes for Project Juniper are late.");
    expect(x.items.map((i) => [i.name, i.kind])).toEqual([
      ["Sofia", "people/person"], ["Patel", "people/person"], ["Lena", "people/person"], ["Kai", "people/person"], ["Juniper", "work/project"],
    ]);
    expect(named(x, "Sofia").acts).toMatchObject([{ did: "moved the review" }]);
  });

  it("says which sentences about somebody already in World were not used", () => {
    const x = sort("Atlas will probably slip to July. Dan sent the plan.", [DAN, { id: "atlas", name: "Atlas", kind: "work/project" }]);
    expect(x.rest).toEqual(["Atlas will probably slip to July."]);
  });

  it("reads a long day at once", () => {
    const day = "At standup Dan said the survey moved, and I told him I'd ask Priya about the Orchid launch. ".repeat(200);
    const start = performance.now();
    expect(sort(day, [DAN]).items).toHaveLength(3);
    expect(performance.now() - start).toBeLessThan(2000);
  });

  it("finds nothing in a text with no names", () => {
    expect(sort("A slow day. Nothing happened.")).toMatchObject({ items: [], links: [], decisions: [] });
  });

  it("leaving out a new person takes their links too, and asks again what a decision is about", () => {
    const x = sort("Maya leads the Atlas project. Should I ask Maya for the plan?");
    const y = remove(x, named(x, "Maya").key);
    expect(y.items.map((i) => i.name)).toEqual(["Atlas"]);
    expect(y.links).toEqual([]);
    expect(gaps(y).map((q) => q.field)).toContain("about");
  });

  it("leaving out what somebody in World did keeps a decision about them", () => {
    const x = sort("Dan asked for the plan. Should I call Dan?", [DAN]);
    const y = remove(x, named(x, "Dan").key);
    expect(named(y, "Dan").acts).toEqual([]);
    expect(y.decisions[0].about).toBe(named(y, "Dan").key);
    expect(gaps(y)).toEqual([]);
  });

  it("finds a name in World however it is capitalized, but not inside an ordinary word", () => {
    const known = [DAN, { id: "will", name: "Will", kind: "people/person" }, { id: "power", name: "Power tariff", kind: "money/contract" }];
    expect(sort("should i ask dan about the power tariff?", known).items.map((i) => i.known)).toEqual(["dan", "power"]);
    expect(sort("I will ask. The danger is real.", known).items).toEqual([]);
  });
});

describe("a statement the card would refuse", () => {
  it("is put to you with the reason before anything is saved", () => {
    const x = sort("I called Dan. He said the launch might slip.", [DAN]);
    expect(gaps(x)).toMatchObject([{ field: "did0", value: "said the launch might slip", problem: expect.stringContaining("might") }]);
    expect(gaps(answer(x, "did0", "said the launch moved a week"))).toEqual([]);
    expect(gaps(answer(x, "did0", "is unreliable"))).toMatchObject([{ field: "did0" }]);
    expect(gaps(answer(answer(x, "did0", "said no"), "when0", "Always"))).toMatchObject([{ field: "when0" }]);
  });

  it("uses the same words as the server's rule", () => {
    const rule = readFileSync(join(import.meta.dirname, "../../crates/memory/src/checkable.rs"), "utf8");
    const list = (name: string) => [...rule.match(new RegExp(`const ${name}: &\\[&str\\] = &\\[([^\\]]*)\\]`))![1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
    expect(EVERY).toEqual(list("EVERY"));
    expect(TRAITS).toEqual(list("TRAIT"));
    expect(HEDGES).toEqual(list("HEDGES"));
  });
});

/** The server's answers, in order of the calls. `refuse` names the calls it turns down. */
function server(refuse: (path: string, body: Record<string, any>) => string | undefined = () => undefined) {
  const calls: [string, Record<string, any>][] = [];
  const post: Post = async (path, body) => {
    const b = body as Record<string, any>;
    const why = refuse(path, b);
    calls.push([path, b]);
    if (why) throw new Error(why);
    if (path === "/recommend") return { described: "sit-1" } as never;
    if (b.action === "draft") return { id: "draft-" + b.input.name } as never;
    if (b.action === "confirm") return { entity: String(b.id).slice(6).toLowerCase() } as never;
    return {} as never;
  };
  return { calls, post };
}
const did = (calls: [string, Record<string, any>][]) => calls.map(([path, b]) => (path === "/intake" ? b.action : path) + " " + (b.input?.name ?? b.id ?? b.entity ?? b.about));

describe("saving what you kept", () => {
  const story = () => {
    let x = sort("I met Maya, she promised the draft by Friday. She also asked for the runbook. Maya leads the Atlas project. Should I ask Maya for the plan?");
    x = answer(x, "handle", "maya@example.org", "Maya");
    x = answer(x, "when1", "I met Maya", "Maya");
    x = answer(x, "prediction", "Will Atlas land in June?", "Atlas");
    x = answer(x, "direction", "up");
    x = answer(x, "strength", "strong");
    expect(gaps(x)).toEqual([]);
    return x;
  };

  it("confirms people and projects first, then what needs them", async () => {
    const { calls, post } = server();
    const r = await save(story(), true, post);
    expect(did(calls)).toEqual([
      "draft Maya", "confirm draft-Maya", "observe maya",
      "draft Atlas", "confirm draft-Atlas",
      "draft leads", "confirm draft-leads",
      "/recommend maya",
    ]);
    expect(calls[0][1].input).toEqual({
      mode: "person", name: "Maya", kind: "people/person", from: "", to: "",
      sentence: "I met Maya, she promised the draft by Friday.",
      answers: [
        "I met Maya, she promised the draft by Friday. She also asked for the runbook. Maya leads the Atlas project. Should I ask Maya for the plan?",
        "I met Maya", "promised the draft by Friday", "maya@example.org", "Your description in Today",
      ],
    });
    expect(calls[2][1]).toMatchObject({ when: "I met Maya", then: "also asked for the runbook" });
    expect(calls[3][1].input.answers).toEqual(["Not stated", "Not stated", "Will Atlas land in June?", "Your description in Today"]);
    expect(calls[5][1].input).toMatchObject({ mode: "link", from: "maya", to: "atlas", answers: ["up", "strong"] });
    expect(r.left).toMatchObject({ items: [], links: [], decisions: [] });
    expect(r.done.map((d) => d.href)).toEqual(["/world/person/maya", "/world/person/maya", "/world/project/atlas", "/world?focus=maya", "/s/sit-1"]);
  });

  it("drafts without confirming, and keeps what has to wait", async () => {
    const { calls, post } = server();
    const r = await save(story(), false, post);
    expect(did(calls)).toEqual(["draft Maya", "draft Atlas"]);
    expect(r.left.links).toHaveLength(1);
    expect(r.left.decisions).toHaveLength(1);
    expect(r.left.items.map((i) => [i.name, i.draft])).toEqual([["Maya", "draft-Maya"], ["Atlas", "draft-Atlas"]]);
    expect(r.why[r.left.decisions[0].key]).toMatch(/Maya/);
    // Confirming afterwards takes up the same drafts.
    const again = server();
    await save(r.left, true, again.post);
    expect(again.calls[0][1]).toMatchObject({ action: "draft", replace: "draft-Maya" });
    expect(did(again.calls)).toContain("/recommend maya");
  });

  it("keeps only what was refused, with the reason, and never saves the rest twice", async () => {
    const first = server((_, b) => (b.input?.name === "Atlas" ? "That name is already in use" : undefined));
    const r = await save(story(), true, first.post);
    const atlas = named(r.left, "Atlas");
    expect(r.why[atlas.key]).toBe("That name is already in use");
    expect(r.left.links).toHaveLength(1);
    expect(r.left.decisions).toEqual([]);
    expect(named(r.left, "Maya")).toMatchObject({ known: "maya", acts: [] });
    const second = server();
    await save(answer(r.left, "name", "Atlas two", "Atlas"), true, second.post);
    expect(did(second.calls)).toEqual(["draft Atlas two", "confirm draft-Atlas two", "draft leads", "confirm draft-leads"]);
  });

  it("keeps a decision and an observation the server refused", async () => {
    const x = sort("When I asked for the plan, Dan sent it the same day. Should I thank Dan?", [DAN]);
    const r = await save(x, true, server(() => "The server is busy").post);
    expect(r.done).toEqual([]);
    expect(r.left).toEqual(x);
    expect(r.why).toEqual({ [x.items[0].key]: "The server is busy", [x.decisions[0].key]: "The server is busy" });
  });

  it("adds an act to the card of somebody already in World, and drafts nothing", async () => {
    const { calls, post } = server();
    const r = await save(sort("When I asked for the plan, Dan sent it the same day.", [DAN]), true, post);
    expect(calls).toEqual([["/intake", { action: "observe", entity: "dan", when: "When I asked for the plan", then: "sent it the same day" }]]);
    expect(r.left.items).toEqual([]);
  });

  it("saves nothing beside what the card already says until you save it again", async () => {
    const post: Post = async (_, body) =>
      ((body as { both?: boolean }).both ? {} : { held: [{ when: "I asked for the plan", then: "sent it late" }] }) as never;
    const x = sort("When I asked for the plan, Dan sent it the same day.", [DAN]);
    const first = await save(x, true, post);
    expect(first.done).toEqual([]);
    expect(first.why[x.items[0].key]).toBe("The card already says: I asked for the plan → sent it late. Save again to keep both, or replace it on the card.");
    // Other words are another observation.
    const changed = await save(answer(first.left, "did0", "called instead", "Dan"), true, post);
    expect(changed.done).toEqual([]);
    const second = await save(first.left, true, post);
    expect(second.done.map((d) => d.text)).toEqual(["Dan: sent it the same day"]);
    expect(second.left.items).toEqual([]);
  });

  it("offers only the ways to save that have something to save", () => {
    const x = sort("When I asked for the plan, Dan sent it the same day.", [DAN]);
    expect([savable(x), draftable(x)]).toEqual([true, false]);
    expect(savable(remove(x, named(x, "Dan").key))).toBe(false);
    expect(draftable(sort("I met Maya."))).toBe(true);
  });

  it("compares a decision you add yourself", async () => {
    const { calls, post } = server();
    const x = addDecision(remove(sort("Has Dan replied?", [DAN]), "#none"), "Wait for Dan or call?", "dan");
    await save({ ...x, decisions: x.decisions.slice(-1) }, true, post);
    expect(calls).toEqual([["/recommend", { wait_ms: 0, text: "Wait for Dan or call?", about: "dan" }]]);
  });

  it("sends what you want to predict with the decision it was written beside (issue 266)", async () => {
    const { calls, post } = server();
    let x = sort("I met Dan about the Kestrel launch. He promised the test report by Friday. Should I ask him for it today or wait?");
    x = answer(x, "handle", "dan@example.org", "Dan");
    x = answer(x, "prediction", "Will the test report arrive by Friday?", "Kestrel");
    expect(gaps(x)).toEqual([]);
    await save(x, true, post);
    expect(calls.at(-1)).toEqual([
      "/recommend",
      { wait_ms: 0, text: "Should I ask him for it today or wait?", about: "dan", predict: "Will the test report arrive by Friday?" },
    ]);
  });

  it("cuts an account at a sentence when it is too long for one answer", async () => {
    const { calls, post } = server();
    const long = "I met Maya. " + "Maya sent the survey notes from the river crossing. ".repeat(120);
    let x = sort(long);
    x = { ...x, items: x.items.map((i) => ({ ...i, acts: i.acts.slice(0, 1), handle: "maya" })) };
    await save(x, true, post);
    const account: string = calls[0][1].input.answers[0];
    expect(new TextEncoder().encode(account).length).toBeLessThanOrEqual(4096);
    expect(account.endsWith("river crossing.")).toBe(true);
  });
});
