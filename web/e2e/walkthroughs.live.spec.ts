// The captioned walkthroughs of the features added in December (docs/media/demos). Each
// test runs the production binary on a fresh folder of invented records and checks every
// claim its captions make. `./start replay NAME` plays one at reading pace, and
// REHEARSAL_RECORD_DEMOS=1 records it with the time each caption starts.
import { expect, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";
import { moreViews } from "./walk";
import { film } from "./film";

const ROOT = join(import.meta.dirname, "..", "..");
const DAY = 86_400_000;
const ME = "sam@example.com";
const at = (days: number) => new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z";

/** A fresh data folder and the CLI on it. The server stops and the folder goes at the end. */
function folder(name: string) {
  const data = mkdtempSync(join(tmpdir(), `rehearsal-${name}-`));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input, timeout: 120_000 });
  const interview = (...answers: string[]) => cli(["intake"], [...answers, "yes", ""].join("\n"));
  const put = (file: string, text: string) => {
    mkdirSync(join(data, "kinds"), { recursive: true });
    writeFileSync(join(data, "kinds", file + ".yaml"), text);
  };
  const open = async (page: Page, address: string) => {
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL(address, page.url()).href);
  };
  const close = () => {
    try {
      cli(["down"]);
    } finally {
      removeFolder(data);
    }
  };
  return { data, cli, interview, put, open, close };
}

/** No request leaves 127.0.0.1, and nothing errs in the page. */
function guard(page: Page) {
  const problems: string[] = [];
  page.on("pageerror", (e) => problems.push(String(e)));
  page.on("request", (r) => {
    const url = new URL(r.url());
    if (url.protocol.startsWith("http") && url.hostname !== "127.0.0.1") problems.push(url.href);
  });
  return problems;
}

const knowledgeMap = (page: Page) => page.getByRole("region", { name: "Knowledge map" });

// 17 · The whole map in levels (#164), importance (#167) and quiet entities (#169).
test("walkthrough: the whole map opens on its groups and narrows to one entity", async ({ page }, info) => {
  test.setTimeout(420_000);
  const f = await film(page, info);
  const world = folder("walk-levels");
  const problems = guard(page);
  // Five kinds and 500 invented entities, four links each. 30 people wrote lately, 30
  // only long ago, and 100 never.
  const GROUPS: [kind: string, many: number, first: string[], last: string[]][] = [
    ["boat", 20, ["Heron", "Otter", "Swift", "Plover", "Wren"], ["One", "Two", "Three", "Four"]],
    ["person", 160, ["Maya", "Dan", "Tomas", "Eli", "Priya", "Noor", "Lena", "Ravi", "Ines", "Jonas"], ["Reed", "Marsh", "Holt", "Lind", "Vale"]],
    ["project", 190, ["Cedar", "Reed", "Gauge", "North", "Mill", "Orchard", "Quay", "Harbor", "Lantern", "Willow"], ["survey", "bridge", "house", "weir", "footpath"]],
    ["site", 80, ["Upper", "Lower", "East", "West", "Old"], ["field", "dock", "yard", "lock", "pond"]],
    ["team", 50, ["River", "Map", "Boat", "Field", "Night"], ["crew", "desk", "group", "watch"]],
  ];
  const ALL = GROUPS.flatMap(([kind, many, first, last]) => Array.from({ length: many }, (_, n) => {
    const round = Math.trunc(n / (first.length * last.length));
    const name = `${first[n % first.length]} ${last[Math.trunc(n / first.length) % last.length]}${round ? " " + (round + 1) : ""}`;
    return { id: `${kind}-${String(n).padStart(3, "0")}`, kind, name };
  }));
  const address = (e: { id: string }) => e.id + "@example.org";
  try {
    world.cli(["scope", "add", "demo-mail"]);
    const people = ALL.filter((e) => e.kind === "person");
    for (const p of people.slice(0, 60)) world.cli(["scope", "allow", "demo-mail", "person", address(p)]);
    for (const [kind] of GROUPS) if (kind !== "person") world.put("kind-" + kind, `kind: ${kind}\nabout: An invented ${kind}, such as ${ALL.find((e) => e.kind === kind)!.name}\n`);
    let seed = 7;
    const pick = (from: typeof ALL, not: string[]) => {
      for (;;) {
        seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
        const one = from[Math.trunc(seed / 65_536) % from.length];
        if (!not.includes(one.id)) return one.id;
      }
    };
    for (const e of ALL) {
      const own = ALL.filter((other) => other.kind === e.kind);
      const to = [e.id];
      for (const from of [own, own, ALL, ALL]) to.push(pick(from, to));
      const links = to.slice(1).map((other, n) => `  - {to: ${other}, label: ${n < 2 ? "Works with" : "Depends on"}, direction: up, strength: ${["strong", "medium", "weak"][n % 3]}, since: 2026-11-01T00:00:00Z}\n`);
      const kind = e.kind === "person" ? "people/person" : "yours/" + e.kind;
      const keys = e.kind === "person" ? `, keys: {email: ${address(e)}}` : "";
      world.put("at-" + String(ALL.indexOf(e)).padStart(3, "0"), `name: ${e.name}\nentity: {id: ${e.id}, kind: ${kind}${keys}}\nlinks:\n${links.join("")}`);
    }
    const letters = people.slice(0, 60).flatMap((p, n) => Array.from({ length: n === 0 ? 4 : 1 }, (_, m) => ({
      type: "message", native_id: `m${n}-${m}`, thread_id: `t${n}-${m}`, source_ts: at(n < 30 ? 1 + m : 120), sender_id: address(p), is_from_self: false,
      subject: n === 0 ? ["Gauge readings", "Gauge readings", "Site plan", "Keys"][m] : "Cedar survey",
      body_text: "The crossing is clear.", recipients: { to: [ME], cc: [] },
    })));
    world.cli(["ingest", "--stdin"], JSON.stringify({ source: "demo-mail", account_id: ME, records: letters }));

    const map = knowledgeMap(page);
    const board = (name: string) => map.getByRole("region", { name, exact: true });
    const bubble = (group: string) => board("Map").getByRole("link", { name: new RegExp(`^${group}, `) });
    const inside = (name: string) => board(name).getByRole("group", { name, exact: true }).locator("[data-node]");
    const crumbs = map.getByRole("navigation", { name: "Breadcrumb" });
    const detail = map.getByRole("region", { name: "Selected context" });
    // The first read of World adds the 500 entities from their files.
    await world.open(page, "/world");
    await expect(board("Map")).toBeVisible({ timeout: 120_000 });

    await f.step("Every group", "World opens on five groups. A larger bubble holds more people and things.", async () => {
      await board("Map").evaluate((el) => el.scrollIntoView({ block: "center", behavior: "smooth" }));
      await page.waitForTimeout(800);
      await expect(map.locator("[data-group]")).toHaveCount(5);
      const sizes: number[] = [];
      for (const [kind, many] of [...GROUPS].sort((a, b) => a[1] - b[1])) {
        await expect(bubble(kind)).toContainText(String(many));
        sizes.push((await bubble(kind).boundingBox())!.width);
      }
      expect(sizes).toEqual([...sizes].sort((a, b) => a - b));
      expect(new Set(sizes).size).toBe(5);
    }, { seconds: 4 });

    await f.step("Quiet", "160 people. 30 have gone quiet, so they are counted but not drawn.", async () => {
      await expect(bubble("person")).toContainText("160");
      await expect(bubble("person")).toContainText("30 quiet");
      await bubble("person").hover();
    }, { seconds: 4, focus: bubble("person") });

    await f.step("One group", "Open the projects. The 24 that matter most right now are drawn first.", async () => {
      await bubble("project").click();
      await expect(crumbs).toHaveText("Map › project");
      await expect(board("project")).toContainText("24 of 190 inside");
      await expect(inside("project")).toHaveCount(24);
      // The 24 drawn have the highest scores in the group.
      const view = await page.evaluate(() => fetch("/view/world").then((r) => r.json()));
      const nodes: { id: string; group: string; score: number }[] = view.panels.graph.data.nodes;
      const drawn = new Set(await inside("project").evaluateAll((all) => all.map((el) => el.getAttribute("data-node"))));
      const projects = nodes.filter((n) => n.group === "yours/project");
      const lowest = Math.min(...projects.filter((n) => drawn.has(n.id)).map((n) => n.score));
      expect(Math.max(...projects.filter((n) => !drawn.has(n.id)).map((n) => n.score))).toBeLessThanOrEqual(lowest);
      await board("project").locator(".km-guide").evaluate((el) => el.scrollIntoView({ block: "end", behavior: "smooth" }));
    }, { seconds: 4 });

    await f.step("At the edge", "Faded marks at the edge come from other groups that link in.", async () => {
      const edge = map.getByRole("group", { name: "From other groups" }).locator("[data-node]");
      await expect(edge.first()).toBeVisible();
      expect(await edge.first().locator(".ml-dot").evaluate((el) => Number(getComputedStyle(el).opacity))).toBeLessThan(0.6);
      await edge.first().hover();
    }, { seconds: 4 });

    const first = inside("project").first();
    const called = (await first.getAttribute("aria-label"))!;
    await f.step("One project", "Select the first project. Its details and rank open beside the map.", async () => {
      await first.click();
      await expect(crumbs).toHaveText("Map › project › " + called);
      await expect(map.getByRole("group", { name: "Attached to " + called })).toBeVisible({ timeout: 30_000 });
      await expect(detail.getByRole("heading", { name: called, exact: true })).toBeVisible();
      await expect(detail).toContainText(/Ranks \d+ of \d+\./);
    }, { seconds: 4 });

    const how = map.locator(".km-importance");
    await f.step("Importance", "Importance counts open work, links and records. It measures no one.", async () => {
      await how.getByText("How importance works", { exact: true }).click();
      await expect(how.locator("tbody td:nth-child(2)")).toHaveText(["40", "30", "15", "15"]);
      await expect(how).toContainText("It does not measure anyone.");
      await how.scrollIntoViewIfNeeded();
    }, { seconds: 4, focus: how });

    await f.step("Search", "Search for a topic. It opens at the person with most of its records.", async () => {
      await how.getByText("How importance works", { exact: true }).click();
      const field = map.getByRole("searchbox", { name: "Find a name, a group or a topic" });
      await field.scrollIntoViewIfNeeded();
      await field.pressSequentially("gauge read", { delay: 60 });
      await map.locator(".km-results").getByRole("button", { name: "Show the topic Gauge readings at Maya Reed", exact: true }).click();
      await expect(crumbs).toHaveText("Map › person › Maya Reed");
      await expect(detail.getByRole("heading", { name: "Gauge readings" })).toBeVisible({ timeout: 30_000 });
      await expect(detail).toContainText("2 records");
    }, { seconds: 4 });

    await f.step("Back up", "Escape goes up one level at a time, back to every group.", async () => {
      await page.keyboard.press("Escape");
      await expect(crumbs).toHaveText("Map › person");
      await page.waitForTimeout(700);
      await page.keyboard.press("Escape");
      await expect(board("Map")).toBeVisible();
      await expect(page).toHaveURL(/\/world$/);
    }, { seconds: 3 });
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});

/** A date as the details write it: "14 Dec", with the year only when it is not this one. */
const day = (days: number) => {
  const d = new Date(at(days));
  const year = d.getFullYear() === new Date().getFullYear() ? "" : " " + d.getFullYear();
  return d.getDate() + " " + d.toLocaleDateString("en", { month: "short" }) + year;
};

// 18 · One person's details beside the map (#166), expanded in place (#165), and a quiet
// contact (#169).
test("walkthrough: Maya's details say what is active and attached, and expanding her moves nothing", async ({ page }, info) => {
  test.setTimeout(300_000);
  const f = await film(page, info);
  const world = folder("walk-maya");
  const problems = guard(page);
  const writes: string[] = [];
  page.on("request", (r) => {
    if (r.method() !== "GET") writes.push(new URL(r.url()).pathname);
  });
  const maya = "maya@example.org";
  const message = (from: string, days: number, subject: string, body_text: string, more = {}) => ({
    type: "message", native_id: subject + days, source_ts: at(days), thread_id: subject, sender_id: from, subject, body_text,
    recipients: { to: [ME], cc: [] }, is_from_self: false, ...more,
  });
  try {
    world.cli(["scope", "add", "demo-mail"]);
    for (const who of ["maya", "tomas"]) world.cli(["scope", "allow", "demo-mail", "person", who + "@example.org"]);
    world.cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: ME,
      records: [
        message(maya, 1, "Section two", "Could you send me the depth readings for section two?"),
        message(maya, 2, "Cedar river survey", "The marked-up draft is at https://docs.example.org/cedar/section-one.", {
          attachments: [{ name: "crossings.csv", media_type: "text/csv", data: Buffer.from("site,depth\nNorth,3\n").toString("base64") }],
        }),
        message(maya, 4, "Site map", "The gauge positions are on https://maps.example.org/cedar?layer=gauges."),
        ...Array.from({ length: 20 }, (_, n) => message(maya, 6 + n, "Cedar river survey", `Field note ${20 - n}: the crossing is clear.`)),
        message("tomas@example.org", 90, "Boat store", "The oars are back in the store."),
      ],
    }));
    world.interview("Maya reviews the river survey.", "person", "Maya", "I asked Maya to check the last draft.", "When the draft was ready",
      "Replied that afternoon", maya, "demo-mail");
    world.interview("Tomas looks after the boats.", "person", "Tomas", "I asked Tomas about the oars.", "When the season ended",
      "Put the boats away", "tomas@example.org", "demo-mail");
    world.interview("Cedar is the river survey project.", "thing", "Cedar", "work/project", "A milestone slips", "Maya reviews the draft",
      "Will it land on time?", "demo-mail");
    world.interview("Maya reviews Cedar before publication.", "link", "Reviews", "maya", "cedar", "up", "medium");
    world.cli(["recommend", "Should I ask Maya to review section two today?", "--about", "maya", "--wait", "0"]);

    await world.open(page, "/world?focus=maya");
    const map = knowledgeMap(page);
    const detail = map.getByRole("region", { name: "Selected context" });
    const pins = () => map.locator(".km-pin").evaluateAll((all) => all.map((p) => p.getAttribute("aria-label") + (p as HTMLElement).style.cssText));
    await expect(detail.getByRole("heading", { name: "Maya", exact: true })).toBeVisible({ timeout: 60_000 });
    writes.length = 0;

    await f.step("Active", "Maya is active. Her last record arrived yesterday.", async () => {
      await expect(detail).toContainText("Active");
      await expect(detail).toContainText("Last record " + day(1));
    }, { seconds: 3, focus: detail });

    await f.step("What is open", "23 records, 1 open decision and 1 open request. She ranks first.", async () => {
      await expect(detail).toContainText("23 records · 1 statement · 1 link · 1 open decision · 1 open request or promise");
      await expect(detail).toContainText(/Ranks 1 of \d+\./);
    }, { seconds: 4, focus: detail });

    const threads = detail.getByRole("group", { name: "Threads" });
    await f.step("Read more", "Her threads, files and links are listed. None of them is opened.", async () => {
      await detail.getByRole("group", { name: "Files" }).evaluate((el) => el.scrollIntoView({ block: "center", behavior: "smooth" }));
      await expect(threads.getByRole("listitem")).toHaveCount(3);
      await expect(detail.getByRole("group", { name: "Files" })).toContainText("crossings.csv");
      await expect(detail.getByRole("group", { name: "Links" })).toContainText("https://maps.example.org/cedar?layer=gauges");
      await expect(detail.locator('a[href*="example.org"]')).toHaveCount(0);
    }, { seconds: 4, focus: detail });

    const place = await pins();
    const mayaPin = map.getByRole("button", { name: "person · Maya" });
    const ring = map.getByRole("group", { name: "Attached to Maya" });
    await f.step("Expand", "Expand Maya. What is attached opens around her, by type.", async () => {
      await map.scrollIntoViewIfNeeded();
      await mayaPin.click();
      await expect(mayaPin).toHaveAttribute("aria-expanded", "true");
      const records = ring.getByRole("region", { name: "Records", exact: true });
      await expect(records.locator("header span")).toHaveText("23");
      await expect(records).toContainText("Newest first");
    }, { seconds: 4 });

    const cedar = detail.getByRole("region", { name: "About Cedar" });
    await f.step("Beside the map", "Fold her and choose Cedar. Its details open beside her map.", async () => {
      await page.keyboard.press("Escape");
      await expect(ring).toHaveCount(0);
      expect(await pins()).toEqual(place);
      await map.getByRole("button", { name: /^Reviews · Cedar/ }).click();
      await expect(cedar.locator(".km-state")).toContainText("Active");
      await expect(cedar).toContainText("No record yet");
      await expect(page).toHaveURL(/focus=maya/);
    }, { seconds: 4 });

    const quiet = map.getByRole("switch", { name: "Show quiet ones" });
    await f.step("Quiet", "Tomas last wrote 90 days ago, so he is hidden. Search still finds him.", async () => {
      await page.keyboard.press("Escape");
      await expect(map).toContainText("1 quiet hidden");
      await expect(quiet).not.toBeChecked();
      await map.getByRole("searchbox").pressSequentially("Tomas", { delay: 60 });
      await expect(map.getByRole("button", { name: "Show Tomas" })).toContainText("Quiet since " + day(90));
      await map.getByRole("button", { name: "Show Tomas" }).click();
      await expect(detail.locator(".km-state")).toHaveText(`Quiet since ${day(90)}Last record ${day(90)}`);
      await expect(quiet).toBeChecked();
    }, { seconds: 4 });
    expect(writes).toEqual([]);
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});

// 19 · Leads: who should talk (#187), a missing link (#170), and how a link is known (#168).
test("walkthrough: leads say who should talk and which link is missing, and add nothing without you", async ({ page }, info) => {
  test.setTimeout(300_000);
  const f = await film(page, info);
  const world = folder("walk-leads");
  const problems = guard(page);
  const mail = (from: string, days: number, subject: string, to: string[] = []) => ({
    type: "message", native_id: from + subject + days, source_ts: at(days), thread_id: subject + days, sender_id: from + "@example.org", subject,
    body_text: "An invented line about " + subject + ".", recipients: { to: [ME, ...to.map((who) => who + "@example.org")], cc: [] }, is_from_self: false,
  });
  const post = (from: string, days: number, channel: string, said: string) => ({
    type: "message", native_id: from + channel + days, source_ts: at(days), thread_id: channel + days, channel_id: channel,
    sender_id: from + "@example.org", body_text: said, recipients: { to: [], cc: [] }, is_from_self: false,
  });
  try {
    world.cli(["scope", "add", "demo-mail"]);
    world.cli(["scope", "add", "demo-chat"]);
    for (const who of ["maya", "dan"]) world.cli(["scope", "allow", "demo-mail", "person", who + "@example.org"]);
    for (const who of ["ann", "cal"]) world.cli(["scope", "allow", "demo-chat", "person", who + "@example.org"]);
    world.cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: ME,
      records: ["North bank", "South bank", "Crossing", "Weir", "Ford"].map((subject, n) => mail("maya", 10 - n, subject, ["dan"])),
    }));
    world.cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-chat", account_id: ME,
      records: [
        post("ann", 6, "C-tide", "The tide plan is at https://docs.example.org/tide-plan"),
        post("cal", 4, "C-mill", "I changed https://docs.example.org/tide-plan this morning."),
        post("cal", 3, "C-mill", "See https://docs.example.org/tide-plan before Friday."),
      ],
    }));
    // Each does something different, so no statement fits anyone.
    for (const [id, name, source, when, then] of [
      ["maya", "Maya", "demo-mail", "When the survey was due", "Replied that afternoon"],
      ["dan", "Dan", "demo-mail", "When a reading was missing", "Went back to the bank"],
      ["ann", "Ann", "demo-chat", "When the tide plan changed", "Posted it in the channel"],
      ["cal", "Cal", "demo-chat", "When a date moved", "Edited the plan the same day"],
    ]) {
      world.interview(`${name} works on the river survey.`, "person", name, `I asked ${name} about the survey.`, when, then, id + "@example.org", source);
    }
    await world.open(page, "/world?focus=ann");
    const found = page.locator('[data-panel="world.found"]');
    const group = (name: string) => found.getByRole("region", { name, exact: true });
    const map = knowledgeMap(page);
    await expect(group("Should talk")).toBeVisible({ timeout: 60_000 });

    await f.step("Leads", "World lists leads found in your records. Each is worth a look, not a fact.", async () => {
      await found.scrollIntoViewIfNeeded();
      await expect(group("Should talk").getByRole("heading", { level: 3 })).toHaveText("Should talk · 1");
      await expect(group("Missing link").getByRole("heading", { level: 3 })).toHaveText("Missing link · 1");
      await expect(found.getByText("Worth a look. Not a fact.").first()).toBeVisible();
    }, { seconds: 5, focus: found });

    const talk = group("Should talk").locator(".prop > div").filter({ hasText: "Ann and Cal" });
    await f.step("Should talk", "Ann and Cal share one document, but nothing passes between them.", async () => {
      await talk.scrollIntoViewIfNeeded();
      await expect(talk).toContainText("They share the link https://docs.example.org/tide-plan in 3 records. No record between them in 60 days.");
    }, { seconds: 4, focus: talk });

    await f.step("Behind it", "Look opens the three records behind the lead.", async () => {
      await talk.getByRole("button", { name: "Look" }).click();
      const behind = talk.getByRole("region", { name: "Behind Ann and Cal" });
      await expect(behind).toContainText("Records · 3");
      await expect(behind.getByRole("listitem")).toContainText(["before Friday", "this morning", "The tide plan is at"]);
    }, { seconds: 3, focus: talk });

    await f.step("How it is known", "On the map the pair is in common: seen in records, not confirmed.", async () => {
      await map.scrollIntoViewIfNeeded();
      await map.getByRole("button", { name: /Same link in 3 records/ }).click();
      const claim = map.locator(".km-claim").filter({ hasText: "Ann ↔ Cal" });
      await expect(claim).toContainText("Seen in records, not confirmed as a relation");
      await expect(claim).toContainText("No influence is implied");
    }, { seconds: 4 });

    await page.goto(new URL("/world?focus=maya", page.url()).href);
    const pair = group("Missing link").locator(".prop > div").filter({ hasText: "Dan and Maya" });
    await expect(pair).toBeVisible({ timeout: 60_000 });
    await f.step("Missing link", "Dan and Maya are on 5 records together, with no link between them.", async () => {
      await pair.scrollIntoViewIfNeeded();
      await expect(pair).toContainText("5 shared topics, with no link you confirmed.");
      await pair.getByRole("button", { name: "Look" }).click();
      await expect(pair.getByRole("region", { name: "Behind Dan and Maya" })).toContainText("Records · 5");
    }, { seconds: 4, focus: pair });

    const form = page.locator("form.interview");
    const drafts = page.locator('[data-panel="world.intake"]');
    await f.step("Draft", "Draft a link from the lead. It stays a draft until you confirm it.", async () => {
      await pair.getByRole("button", { name: "Draft a link" }).click();
      await expect(form.locator("select[name=from]")).toHaveValue("dan");
      await expect(form.locator("select[name=to]")).toHaveValue("maya");
      await form.getByLabel("Describe it in one sentence").pressSequentially("Dan checks what Maya measures.", { delay: 25 });
      await form.getByLabel("Name", { exact: true }).pressSequentially("checks for", { delay: 25 });
      await form.getByRole("button", { name: "Save draft" }).click();
      await expect(pair).toHaveCount(0);
      await expect(drafts).toContainText("Dan → Maya");
      await drafts.scrollIntoViewIfNeeded();
    }, { seconds: 4, focus: drafts });

    const relations = map.locator(".relation-list");
    await f.step("Confirm", "Confirm it. Now the link is on the map, and the lead is gone.", async () => {
      await drafts.getByRole("button", { name: "Confirm" }).click();
      await expect(relations).toContainText("Dan → Maya · checks for");
      await expect(relations).not.toContainText("not confirmed");
      await expect(group("Missing link")).toHaveCount(0);
      await map.scrollIntoViewIfNeeded();
    }, { seconds: 4 });
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});

// 20 · World drafts itself from records (#184), with identifiers (#183) and duplicate
// names (#186).
test("walkthrough: drafted things wait for a yes, and a second name for one project can be merged and undone", async ({ page }, info) => {
  test.setTimeout(300_000);
  const f = await film(page, info);
  const world = folder("walk-drafts");
  const problems = guard(page);
  const hours = (n: number) => new Date(Date.now() - n * 3_600_000).toISOString().slice(0, 19) + "Z";
  const said = [
    "Harbor billing migration moves every invoice to the new ledger.",
    "Harbor billing migration is blocked on the key rotation.",
    "Quay platform team owns the cutover. Plan: https://docs.example.org/cutover-plan",
    "Can the Quay platform team read the Cutover plan at https://docs.example.org/cutover-plan",
  ];
  try {
    world.cli(["pack", "add", join(ROOT, "packs/people")]);
    world.cli(["pack", "add", join(ROOT, "packs/work")]);
    world.cli(["scope", "add", "demo-chat"]);
    world.cli(["scope", "allow", "demo-chat", "person", "maya@example.org"]);
    const { stored } = JSON.parse(world.cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-chat", account_id: ME,
      records: said.map((body_text, n) => ({
        type: "message", native_id: "msg-" + n, source_ts: hours(n + 1), sender_id: "maya@example.org",
        recipients: { to: [ME], cc: [] }, is_from_self: false, channel_id: n < 2 ? "C-harbor" : "C-quay", body_text,
      })),
    })));
    const cite = (n: number, excerpt: string) => ({ record: stored.find((r: { native_id: string }) => r.native_id === "msg-" + n).id, excerpt });
    const harbor = { kind: "project", name: "Harbor billing migration", summary: said[0], identifiers: [{ field: "channel_id", value: "C-harbor" }],
      records: [cite(0, "Harbor billing migration"), cite(1, "Harbor billing migration is blocked")] };
    // What an agent hands in after reading the four messages.
    writeFileSync(join(world.data, "drafts.json"), JSON.stringify({
      things: [
        harbor,
        { kind: "team", name: "Quay platform team", summary: "Quay platform team owns the cutover.", records: [cite(2, "Quay platform team"), cite(3, "Quay platform team")] },
        { kind: "document", name: "Cutover plan", summary: "Can the Quay platform team read the Cutover plan",
          identifiers: [{ field: "link_address", value: "https://docs.example.org/cutover-plan" }], records: [cite(2, "Plan"), cite(3, "Cutover plan")] },
      ],
      statuses: [{ about: "Harbor billing migration", status: "blocked", ...cite(1, said[1]) }],
    }));
    expect(JSON.parse(world.cli(["intake", "draft", join(world.data, "drafts.json"), "--json"])).drafted)
      .toEqual(["Harbor billing migration", "Quay platform team", "Cutover plan"]);

    await world.open(page, "/world");
    const found = page.locator('[data-panel="world.found"]');
    const fresh = found.getByRole("region", { name: "Not in World yet" });
    const statements = found.getByRole("region", { name: "Statements to confirm" });
    const row = (name: string) => fresh.locator(".prop > div").filter({ has: page.locator("b", { hasText: name }) });
    await expect(row("Harbor billing migration")).toBeVisible({ timeout: 60_000 });

    await f.step("Drafted", "An agent read four chat messages and drafted a project, a team and a plan.", async () => {
      await fresh.scrollIntoViewIfNeeded();
      for (const name of ["Harbor billing migration", "Quay platform team", "Cutover plan"]) await expect(row(name)).toBeVisible();
      await expect(statements).toHaveCount(0);
      await expect(page.locator('[data-panel="world.graph"]')).not.toContainText("Harbor billing migration");
    }, { seconds: 5, focus: fresh });

    await f.step("Evidence", "Each draft quotes its records. Harbor’s come from one chat channel.", async () => {
      await expect(row("Harbor billing migration")).toContainText("“" + said[0] + "”");
      await expect(row("Harbor billing migration")).toContainText("2 records · Chat channel C-harbor");
      await row("Harbor billing migration").getByRole("button", { name: "Look" }).click();
      await expect(row("Harbor billing migration").getByRole("heading", { name: /^Records · / })).toHaveText("Records · 2");
    }, { seconds: 4, focus: fresh });

    await f.step("Your call", "Add Harbor and the cutover plan. Ignore the team.", async () => {
      await row("Harbor billing migration").getByRole("button", { name: "Add" }).click();
      await expect(row("Harbor billing migration")).toHaveCount(0);
      await row("Quay platform team").getByRole("button", { name: "Ignore" }).click();
      await expect(row("Quay platform team")).toHaveCount(0);
      await row("Cutover plan").getByRole("button", { name: "Add" }).click();
      await expect(row("Cutover plan")).toHaveCount(0);
    }, { seconds: 3 });

    await f.step("Status", "Its blocked status needs a second yes, and quotes where it came from.", async () => {
      await statements.scrollIntoViewIfNeeded();
      await expect(statements).toContainText("Harbor billing migration · blocked");
      await expect(statements).toContainText("“" + said[1] + "”");
      await statements.getByRole("button", { name: "Confirm" }).click();
      await expect(statements).toHaveCount(0);
    }, { seconds: 4, focus: found });

    const card = new URL("/world/project/harbor-billing-migration", page.url()).href;
    await f.step("The card", "Harbor’s card holds the status and the channel that ties records to it.", async () => {
      await page.goto(card);
      await expect(page.getByRole("region", { name: "Confirmed statements" })).toContainText("Status · blocked");
      const ids = page.getByRole("region", { name: "Matched in records by" });
      await expect(ids).toContainText("C-harbor");
      await ids.scrollIntoViewIfNeeded();
    }, { seconds: 4 });

    await f.step("Same thing?", "A later draft says “Harbor billing”. World asks before adding it.", async () => {
      writeFileSync(join(world.data, "short.json"), JSON.stringify({ things: [{ ...harbor, name: "Harbor billing", identifiers: [] }] }));
      world.cli(["intake", "draft", join(world.data, "short.json")]);
      await page.goto(new URL("/world", page.url()).href);
      const pair = found.locator(".prop > div").filter({ hasText: "Harbor billing and Harbor billing migration" });
      await expect(pair.getByRole("button")).toHaveText(["Same thing", "Part of", "Different"], { timeout: 60_000 });
      await expect(fresh.getByText("Harbor billing", { exact: true })).toHaveCount(0);
      await pair.scrollIntoViewIfNeeded();
    }, { seconds: 4, focus: found });

    await f.step("Merge", "Same thing merges the two names. Undo merge is one click away.", async () => {
      await found.locator(".prop > div").filter({ hasText: "Harbor billing and Harbor billing migration" }).getByRole("button", { name: "Same thing" }).click();
      await expect(found.getByRole("button", { name: "Undo merge" })).toBeVisible();
    }, { seconds: 4, focus: found });
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});

// 21 · "What happened today?" in one box (#156).
test("walkthrough: a day in your own words becomes a person, a project, a link and a decision", async ({ page }, info) => {
  test.setTimeout(240_000);
  const f = await film(page, info);
  const world = folder("walk-today");
  const problems = guard(page);
  const writes: string[] = [];
  page.on("request", (r) => {
    if (r.method() === "POST") writes.push(new URL(r.url()).pathname);
  });
  const box = page.locator('[data-panel="today.capture"]');
  const column = (name: string) => box.getByRole("region", { name });
  const button = (name: string) => box.getByRole("button", { name, exact: true });
  const ask = page.getByRole("dialog", { name: "A few things it does not say" });
  try {
    await world.open(page, "/");
    await expect(box).toBeVisible({ timeout: 60_000 });

    await f.step("Your words", "Describe the day in one box, the way you would say it.", async () => {
      await page.getByLabel(/in your words/).pressSequentially(
        "I met Maya about the survey, she promised the notes by Friday. Maya leads the Orchid project. Should I ask Maya to look at section two today?",
        { delay: 12 });
    }, { seconds: 4, focus: box });

    await f.step("Find people and decisions", "Find the people and decisions. It asks only for what your words leave out.", async () => {
      await button("Find people and decisions").click();
      await expect(ask).toBeVisible();
      // What she did and when is in the text, so it is not asked.
      await expect(ask.getByLabel("What did they do or say?")).toHaveCount(0);
      await expect(ask.getByLabel("What was going on when this happened?")).toHaveCount(0);
    }, { seconds: 3 });

    await f.step("Fill the gaps", "Add Maya’s address, what to predict, and whether Maya helps or slows Orchid.", async () => {
      await ask.getByLabel("Which email address or chat name do their messages come from?").pressSequentially("maya@example.org", { delay: 20 });
      await ask.getByLabel("What do you want to predict?").pressSequentially("Will it land in June?", { delay: 20 });
      await ask.getByLabel("Does Maya help or slow Orchid?").selectOption("up");
      await ask.getByLabel("How strongly?").selectOption("medium");
    }, { seconds: 3 });

    await f.step("Review", "Check a person, a project, a link and a decision. Nothing is saved yet.", async () => {
      await ask.getByRole("button", { name: "Continue" }).click();
      await expect(ask).toHaveCount(0);
      await expect(column("People").getByLabel("What did they do or say?")).toHaveValue("promised the notes by Friday");
      await expect(column("Projects and organizations").getByRole("group", { name: "Orchid" })).toBeVisible();
      await expect(column("Links").getByRole("group", { name: "Maya → Orchid" })).toBeVisible();
      await expect(column("Decisions").getByLabel("What are you deciding?")).toHaveValue("Should I ask Maya to look at section two today?");
      expect(writes, "nothing is written before you choose").toEqual([]);
    }, { seconds: 5 });

    const saved = box.getByRole("status");
    await f.step("Saved", "Confirm and save. Each one links to where it now lives.", async () => {
      await button("Confirm and save").click();
      await expect(saved.getByRole("link")).toHaveText(["Maya", "Orchid", "Maya → Orchid", "Compare choices about Maya"]);
      await saved.scrollIntoViewIfNeeded();
    }, { seconds: 4, focus: box });

    await f.step("Compare", "The decision opens its comparison, ready to simulate.", async () => {
      await saved.getByRole("link", { name: "Compare choices about Maya" }).click();
      await expect(page.locator("main")).toContainText("Should I ask Maya to look at section two today?");
    }, { seconds: 3 });
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});

// 22 · The week's status note for someone else (#137).
test("walkthrough: Today drafts a status note by project that you edit and copy, and nothing is sent", async ({ page, context }, info) => {
  test.setTimeout(240_000);
  const f = await film(page, info);
  const world = folder("walk-note");
  const problems = guard(page);
  try {
    world.cli(["intake"], "A design review.\nthing\nCedar\nwork/project\nA milestone slips\nDesign team\nWill it land on time?\nCalendar\nyes\n");
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await world.open(page, "/");
    await expect(page.getByRole("button", { name: "Describe what happened" })).toBeVisible({ timeout: 60_000 });

    await f.step("A decision", "Describe a decision about Cedar this week, in one line.", async () => {
      await page.getByRole("button", { name: "Describe what happened" }).click();
      await page.getByLabel(/in your words/).pressSequentially("Check on the Cedar milestone?", { delay: 30 });
      await page.getByRole("button", { name: "Find people and decisions" }).click();
      await page.getByRole("button", { name: "Confirm and save" }).click();
      await expect(page.getByRole("article").filter({ hasText: "Cedar milestone" })).toBeVisible();
    }, { seconds: 3 });

    await f.step("Take a choice", "Compare the choices and take one. It is filed in the Ledger.", async () => {
      await page.getByRole("article").filter({ hasText: "Cedar milestone" }).getByRole("link", { name: "Compare choices" }).click();
      await page.getByRole("button", { name: "I’m taking this" }).first().click();
      await page.locator('[data-panel="compare.take"]').getByRole("link", { name: "Open Ledger" }).click();
      await expect(page.getByRole("heading", { name: "Ledger", level: 1 })).toBeVisible();
      // A choice taken in the second its situation was saved is stamped one second later, and
      // a note drafted before then cites "Record unavailable" until it is drafted again.
      const cited = () => page.evaluate(() =>
        fetch("/view/today/status-note?citations=numbered").then((r) => r.json()).then((n) => n.sources[0]?.source ?? null));
      await expect.poll(cited, { timeout: 5_000 }).toBe("Decision");
    }, { seconds: 4 });

    const panel = page.locator('[data-panel="today.note"]');
    const draft = panel.getByLabel("Draft for someone else");
    await f.step("Status note", "Today drafts this week’s note for someone else, grouped by project.", async () => {
      await page.getByRole("link", { name: "Today", exact: true }).first().click();
      await expect(panel.getByRole("heading", { name: "Status note" })).toBeVisible();
      await expect(draft).toHaveValue(/^Status, .*\n\nCedar\n- Decided: .*“Check on the Cedar milestone\?”.*\[Source 1\]\n$/s);
      await expect(panel.getByRole("link", { name: /Source 1.*You.*Decision/ })).toHaveAttribute("href", /^\/s\//);
      await panel.scrollIntoViewIfNeeded();
    }, { seconds: 4, focus: panel });

    await f.step("Sources", "Each line cites its record. The rule that orders the lines is below.", async () => {
      await panel.getByText("Order and sources", { exact: true }).click();
      await expect(panel.getByText(/the project with the latest record first/)).toBeVisible();
    }, { seconds: 4, focus: panel.locator("details.src") });

    const edited = (await draft.inputValue()) + "Next week: the design review, with a date.\n";
    await f.step("Edit", "Add a line of your own. A sync keeps your edit.", async () => {
      await draft.evaluate((el: HTMLTextAreaElement) => {
        el.focus();
        el.setSelectionRange(el.value.length, el.value.length);
      });
      await page.keyboard.type("Next week: the design review, with a date.\n", { delay: 20 });
      await expect(draft).toHaveValue(edited);
      const refreshed = page.waitForResponse((r) => new URL(r.url()).pathname === "/view/today/status-note");
      await page.getByRole("button", { name: "Sync now" }).click();
      await refreshed;
      await expect(draft).toHaveValue(edited);
    }, { seconds: 3, focus: panel });

    await f.step("Copy", "Copy it and share it yourself. Rehearsal sends nothing.", async () => {
      const sent: string[] = [];
      page.on("request", (r) => {
        if (r.method() !== "GET") sent.push(r.method() + " " + r.url());
      });
      await panel.getByRole("button", { name: "Copy" }).click();
      await expect(panel.getByRole("status")).toHaveText("Copied");
      expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(edited);
      expect(sent).toEqual([]);
    }, { seconds: 3, focus: panel });
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});

// 23 · Guides by chapter (#190), where their points were used (#193), and on the map.
test("walkthrough: a guide is drafted by chapter, a point used in a decision is scored, and the map draws the guide", async ({ page }, info) => {
  test.setTimeout(300_000);
  const f = await film(page, info);
  const world = folder("walk-guides");
  const problems = guard(page);
  const MAYA = "maya@example.org";
  const stamp = (ms: number) => new Date(ms).toISOString().slice(0, 19) + "Z";
  const message = (id: string, when: string, mine = false) => ({
    type: "message", native_id: id, thread_id: "gauges", source_ts: when, subject: "Gauges", is_from_self: mine,
    sender_id: mine ? ME : MAYA, body_text: "An invented note about the river gauges.", recipients: { to: [mine ? MAYA : ME], cc: [] },
  });
  const ingest = (...records: object[]) => world.cli(["ingest", "--stdin"], JSON.stringify({ source: "demo-mail", account_id: ME, records }));
  // An invented guide: two chapters, their sections, and a self-check question to skip.
  const GUIDE = [
    "<html><body>", "<h1>Shift handbook</h1>",
    "<h2>Intake</h2>", "<h3>First hour</h3>", "<p>Claim: A short ask gets a faster reply.</p>",
    "<h3>Open asks</h3>", "<p>Claim: An ask that waits two days is often forgotten.</p>",
    "<h2>Closeout</h2>", "<h3>Before you leave</h3>", "<p>Claim: A reply within two days is worth waiting for.</p>",
    "<p>Move: Write down what is left for the next shift.</p>", "<h3>Practice</h3>", "<p>How do you answer a late ask?</p>",
    "</body></html>",
  ].join("\n");
  try {
    world.cli(["scope", "add", "demo-mail"]);
    world.cli(["scope", "allow", "demo-mail", "person", MAYA]);
    ingest(message("m1", stamp(Date.now() - 30 * 3_600_000)), message("m2", stamp(Date.now() - 28 * 3_600_000), true));
    world.interview("Maya works on the river survey.", "person", "Maya", "I asked Maya for a date.", "When a date was asked for",
      "Replied that afternoon", MAYA, "demo-mail");
    await world.open(page, "/world?methods=1");
    const methods = page.locator('[data-panel="world.methods"]');
    await expect(methods.getByRole("button", { name: "Add a method" })).toBeVisible({ timeout: 60_000 });
    const list = methods.getByRole("group", { name: "Ideas by source" });
    const guide = list.getByRole("region", { name: "Shift handbook" });
    const counts = guide.locator("summary").first();
    const point = (words: RegExp) => list.getByRole("button", { name: words });
    const review = methods.locator(".method");
    const form = methods.locator("form.interview").filter({ has: page.getByLabel("Method name") });

    await f.step("Paste a guide", "In Methods, add a method and paste a guide as HTML.", async () => {
      await methods.getByRole("button", { name: "Add a method" }).click();
      await form.evaluate((el) => el.scrollIntoView({ block: "center", behavior: "smooth" }));
      await form.getByLabel("Method name").pressSequentially("Shift handbook", { delay: 30 });
      await form.getByLabel("Text or recalled guidance").fill(GUIDE);
      await expect(form.getByLabel("Text or recalled guidance")).toHaveValue(/<h2>Intake<\/h2>/);
    }, { seconds: 4, focus: form });

    await f.step("By chapter", "Its points are drafted by chapter and section, without the markup.", async () => {
      await form.getByRole("button", { name: "Draft statements" }).click();
      await expect(counts).toHaveText(/^Shift handbook\s*4 drafts · added \d+ \w+$/);
      await expect(guide.getByRole("heading", { level: 4 })).toHaveText(["Intake", "Closeout"]);
      await expect(guide.getByRole("heading", { level: 5 })).toHaveText(["First hour", "Open asks", "Before you leave"]);
      // No tag, no "Claim:" prefix, and the self-check question is not a measure.
      await expect(guide).not.toContainText(/<|Claim:|How do you answer/);
      await methods.locator(".point-review").evaluate((el) => el.scrollIntoView({ block: "center", behavior: "smooth" }));
    }, { seconds: 5, focus: methods.locator(".point-review") });

    await f.step("Accept", "Accept two points. Tie one to Maya and one to the unanswered-ask trigger.", async () => {
      await point(/short ask/).click();
      await review.getByLabel("Applies to").selectOption("person:maya");
      await review.getByRole("button", { name: "Accept" }).click();
      await expect(counts).toContainText("3 drafts · 1 accepted");
      await point(/waits two days/).click();
      await review.getByLabel("Applies to").selectOption("trigger:people/unanswered_ask-v1");
      await review.getByRole("button", { name: "Accept" }).click();
      await expect(counts).toHaveText(/^Shift handbook\s*2 drafts · 2 accepted · added \d+ \w+$/);
      await expect(guide.locator(".method-chapter > details > summary small")).toHaveText(["2 accepted", "2 drafts"]);
    }, { seconds: 4, focus: methods.locator(".point-review") });

    const decision = "Should I send Maya the gauge readings?";
    const take = page.locator('[data-panel="compare.take"]');
    await f.step("Use it", "In a decision about Maya, tick the point as used and take a choice.", async () => {
      const situation = world.cli(["recommend", decision, "--about", "maya", "--wait", "60"]).match(/sit-\w+/)![0];
      await page.goto(new URL("/s/" + situation, page.url()).href);
      await take.getByRole("radio", { name: /send them the message now/i }).check();
      await take.getByRole("checkbox", { name: /short ask/ }).check();
      await take.getByRole("checkbox", { name: /short ask/ }).scrollIntoViewIfNeeded();
      await page.waitForTimeout(600);
      await page.getByRole("button", { name: "I’m taking this" }).click();
      await expect(take.getByRole("button", { name: "I’m taking this" })).toHaveCount(0);
    }, { seconds: 4 });

    const uses = methods.getByRole("region", { name: "Decisions that used this point" });
    const result = uses.locator(".method-result");
    await f.step("Scored", "Maya replies. The point shows the decision that used it, and the result.", async () => {
      // You send the readings, and Maya answers. A message's time is in whole seconds.
      const sent = stamp(Date.now());
      ingest(message("m3", sent, true));
      await expect.poll(() => stamp(Date.now()) > sent).toBe(true);
      ingest(message("m4", stamp(Date.now())));
      // The first pass reads the reply off the message, and the next one settles with it.
      world.cli(["sync"]);
      world.cli(["sync"]);
      await page.goto(new URL("/world?methods=1", page.url()).href);
      await point(/short ask/).click();
      await expect(uses).toContainText("Used in 1 decision");
      await expect(uses.getByRole("link", { name: decision })).toHaveAttribute("href", /^\/s\//);
      await expect(uses).toContainText("Send them the message now");
      await expect(result).toHaveCount(1);
      await expect(result).toContainText("Yes");
      await uses.evaluate((el) => el.scrollIntoView({ block: "center", behavior: "smooth" }));
    }, { seconds: 5, focus: review });

    const row = page.locator('[data-panel="ledger.forecasts"] tr[aria-current="true"]');
    await f.step("Ledger row", "Its Ledger row says what was forecast and what happened.", async () => {
      await result.getByRole("link", { name: /^Ledger row/ }).click();
      await expect(page).toHaveURL(/\/ledger\?through=\d+&row=\d+$/);
      await expect(row).toContainText(/reply within two days.*Yes/i);
      await expect(row).toBeInViewport();
    }, { seconds: 4, focus: row });

    const map = knowledgeMap(page);
    const board = map.getByRole("group", { name: "Guide · Shift handbook" });
    await f.step("On the map", "Turn on Guides. The map joins each accepted point to what it is tied to.", async () => {
      await page.goto(new URL("/world?focus=maya", page.url()).href);
      await moreViews(page);
      await map.getByRole("switch", { name: "Guides" }).check();
      await expect(board.getByRole("region", { name: "Intake" }).getByRole("button")).toHaveCount(2);
      await expect(board).not.toContainText(/worth waiting|what is left/);
      await board.evaluate((el) => el.scrollIntoView({ block: "center", behavior: "smooth" }));
      await board.getByRole("button", { name: "An ask that waits two days is often forgotten. · Trigger · Unanswered ask", exact: true }).click();
      await expect(map.getByRole("region", { name: "Selected context" })).toContainText("Tied to Trigger · Unanswered ask");
      await expect(board.locator('line[data-tone="model"][data-active="true"]')).toHaveCount(1);
      await expect(board.getByRole("button", { name: /short ask.*Person · Maya · used in 1 decision$/ })).toBeVisible();
    }, { seconds: 5, focus: board });
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});

// 24 · Asks read off your messages (#127, #188, #235), and the reply a forecast waits for (#151, #234).
test("walkthrough: asks you owe are listed within seconds, and an automatic reply does not settle a forecast", async ({ page }, info) => {
  test.setTimeout(240_000);
  const f = await film(page, info);
  const world = folder("walk-asks");
  const problems = guard(page);
  const TOMAS = "tomas@example.org";
  const MAYA = "maya@example.org";
  const MINUTE = 60_000;
  const message = (id: string, thread: string, from: string, to: string, body: string, ago: number, extra = {}) => ({
    type: "message", native_id: id, thread_id: thread, subject: thread, sender_id: from, is_from_self: from === ME, body_text: body,
    source_ts: new Date(Date.now() - ago).toISOString().slice(0, 19) + "Z", recipients: { to: [to], cc: [] }, ...extra,
  });
  const ingest = (...records: object[]) => world.cli(["ingest", "--stdin"], JSON.stringify({ source: "chat", account_id: ME, records }));
  const ASK = "Can you check the Harbor rollback plan before Thursday?";
  const EARLIER = "Could you send me the gauge readings for the north weir?";
  const THANKS = "Thanks for the notes yesterday, they helped.";
  const OLD = "Could you count the crates in the east yard?";
  try {
    world.cli(["scope", "add", "chat"]);
    world.cli(["scope", "allow", "chat", "all"]);
    // A hosted endpoint, so the terminal lists the items, not only a count (issue 263).
    world.cli(["set", "endpoints.default", "hosted"]);
    world.interview("Tomas reviews plans.", "person", "Tomas", "I asked for dates.", "When asked for dates", "Sent two options", TOMAS, "chat");
    world.interview("Maya runs the survey.", "person", "Maya", "I asked Maya for a date.", "When a date was asked for",
      "Replied that afternoon", MAYA, "chat");
    await world.open(page, "/");
    const main = page.locator("main");
    await expect(main).toContainText("0 open action items", { timeout: 60_000 });
    // Delivery also reads asks on the first scheduler tick. Let that tick finish.
    await expect.poll(() => world.cli(["status"]), { timeout: 60_000 }).toMatch(/deliver .*last run/);
    const owe = page.locator("#my-actions > div").filter({ has: page.getByRole("heading", { name: "You owe" }) });

    await f.step("Hand in", "Your agent hands in four chat messages from Tomas. Today reads them in seconds.", async () => {
      ingest(
        message("t1", "harbor", TOMAS, ME, ASK, 2 * MINUTE),
        message("t2", "gauges", TOMAS, ME, EARLIER, 3 * 1_440 * MINUTE),
        message("t3", "notes", TOMAS, ME, THANKS, 5 * MINUTE),
        message("t4", "crates", TOMAS, ME, OLD, 60 * 1_440 * MINUTE),
      );
      await expect(main).toContainText("4 records waiting to be read");
    }, { seconds: 3 });

    await f.step("You owe", "Two asks are listed as owed. A thank-you and a two-month-old ask are not.", async () => {
      await expect(owe.locator("li")).toHaveCount(2, { timeout: 10_000 });
      await expect(owe).toContainText(ASK);
      await expect(owe).toContainText(EARLIER);
      await expect(owe).not.toContainText(THANKS);
      await expect(owe).not.toContainText(OLD);
      await expect(main).not.toContainText("waiting to be read");
      const items = JSON.parse(world.cli(["items", "--json"])) as { you_owe: { sentence: string }[] };
      expect(items.you_owe.map((i) => i.sentence).sort()).toEqual([ASK, EARLIER].sort());
      await page.locator("#my-actions").evaluate((el) => el.scrollIntoView({ block: "center", behavior: "smooth" }));
    }, { seconds: 5, focus: page.locator("#my-actions") });

    // The Ledger's rows for Maya's reply, read again until the wanted result shows.
    const rows = page.locator('[data-panel="ledger.forecasts"] tbody tr');
    const within = rows.filter({ hasText: "Maya: do they reply within two days?" });
    const result = async (wanted: RegExp) => {
      await expect(async () => {
        await page.reload();
        expect((await within.locator("td").nth(3).innerText()).trim()).toMatch(wanted);
      }).toPass({ timeout: 20_000 });
    };
    await f.step("You ask Maya", "You ask Maya for the survey budget. The Ledger forecasts her reply.", async () => {
      ingest(message("s1", "survey", ME, MAYA, "Maya, could you send me the survey budget?", 50 * MINUTE));
      await page.getByRole("link", { name: "Ledger", exact: true }).first().click();
      await result(/^Open$/);
      await expect(rows.filter({ hasText: "Maya: how long until they reply?" })).toHaveCount(1);
    }, { seconds: 4, focus: page.locator('[data-panel="ledger.forecasts"]') });

    await f.step("Out of office", "Her automatic reply comes back. It is not her answer, so both stay open.", async () => {
      ingest(message("s2", "survey", MAYA, ME, "I am out of the office until Monday.", 49 * MINUTE, { automated: true }));
      world.cli(["sync"]);
      world.cli(["sync"]);
      await result(/^Open$/);
      await expect(rows.filter({ hasText: "Maya: how long until they reply?" }).locator("td").nth(3)).toHaveText("Open");
    }, { seconds: 4, focus: page.locator('[data-panel="ledger.forecasts"]') });

    await f.step("She replies", "Her own reply settles both: yes, within the hour.", async () => {
      ingest(message("s3", "survey", MAYA, ME, "Here is the survey budget.", 0));
      world.cli(["sync"]);
      world.cli(["sync"]);
      await result(/^Yes/);
      await expect(rows.filter({ hasText: "Maya: how long until they reply?" }).locator("td").nth(3)).toHaveText(/^(49|50) minutes$/);
    }, { seconds: 4, focus: page.locator('[data-panel="ledger.forecasts"]') });
    expect(problems).toEqual([]);
    f.save();
  } finally {
    world.close();
  }
});
