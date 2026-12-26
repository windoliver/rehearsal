// The five screens on one invented folder, through the real CLI and server: what people work
// on comes from their own messages, World asks for no link, a comparison says why it is there,
// and Sources and Ledger open with whether anything needs you. AGENT_SHOTS keeps pictures.
import { expect as check, test, type Locator, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";
import { shotTheme } from "./shotTheme";

const expect = check.configure({ timeout: 20_000 });
const ROOT = join(import.meta.dirname, "../..");
const DAY = 86_400_000;

test("each screen opens with its answer: who works on what, what to do, and what needs you", async ({ page }) => {
  test.setTimeout(240_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-brief-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const at = (days: number) => new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z";
  const due = new Date(Date.now() - 20 * DAY).toLocaleDateString("en", { month: "long", day: "numeric", timeZone: "UTC" });
  const mail = (id: string, from: string, days: number, subject: string, body_text: string, to: string[] = []) => ({
    type: "message", native_id: id, source_ts: at(days), thread_id: id, sender_id: from + "@example.org", subject, body_text,
    recipients: { to: ["sam@example.com", ...to.map((who) => who + "@example.org")], cc: [] }, is_from_self: false,
  });
  const shoot = async (name: string, of: Page | Locator = page) => {
    if (!process.env.AGENT_SHOTS) return;
    mkdirSync(join(ROOT, "web/shots/live"), { recursive: true });
    await page.evaluate(() => document.fonts.ready);
    for (const theme of ["dark", "light"] as const) {
      await shotTheme(page, theme);
      await of.screenshot({ path: join(ROOT, `web/shots/live/brief-${name}-${theme}.png`), ...(of === page && { fullPage: true }) });
    }
    await page.setViewportSize({ width: 390, height: 844 });
    await page.screenshot({ path: join(ROOT, `web/shots/live/brief-${name}-phone.png`), fullPage: true });
    await page.setViewportSize({ width: 1280, height: 900 });
  };
  const fits = async () => {
    await page.setViewportSize({ width: 360, height: 810 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    await page.setViewportSize({ width: 1280, height: 900 });
  };
  try {
    cli(["scope", "add", "demo-mail"]);
    for (const who of ["maya", "dan", "pia", "omar"]) cli(["scope", "allow", "demo-mail", "person", who + "@example.org"]);
    const { stored } = JSON.parse(cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [
        ...["North bank", "South bank", "Crossing", "Weir"].map((subject, n) => mail("together" + n, "maya", 12 - n, subject, `The survey of the ${subject} is in the folder.`, ["dan"])),
        mail("report", "maya", 2, "Weekly update", "• River survey: two of five banks measured\n• Winter pilot rota\n\nBlockers:\n• The crane is late"),
        mail("ask", "maya", 1, "River survey", "Can you send me the gauge readings by Friday?"),
        mail("dan", "dan", 3, "Boathouse", "Dan here. The new boathouse roof goes up this month."),
        mail("pia", "pia", 1, "Lunch", "Soup or salad today"),
        { ...mail("own", "sam", 4, "Lunch", "Soup is fine."), sender_id: "sam@example.com", sender_name: "Sam Lee", is_from_self: true, recipients: { to: ["pia@example.org"], cc: [] } },
        mail("old", "omar", 30, "Weekly update", `Summary\n\n1. The lock gate is painted.\n2. The ferry log is live.\n\nProjects\n\n1. Lock gate (PIC: Sam Lee US)\n\n1. Status: Painting is due ${due}.\n\n1. Ferry log (PIC: Dan Reyes)\n\n1. Status: Live.`),
      ],
    })));
    for (const [id, name] of [["maya", "Maya"], ["dan", "Dan"], ["pia", "Pia"], ["omar", "Omar"]])
      cli(["intake"], [`${name} works on the river.`, "person", name, `I asked ${name} about the survey.`, "When it was due", id === "omar" ? "Sent the whole list at once" : "Replied that afternoon", id + "@example.org", "demo-mail", "yes", ""].join("\n"));
    const record = stored.find((r: { native_id: string }) => r.native_id === "dan").id;
    const file = join(data, "drafts.json");
    writeFileSync(file, JSON.stringify({ statuses: [
      { about: "Dan", status: "new boathouse roof", record, excerpt: "The new boathouse roof goes up this month." },
    ] }));
    expect(JSON.parse(cli(["intake", "draft", file, "--json"])).shown).toEqual(["dan · new boathouse roof"]);
    cli(["sync"]);
    cli(["recommend", "Who can check the gauge readings?", "--candidate", "maya", "--candidate", "dan", "--wait", "0"]);

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    const open = (path: string) => page.goto(new URL(path, page.url()).href);

    // Today: what to do, then what people are working on, each with its message.
    await open("/today");
    // The invented folder's own words. No picture needs them.
    await page.getByRole("button", { name: "I wrote it down" }).click();
    const doing = page.locator('[data-panel="today.doing"]');
    await expect(doing.locator(".learn > li > b")).toHaveText(["Maya", "Dan"]);
    await expect(doing).toContainText("River survey: two of five banks measured");
    await expect(doing).toContainText("new boathouse roof");
    await expect(doing).not.toContainText("crane");
    // An old report is not what somebody works on today. It waits, with its age.
    await doing.getByRole("button", { name: "Show older reports · 1" }).click();
    await expect(doing.locator(".learn > li > b")).toHaveText(["Maya", "Dan", "Omar"]);
    await expect(doing).toContainText(/30 days ago\. It may be out of date/);
    await expect(doing).toContainText("Ferry log · owner Dan Reyes");
    await expect(doing).not.toContainText("Lock gate");
    await doing.getByRole("button", { name: "Show fewer" }).click();
    await expect(page.locator("main")).not.toContainText("Soup or salad");
    await expect(page.getByRole("region", { name: "For you" })).toContainText("gauge readings");
    await expect(page.getByRole("region", { name: "For you" }).locator("b").first()).toHaveText(/^Answer Maya before following up: Can you send me the gauge readings/);
    await expect(page.getByRole("list", { name: "Then" })).toHaveCount(0);
    await expect(page.locator("main")).not.toContainText("No choices recorded");
    await expect(page.locator("main")).not.toContainText("no candidate");
    await fits();
    await shoot("today");

    // The person's page opens with the same, before any message or count.
    await open("/world/person/maya");
    const main = page.locator("main");
    await expect(main.getByRole("heading", { level: 2 }).first()).toHaveText("Working on");
    await expect(main.getByRole("region", { name: "Working on" }).getByRole("listitem")).toHaveText(["River survey: two of five banks measured", "Winter pilot rota"]);
    await expect(main.getByRole("region", { name: "What matters to you" })).toContainText(/You owe.*gauge readings/);
    await fits();
    await shoot("person");
    await open("/world/person/pia");
    await expect(main.getByRole("region", { name: "Working on" })).toContainText("Not known.");
    await expect(main.getByRole("region", { name: "What matters to you" })).toContainText("Nothing is open between you and Pia.");

    // A report on projects of several people. The one it gives to you is yours to see to.
    await open("/world/person/omar");
    await expect(main.getByRole("region", { name: "Working on" }).locator(".works-on > ul > li")).toHaveText([/^Ferry log · owner Dan ReyesStatus: Live\.$/]);
    const yours = main.getByRole("region", { name: "What matters to you" });
    await expect(yours).toContainText("Yours in their report");
    await expect(yours).toContainText(/Lock gate.*Painting is due.*has passed/);
    await fits();
    await shoot("report");

    // A link that waits is one question, below the map.
    await page.evaluate((input) => fetch("/intake", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ action: "draft", input }) }), {
      sentence: "Dan's roof plan is part of the survey.", mode: "link", name: "part of", kind: "", from: "dan", to: "maya", identifiers: [], answers: ["up", "weak"],
    });
    await open("/world");
    const waiting = page.locator('[data-panel="world.intake"]');
    await expect(waiting).toContainText("Waiting for your answer");
    await expect(waiting).toContainText("Is Dan part of Maya?");
    await expect(waiting).not.toContainText(/Relation|assumed/);
    expect((await waiting.boundingBox())!.y).toBeGreaterThan((await page.locator('[data-panel="world.graph"]').boundingBox())!.y);
    await fits();
    await shoot("waiting", waiting);
    await waiting.getByRole("button", { name: "No", exact: true }).click();
    await expect(waiting).toHaveCount(0);

    // World says who is often together, and has nothing to add for it.
    await open("/world?focus=maya");
    const found = page.locator('[data-panel="world.found"]');
    const detail = page.getByRole("region", { name: "Selected context" });
    await expect(found.getByRole("region", { name: "Often together" })).toContainText("Dan and Maya");
    await expect(page.locator("main")).not.toContainText(/draft a link|link you confirmed/i);
    await expect(detail.getByRole("region", { name: "Working on" })).toContainText("Winter pilot rota");
    await expect(detail.getByText(/\d+ records? · /).first()).toBeHidden();
    await fits();
    await shoot("map", page.getByRole("region", { name: "Knowledge map" }));

    // A comparison of two people says why both are there.
    await open("/today");
    await page.getByRole("link", { name: "Compare choices" }).first().click();
    const why = page.getByRole("region", { name: "Why you see this" });
    await expect(why).toContainText("You or your agent asked it on");
    await expect(why).toContainText("Maya and Dan are together because the same ask could go to either of them.");
    await expect(why).toContainText("Dan · working on new boathouse roof");
    await fits();
    await shoot("compare");
    await expect(page.locator("main")).not.toContainText("reply window");
    await why.getByRole("button", { name: "Not worth deciding" }).click();
    await expect(page).toHaveURL(/\/today$/);
    await expect(page.getByRole("link", { name: "Compare choices" })).toHaveCount(0);

    // You take back what your agent read.
    await open("/world/person/dan");
    await expect(main.getByRole("region", { name: "Working on" })).toContainText("Read by your agent");
    await main.getByRole("button", { name: "Not right" }).click();
    await expect(main.getByRole("region", { name: "Working on" })).toContainText("Not known.");

    await open("/sources");
    await expect(page.getByRole("status").filter({ hasText: "Nothing here needs you." })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Automated senders" })).toBeHidden();
    await page.getByText("Automated senders, storage, privacy and local model").click();
    await expect(page.getByRole("heading", { name: "Automated senders" })).toBeVisible();
    await page.getByText("Automated senders, storage, privacy and local model").click();
    await fits();
    await shoot("sources");
    await open("/ledger");
    await expect(page.getByRole("status").filter({ hasText: "Nothing here needs you." })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Your own guesses" })).toBeHidden();
    await fits();
    await shoot("ledger");
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});

test("a person's own map draws what they work on first, and no loose message", async ({ page }) => {
  test.setTimeout(120_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-brief-map-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const mail = (id: string, from: string, days: number, subject: string, body_text: string, to: string[] = []) => ({
    type: "message", native_id: id, source_ts: new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z", thread_id: id,
    sender_id: from + "@example.org", subject, body_text, recipients: { to: ["sam@example.com", ...to.map((who) => who + "@example.org")], cc: [] }, is_from_self: false,
  });
  try {
    cli(["scope", "add", "demo-mail"]);
    for (const who of ["maya", "dan", "pia"]) cli(["scope", "allow", "demo-mail", "person", who + "@example.org"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [
        ...["North bank", "South bank", "Crossing", "Weir"].map((subject, n) => mail("together" + n, "maya", 12 - n, subject, `The survey of the ${subject} is in the folder.`, ["dan", "pia"])),
        ...["Ropes", "Lamps", "Oars"].map((subject, n) => mail("dan" + n, "dan", 6 - n, subject, `The ${subject} are in the shed.`)),
        mail("report", "maya", 2, "Weekly update", "• River survey: two of five banks measured\n• Winter pilot rota: the shifts are written down\n• Ferry log: the old pages are copied"),
        mail("ask", "maya", 1, "Gauges", "Can you send me the gauge readings by Friday?"),
      ],
    }));
    for (const name of ["Maya", "Dan", "Pia"])
      cli(["intake"], [`${name} works on the river.`, "person", name, `I asked ${name} about the survey.`, "When it was due", "Replied that afternoon", name.toLowerCase() + "@example.org", "demo-mail", "yes", ""].join("\n"));
    const projects = ["River survey", "Winter pilot rota", "Ferry log"];
    for (const name of projects)
      cli(["intake"], [`${name} is a project on the river.`, "thing", name, "work/project", "A milestone slips", "The river rises", "Will it land on time?", "demo-mail", "yes", ""].join("\n"));

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    const detail = map.getByRole("region", { name: "Selected context" });
    const pin = (name: string) => map.locator(".km-pin").filter({ hasText: name });
    await expect(pin("Maya")).toBeVisible();
    const names = () => map.locator(".km-pin[aria-expanded] .km-label").evaluateAll((all) => all.map((label) => label.getAttribute("title")!));
    // Dan and Pia matter more than any project. They still come after the three.
    const drawn = await names();
    expect(drawn[0]).toBe("Maya");
    expect(drawn.slice(1, 4).sort()).toEqual([...projects].sort());
    expect(drawn.slice(4)).toEqual(["Dan", "Pia"]);
    await expect(map.locator(".km-edge", { hasText: "Works on" })).toHaveCount(3);
    await expect(map.locator(".km-plane")).not.toContainText(/message|Document|demo-mail/);

    // Wherever an entity stands, its own cards leave it and each other clear.
    const overlaps = () => map.locator(".km-plane").evaluate((plane) => {
      const boxes = [...plane.querySelectorAll(".km-group, .km-dot, .km-label")].map((el) => [el.className + " " + el.textContent, el.getBoundingClientRect()] as const);
      return boxes.flatMap(([a, p], i) => boxes.slice(i + 1).flatMap(([b, q]) =>
        p.left < q.right - 1 && q.left < p.right - 1 && p.top < q.bottom - 1 && q.top < p.bottom - 1 ? [a + " / " + b] : []));
    });
    expect(await overlaps()).toEqual([]);
    const place = (name: string) => pin(name).evaluate((el) => el.style.cssText);
    for (const name of drawn) {
      const before = await place(name);
      await pin(name).click();
      await expect(map.getByRole("group", { name: "Attached to " + name }).getByRole("region").first()).toBeVisible();
      expect(await overlaps(), name).toEqual([]);
      expect(await place(name)).toBe(before);
      await page.keyboard.press("Escape");
      await expect(map.locator(".km-pin[aria-expanded]")).toHaveCount(6);
    }

    // The walkthrough still starts with what she wrote.
    await map.getByRole("button", { name: "Walk through →" }).click();
    await expect(detail).toContainText("two of five banks measured");
    await map.getByRole("button", { name: "Next step →" }).click();
    await expect(detail).toContainText("Can you send me the gauge readings by Friday?");
    await map.getByRole("button", { name: "Next step →" }).click();
    await expect(pin("Maya")).toHaveAttribute("aria-pressed", "true");

    await page.goto(new URL("/world/person/maya", page.url()).href);
    // Her card lists them in the same order.
    await expect(page.locator(".connection-line a")).toHaveText(drawn.slice(1));
    await page.setViewportSize({ width: 360, height: 810 });
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    await expect(pin("Pia")).toBeVisible();
    expect(await overlaps()).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});

// Both options are one step for the simulation, so a share would say nothing about them. The day
// that one of them names, and the next meeting, fall while Maya is away.
test("a comparison that cannot choose shows no number, and says what falls while they are away", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-brief-away-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const at = (days: number) => new Date(Date.now() + days * DAY).toISOString().slice(0, 19) + "Z";
  const on = (days: number) => new Date(Date.now() + days * DAY).toLocaleDateString("en-GB", { day: "numeric", month: "long" });
  const mail = (id: string, days: number, body_text: string) => ({
    type: "message", native_id: id, source_ts: at(days), thread_id: id, sender_id: "maya@example.org", subject: "Ferry plan", body_text,
    recipients: { to: ["sam@example.com"], cc: [] }, is_from_self: false,
  });
  const plan = "Email Maya the ferry plan", call = "Call Maya on " + on(6);
  try {
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "all"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [
        mail("away", -2, `I am out of office ${on(5)} until ${on(12)}.`),
        mail("ask", -1, `Can you send me the ferry plan, or call me on ${on(6)}?`),
        { type: "event", native_id: "walk", source_ts: at(-5), title: "Harbour walk", organiser: "maya@example.org", start: at(6), end: at(6.05), attendees: ["sam@example.com", "maya@example.org"] },
      ],
    }));
    cli(["intake"], ["Maya works on the river.", "person", "Maya", "I asked Maya about the survey.", "When it was due", "Replied that afternoon", "maya@example.org", "demo-mail", "yes", ""].join("\n"));
    cli(["sync"]);
    const compare = (words: string) => cli(["recommend", words, "--about", "maya", "--wait", "90"]);
    const same = `The simulation plays “${plan}” and “${call}” as one choice: send them the message now. It cannot say which of your options is better, so no percentage is shown.`;
    // The terminal, and your agent through it, give the reason once and no share.
    compare(`Should I ${plan.replace("Email", "email")}, or ${call.replace("Call", "call")}?`);
    let told = "";
    await expect.poll(() => (told = cli(["recommend"])).split(same).length, { timeout: 60_000 }).toBe(2);
    expect(told).not.toMatch(/\d%/);

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    const open = (path: string) => page.goto(new URL(path, page.url()).href);
    await open("/today");
    await page.getByRole("link", { name: "Compare choices" }).first().click();
    const main = page.locator("main"), outcomes = page.locator('[data-panel="compare.outcomes"]');
    // The reason stands first, then the days, each with what falls in them.
    await expect(outcomes.getByRole("heading")).toHaveText("No number for these options");
    await expect(outcomes.locator(".caveat").nth(0)).toHaveText(same);
    await expect(outcomes.locator(".caveat").nth(1)).toHaveText(/^Maya is away .*I am out of office/);
    await expect(outcomes.locator(".caveat b")).toHaveText(`“${call}” falls in those days.`);
    await expect(main).toContainText(/You meet Maya on .*: Harbour walk, but Maya is away /);
    await expect(main).not.toContainText(/\d%|Reply estimates/);
    await expect(main.getByText("What would change the ranking")).toHaveCount(0);
    // Both options can still be taken, as one.
    await expect(main.getByRole("radio", { name: `${plan} or ${call} · Both are played as send them the message now` })).toBeChecked();
    for (const width of [360, 1280]) {
      await page.setViewportSize({ width, height: 900 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    }
    if (process.env.AGENT_SHOTS) {
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["dark", "light"] as const) {
        await shotTheme(page, theme);
        await page.screenshot({ path: join(ROOT, `web/shots/live/brief-cannot-choose-${theme}.png`), fullPage: true });
      }
      await page.setViewportSize({ width: 390, height: 844 });
      await page.screenshot({ path: join(ROOT, "web/shots/live/brief-cannot-choose-phone.png"), fullPage: true });
      await page.setViewportSize({ width: 1280, height: 900 });
    }
    // Her map gives the reason in place of a figure, and draws no result.
    const compared = page.url();
    await open("/world?focus=maya");
    const map = page.getByRole("region", { name: "Knowledge map" });
    await map.getByRole("button", { name: /^Decision · / }).click();
    await expect(map.getByRole("region", { name: "Selected context" })).toContainText(same);
    await expect(map.getByRole("region", { name: "Selected context" })).not.toContainText(/\d%| runs/);
    await expect(map.getByRole("button", { name: /Simulated results/ })).toHaveCount(0);
    await page.goto(compared);
    await main.getByRole("button", { name: "I’m taking this" }).click();
    await expect(main.getByRole("status").filter({ hasText: "Recorded" })).toContainText(plan);

    // Her card says it of the meeting.
    await open("/world/person/maya");
    await expect(main).toContainText(/You meet next on .* · Harbour walk, but they are away /);

    // Two options that are played apart have their numbers, and the days are still told.
    compare(`Should I tell Maya today or wait until ${on(6)}?`);
    await open("/today");
    await page.getByRole("link", { name: "Compare choices" }).first().click();
    await expect(outcomes.getByRole("heading")).toContainText("Outcomes across runs");
    await expect(outcomes).toContainText(/\d%/);
    await expect(outcomes.locator(".caveat")).toHaveText(/^Maya is away .* Reply estimates do not allow for that\. /);
    await expect(outcomes.locator(".caveat b")).toHaveCount(0);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
