import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { type Comparison, Outcomes, squaresNote } from "../src/screens/decision/Compare";
import type { Counted } from "../src/view/estimate";
import { sourceLabel } from "../src/screens/decision/Citation";
import { lessonRecord } from "../src/screens/decision/Library";
import { ComingUp, Items, ModelHealth, Waits, comingNote, lastRead, todayCounts } from "../src/screens/decision/Today";
import { Pick, date, due, fidelityReason, leadWord, pretty, rationale, repliesChecked, said, worded } from "../src/screens/decision/shared";

test("rehearsal explains the reliability check in everyday language", () => {
  expect(fidelityReason("no model and prompt set are wired yet")).toMatch(/no model is connected/i);
  expect(fidelityReason("not tested yet under the set-up in effect: needs more history: 299 of 300 replies")).toContain("299 of 300 replies");
  expect(fidelityReason("failed the fidelity test under the set-up in effect (gain, gain_interval)")).toMatch(/unreliable|not reliable/i);
  expect(fidelityReason("passed the fidelity test under the set-up in effect")).toMatch(/passed.*check/i);
});

test("replies are counted beside the check only once something has counted them", () => {
  const unread = "no model and prompt set are wired yet", passed = "passed the fidelity test under the set-up in effect";
  expect(repliesChecked({ replies: 0, why: unread })).toBe("Personal replies are unavailable because no model is connected");
  expect(repliesChecked({ replies: 1240, why: passed })).toBe("1,240 replies · Passed the check against past messages");
});

test("a finished comparison without a recommendation never says it is waiting for runs", () => {
  const message = (complete: boolean) => renderToStaticMarkup(<Pick choices={[]} complete={complete} />);
  expect(message(false)).toContain("Waiting for simulation results");
  expect(message(true)).toContain("No recommendation");
});

test("a missing track record and a close result give different explanations", () => {
  const explanation = (why: string) => renderToStaticMarkup(<Pick verdict={{ shown: "held_back", why }} choices={[]} />);
  expect(explanation("no scored record under this set-up yet")).toContain("no past results");
  expect(explanation("the choices' 80% intervals overlap")).toContain("too close to call");
  expect(explanation("still waiting for the last run")).toContain("still waiting for the last run");
});

test("a wide gap that rests on too few asks is no clear lead, and is not called close", () => {
  expect(leadWord({ low: 0.2, rates: true })).toBe("Clear lead");
  expect(leadWord({ low: -0.1, rates: true })).toBe("No clear lead");
  expect(leadWord({ low: -0.1 })).toBe("Too close to call");
});

test("a choice that asks one candidate reads as its choice, without the person's id", () => {
  expect(pretty("people/person_ask_them@tomas")).toBe("person ask them");
  expect(pretty("people/person_ask_them")).toBe("person ask them");
});

// #202. An estimate keeps the name you gave it, even one shaped like an id.
test("a note puts words in place of ids and leaves an estimate's name alone", () => {
  const name = (id: string) => (id === "fx/go" ? "Go now" : pretty(id));
  expect(worded("if Speed (km/h) were 2 instead of 4, fx/go would lead", name, "Speed (km/h)")).toBe(
    "if Speed (km/h) were 2 instead of 4, Go now would lead",
  );
  expect(worded("untested: doubling the weight on fx/done-v1", name)).toBe("doubling the weight on done");
});

// #116. "Decide by Dec 13, 2:27 PM" was a deadline a year away.
test("a date in another year says its year, and one in this year does not", () => {
  const now = new Date();
  const next = new Date(now);
  next.setFullYear(now.getFullYear() + 1);
  expect(date(next.toISOString())).toContain(String(next.getFullYear()));
  expect(date(now.toISOString())).not.toContain(String(now.getFullYear()));
});

// #264. An ask "before Wednesday" showed "No due date"; its date is read from the message.
test("a date read from an ask's text says so, and no date says nothing", () => {
  const wednesday = "2026-12-16T23:59:59Z";
  expect(due({ due: wednesday, due_from_text: true })).toBe("Due " + date(wednesday) + ", read from the message");
  expect(due({ due: wednesday, due_from_text: false })).toBe("Due " + date(wednesday));
  expect(due({})).toBeUndefined();
});

test("a listed move is an option, not an endorsement", () => {
  for (const trigger of ["advisor/described", "delivery/late"]) {
    const move = {
      choice: "wait",
      about: "Wait three hours",
      why: "a move the pack lists for " + trigger,
      role: "move",
      opens: [],
      not_forecast: [],
    };
    expect(rationale(move)).not.toMatch(/suggested|recommended/i);
  }
});

// #204. Compare read "0.61 hours" and "80% interval · 0.34–17.22".
type Spread = { unit: string; low: number; median: number; high: number };
/** With `counted`, every figure is worked out from their own answers. */
function answer(template: string, spread: Spread, counted?: Counted) {
  const lead = "people/replies_within-v1";
  const v = {
    choices: [],
    shown: {
      choices: [
        {
          choice: "people/person_send_now",
          lead: { share: 0.6, low: 0.5, high: 0.7, ...(counted && { stated: { follows: 0.6, inside: 1, counted } }) },
          questions: [
            { template: lead, shares: { yes: 0.6, no: 0.4 }, not_yet: 0, void: 0 },
            { template, shares: {}, not_yet: 0, void: 0, spread, stated: !!counted },
          ],
          failed: 0,
          asked: 40,
          done: 40,
          seeds_done: [1],
          paths: { groups: [] },
        },
      ],
      lead: { question: lead, outcome: "yes" },
      unread: [],
    },
  } as unknown as Comparison;
  return renderToStaticMarkup(<Outcomes v={v} />)
    .split("<tr")
    .at(-1)!
    .replace(/<[^>]+>/g, " ");
}

test("Compare says how long a reply takes in words, never in decimal hours", () => {
  const reply = answer("people/reply_after-v1", { unit: "hours", low: 0.34, median: 0.61, high: 17.22 });
  expect(reply).toContain("37 minutes");
  expect(reply).toContain("80% interval · 20 minutes to 17 hours");
  expect(reply).not.toMatch(/\d\.\d/);
});

test("Compare writes a shared unit once, and leaves a number that is not a time as it was", () => {
  expect(answer("delivery/lead_days-v1", { unit: "days", low: 2.6, median: 7.4, high: 25.7 })).toMatch(
    /7 days 10 hours\s+80% interval · 2 days 14 hours to 25 days 17 hours/,
  );
  expect(answer("people/reply_after-v1", { unit: "hours", low: 5.9, median: 6.05, high: 6.2 })).toMatch(
    /about 6 hours\s+80% interval · 5 hours 54 minutes to 6 hours 12 minutes/,
  );
  expect(answer("delivery/lead_days-v1", { unit: "days", low: 3, median: 7, high: 26 })).toContain("3 to 26 days");
  expect(answer("toy/level-v1", { unit: "litres", low: 1.25, median: 2.5, high: 4 })).toMatch(/2\.5 litres\s+80% interval · 1\.25–4/);
});

// Two options of yours that are one step for the simulation have one figure, under both names.
test("a figure that stands for two of your options is labelled with both", () => {
  const question = "people/replies_within-v1";
  const v = {
    choices: [{ choice: "fx/send", about: "send it", said: "Email tonight" }, { choice: "fx/wait", about: "do nothing", said: "Wait" }],
    unplayed: [{ said: "Call tomorrow", why: "", same_as: "fx/send" }, { said: "Cancel the launch", why: "" }],
    shown: {
      choices: ["fx/send", "fx/wait"].map((choice) => ({
        choice, lead: { share: 0.5, low: 0.4, high: 0.6 }, failed: 0, asked: 40, done: 40, seeds_done: [1], paths: { groups: [] },
        questions: [{ template: question, shares: { yes: 0.5, no: 0.5 }, not_yet: 0, void: 0 }],
      })),
      lead: { question, outcome: "yes" },
      unread: [],
    },
  } as unknown as Comparison;
  const head = renderToStaticMarkup(<Outcomes v={v} />).split("</thead>")[0].replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
  expect(head).toContain("Email tonight or Call tomorrow Wait");
  expect(head).not.toContain("Cancel the launch");
});

// #267. One assumed 50% read 45% in one folder and 55% in another: shares of 40 runs.
function lead(stated: (number | null)[], counted?: Counted) {
  const question = "people/replies_within-v1";
  const v = {
    choices: [],
    shown: {
      choices: stated.map((inside, i) => ({
        choice: "fx/c" + i,
        lead: { share: 0.4896, low: 0.4, high: 0.6, ...(inside == null ? {} : { stated: { follows: 0.5, inside, counted } }) },
        questions: [{ template: question, shares: { yes: 0.4896, no: 0.5104 }, not_yet: 0, void: 0, stated: inside != null }],
        failed: 0,
        asked: 40,
        done: 40,
        seeds_done: [1],
        paths: { groups: [] },
      })),
      lead: { question, outcome: "yes" },
      unread: [],
    },
  } as unknown as Comparison;
  return renderToStaticMarkup(<Outcomes v={v} />)
    .split("</thead>")[1]
    .split("<tr")[1]
    .replace(/<[^>]+>/g, " ")
    .replace(/\s+/g, " ");
}

test("a figure one stated chance decides is labelled as your starting estimate, with its range", () => {
  const all = lead([0.979, 0.979]);
  expect(all).toContain("Yes · your starting estimate");
  expect(all).not.toMatch(/share of runs/i);
  expect(all).toContain("49%");
  expect(all).toContain("50% reply chance · 2.1% of replies come too late");
  expect(all).toContain("80% interval for a share of 40 runs · 40–60%");
  // No reply is late: nothing to say beyond the label.
  expect(lead([1, 1])).not.toContain("too late");
  // A row with both kinds labels each cell, and no longer calls the row a share of runs.
  const mixed = lead([1, null]);
  expect(mixed).not.toContain("Yes · share of runs");
  expect(mixed).toContain("Your starting estimate");
  expect(mixed).toContain("Share of runs");
  expect(mixed).toContain("80% interval · 40–60%");
  // None worked out: as before.
  expect(lead([null, null])).toContain("Yes · share of runs");
});

// A comparison started from 50% and one hour, whatever the person had written back before.
test("a figure that starts from how someone wrote back says so, and a time only once enough were timed", () => {
  const counted = { asks: 19, replies: 18, timed: true };
  expect(lead([1, 1], counted)).toContain("Yes · from the 19 messages you sent only to them");
  expect(lead([1, 1], counted)).not.toMatch(/estimate|share of runs/i);
  expect(lead([1, null], counted)).toMatch(/From the 19 messages you sent only to them .* Share of runs/);
  const hours = { unit: "hours", low: 0.34, median: 0.61, high: 17.22 };
  const after = (timed: boolean) => answer("people/reply_after-v1", hours, { ...counted, timed });
  expect(after(true)).toContain("Median among replies · From the 19 messages you sent only to them");
  expect(after(false)).toContain("Median among replies · Your starting estimate");
  const theirs = [{ lead: { share: 0.9, stated: { follows: 0.9, inside: 1, counted } } }];
  expect(squaresNote(theirs as never)).toMatch(/worked out from how they wrote back .* differs from it by chance\.$/);
});

// Issue 275: the demo read 49% as your starting estimate, then "18 of 40 runs" for the same
// outcome under "Why the runs split", with nothing to say why the two differ.
test("the runs' squares say their count differs by chance from a starting estimate above", () => {
  const shown = (stated: boolean[]) =>
    stated.map((s) => ({ lead: s ? { share: 0.45, stated: { follows: 0.5, inside: 0.979 } } : { share: 0.45 } }));
  const both = squaresNote(shown([true, true]) as never);
  expect(both).toBe(
    "One square per completed simulation. Blue marks the outcome before adjustment. " +
      "Where a figure above is your starting estimate, these runs draw from it, so their count differs from it by chance.",
  );
  expect(squaresNote(shown([true, false]) as never)).toContain("Where a figure above is your starting estimate");
  expect(squaresNote(shown([false, false]) as never)).toBe(
    "One square per completed simulation. Blue marks the outcome before adjustment.",
  );
});

// QA of the four-way demos: the fourth choice was drawn in the first choice's blue.
test("each of four choices in Compare has its own colour, and each colour is a token", () => {
  const lead = "people/replies_within-v1";
  const choice = (id: string) => ({
    choice: id,
    lead: { share: 0.5, low: 0.4, high: 0.6 },
    questions: [{ template: lead, shares: { yes: 0.5, no: 0.5 }, not_yet: 0, void: 0 }],
    failed: 0,
    asked: 40,
    done: 40,
    seeds_done: [1],
    paths: { groups: [] },
  });
  const v = {
    choices: [],
    shown: { choices: ["fx/wait", "fx/ask", "fx/skip", "fx/start"].map(choice), lead: { question: lead, outcome: "yes" }, unread: [] },
  } as unknown as Comparison;
  const head = renderToStaticMarkup(<Outcomes v={v} />).split("</thead>")[0];
  const colours = [...head.matchAll(/class="sw (s\d+)"/g)].map((m) => m[1]);
  expect(colours).toHaveLength(4);
  expect(new Set(colours).size).toBe(4);
  const css = (file: string) => readFileSync(join(import.meta.dirname, "../src/styles", file), "utf8");
  for (const c of colours) {
    expect(css("app.css")).toContain(`.${c} { --c: var(--${c}); }`);
    expect(css("tokens.css").match(new RegExp(`--${c}:`, "g"))).toHaveLength(3);
  }
});

// QA of the field demo: "If Hours per upload were 2 instead of 4, … would lead" had no full stop.
test("a note shown as a sentence starts with a capital and ends with a full stop", () => {
  expect(said("if Hours per upload were 2 instead of 4, Ask for a signal check would lead")).toBe(
    "If Hours per upload were 2 instead of 4, Ask for a signal check would lead.",
  );
  expect(said("There is no clear lead after 40 paired runs. Check whether it matters.")).toBe(
    "There is no clear lead after 40 paired runs. Check whether it matters.",
  );
});

// UI audit: Model health listed all 13 triggers as "Name · active / 0 dismissed of 0." and
// four rows of "—" before anything was scored.
test("model health names only triggers that need a look, and no empty figures", () => {
  const triggers = [
    { trigger: "advisor/described", mode: "active", of: 1, dismissed: 0 },
    { trigger: "delivery/late", mode: "active", of: 0, dismissed: 0 },
    { trigger: "people/no_reply", mode: "off", of: 3, dismissed: 3 },
  ];
  const health = (scored: number) =>
    renderToStaticMarkup(<ModelHealth v={{ scored, triggers, health: [] }} busy={false} on={() => {}} />).replace(/<[^>]+>/g, " ");
  const empty = health(0);
  expect(empty).toContain("No forecast scored in 30 days.");
  expect(empty).not.toContain("Brier score");
  expect(empty).toMatch(/2 active, none dismissed/);
  expect(empty).not.toContain("0 dismissed of");
  expect(empty).toMatch(/No reply · off\s+3 dismissed of 3\./);
  expect(empty).toContain("Switch on");
  expect(health(4)).toContain("Brier score");
});

// UI audit: "Check-ins · Due now" sat above "Weekly review · Mon 21 Dec", six days away,
// with nothing due.
test("the panel says due now only when a check-in is due", () => {
  expect(comingNote(0)).toBe("Next 7 days");
  expect(comingNote(2)).toBe("Due now");
});

// Today gave the older of two times for both sources, beside a page that said otherwise.
test("each source your agent reads says when it was read, and those read together say it once", () => {
  const [mail, chat] = [{ name: "outlook", read: "1 h ago" }, { name: "slack", read: "5 h ago" }];
  expect(lastRead([mail])).toBe("Last read from outlook 1 h ago. ");
  expect(lastRead([mail, chat])).toBe("Last read from outlook 1 h ago and slack 5 h ago. ");
  expect(lastRead([mail, { ...chat, read: mail.read }])).toBe("Last read from outlook and slack 1 h ago. ");
});

// Your calendar and the days somebody is away were in the records, and Today named neither.
test("what comes up says when, what and with whom, and the first few show", () => {
  const subjects = { maya: { name: "Maya Lin", kind: "people/person" }, dan: { name: "Dan Ortiz", kind: "people/person" } };
  const coming = [
    { from: "2026-12-14T10:00:00Z", title: "Harbour walk", with: ["maya", "dan", "kim", "ana", "tomas"] },
    { from: "2026-12-14T15:00:00Z", title: "Shelf check", with: [] },
    { from: "2026-12-15", until: "2026-12-17", with: ["dan"] },
    { from: "2026-12-16", title: "Quay closed", with: [] },
    { from: "2026-12-16T09:00:00Z", title: "Oar count", with: ["dan"] },
    { from: "2026-12-18T09:00:00Z", title: "Weekly review", with: [] },
  ];
  const html = (checks: Parameters<typeof ComingUp>[0]["checks"]) =>
    renderToStaticMarkup(<ComingUp coming={coming} checks={checks} subjects={subjects} />);
  const rows = html([]).match(/<li>.*?<\/li>/g)!.map((row) => row.replace(/<[^>]+>/g, "|").replace(/\|+/g, "|"));
  expect(rows).toHaveLength(5);
  expect(rows[0]).toMatch(/^\|\w{3} 14 Dec \d\d:\d\d\|Harbour walk · \|Maya Lin\|, \|Dan Ortiz\|, \|Kim\| and 2 more\|$/);
  expect(rows[1]).toMatch(/\|Shelf check\|$/);
  expect(rows[2]).toBe("|15 Dec to 17 Dec|Dan Ortiz| is away|");
  expect(rows[3]).toBe("|16 Dec|Quay closed|");
  expect(html([])).toContain('href="/world?focus=dan&amp;open=1"');
  expect(html([])).toContain("Show all 6");
  // A check-in that prepares a meeting names it already, above the list.
  const prepared = { title: "Harbour walk", start: "2026-12-14T10:00:00Z", people: [], to_raise: [] };
  expect(html([{ meeting: prepared }])).not.toContain("Harbour walk");
  expect(renderToStaticMarkup(<ComingUp coming={[]} checks={[]} subjects={{}} />)).toContain("Nothing in the next 7 days.");
});

// "Your message is still awaiting a reply." said neither whose reply nor to which message.
test("a check-in about a message says whom you wait for and shows the message", () => {
  const citation = { record: "m1", from: "You", source: "outlook", at: "2026-12-20T17:20:00Z" };
  const html = renderToStaticMarkup(<Waits on={{ quote: "Did the relay parts arrive?", citation }} who="Dan Ortiz" />);
  expect(html.replace(/<[^>]+>/g, "")).toMatch(/^Dan Ortiz · Did the relay parts arrive\? · You · outlook · \d+ Dec/);
  expect(html).toContain('href="/sources?record=m1"');
  expect(renderToStaticMarkup(<Waits who="Dan Ortiz" />)).toBe("");
});

// UI audit: every choice of a situation you described read "One option to compare.", each
// other one the name of the rule that raised it ("Available for unanswered ask."), and
// the Today subtitle repeated the held-back note that each card already gives.
test("a choice has no filler line, and Today's subtitle counts", () => {
  const move = (trigger: string) => ({ choice: "wait", about: "Wait", why: "a move the pack lists for " + trigger, role: "move", opens: [], not_forecast: [] });
  expect(rationale(move("advisor/described"))).toBe("");
  expect(rationale(move("delivery/late"))).toBe("");
  expect(todayCounts(0, 1, 1)).toBe("1 held back · 1 open action item.");
  expect(todayCounts(2, 0, 3)).toBe("2 to decide · 3 open action items.");
  expect(todayCounts(0, 0, 0)).toBe("Nothing to decide · 0 open action items.");
});

// #274: a coding-agent session waiting for your answer is listed under "You owe", with
// its name, its question and how long it has waited, though you owe no item.
test("a session waiting for your answer is listed under You owe", () => {
  const asked = new Date(Date.now() - 3 * 3_600_000).toISOString();
  const waiting = [{
    record: "e1",
    thread: "claude-code:5f0c1d2e",
    name: "Claude Code session “Kite launch page” in kite",
    question: "Should I deploy it to staging now, or wait for Maya's review?",
    asked_at: asked,
  }];
  const text = renderToStaticMarkup(<Items items={[]} subjects={{}} waiting={waiting} />).replace(/<[^>]+>/g, " ");
  expect(text).toContain("Claude Code session “Kite launch page” in kite");
  expect(text).toContain("Should I deploy it to staging now, or wait for Maya&#x27;s review?");
  expect(text).toContain("Asked 3 h ago");
  expect(text).not.toContain("Nothing open.");
  expect(renderToStaticMarkup(<Items items={[]} subjects={{}} />)).toContain("Nothing open.");
});

// #266. Compare named the pack's choices and question, not the ones you wrote.
test("Compare heads each choice with your words, and puts your question first when a rule answers it", () => {
  const lead = "people/replies_within-v1";
  const choice = (id: string) => ({
    choice: id,
    lead: { share: 0.5, low: 0.4, high: 0.6 },
    questions: [{ template: lead, shares: { yes: 0.5, no: 0.5 }, not_yet: 0, void: 0 }],
    failed: 0,
    asked: 40,
    done: 40,
    seeds_done: [1],
    paths: { groups: [] },
  });
  const v = {
    choices: [
      { choice: "people/person_send_now", about: "send them the message now", said: "Ask today" },
      { choice: "people/person_do_nothing", about: "do nothing", said: "Wait" },
      { choice: "people/person_ask_them", about: "ask them what they think before deciding" },
    ],
    questionText: { [lead]: "do they reply within two days?" },
    predict: { text: "Will Dan answer within two days?", answered_by: lead },
    shown: {
      choices: ["people/person_send_now", "people/person_do_nothing", "people/person_ask_them"].map(choice),
      lead: { question: lead, outcome: "yes" },
      unread: [],
    },
  } as unknown as Comparison;
  const text = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
  const [head, body] = renderToStaticMarkup(<Outcomes v={v} />).split("</thead>");
  expect(text(head)).toMatch(/Ask today .*Wait .*Ask them what they think before deciding/);
  expect(text(body.split("</tr>")[0])).toMatch(/^ ?Will Dan answer within two days\? Answered as “Do they reply within two days\?” · Yes/);
});

// #259. One result says almost nothing about a lesson.
test("a lesson with fewer than ten scored uses shows its counts with too few to judge", () => {
  const lesson = { text: "When Maya is asked on a Friday, expect the reply on Monday.", origin: "ledger", retired: false };
  expect(lessonRecord({ ...lesson, helped: 0, harmed: 1, too_few: true })).toBe("ledger · Helped 0 · harmed 1 · too few to judge");
  expect(lessonRecord({ ...lesson, helped: 9, harmed: 1, too_few: false })).toBe("ledger · Helped 9 · harmed 1");
  expect(lessonRecord({ ...lesson, helped: 4, harmed: 6, retired: true, too_few: false })).toBe("ledger · Helped 4 · harmed 6 · retired");
});

// Issue 275: the status note cited "Source 1 · Maya@example.org", an address with a capital.
test("a source's sender keeps an address as written, and a name starts with a capital", () => {
  expect(sourceLabel({ from: "maya@example.org", source: "demo-mail", at: "2026-12-07T10:00:00Z" })).toMatch(
    /^maya@example\.org · demo-mail · /,
  );
  expect(sourceLabel({ from: "maya", source: "chat", at: "2026-12-07T10:00:00Z" })).toMatch(/^Maya · chat · /);
  expect(sourceLabel({ from: "me", source: "chat", at: "2026-12-07T10:00:00Z" })).toMatch(/^You · chat · /);
});
