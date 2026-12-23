// Leads in "Found in your records" (#170): the production binary on a fresh folder of
// invented records. Two people who keep turning up together open side by side with the
// records they share, and a link goes through a draft. What you ignore stays away.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";
import { shotTheme } from "./shotTheme";

const ROOT = join(import.meta.dirname, "..", "..");
const DAY = 86_400_000;

test("a missing link, a recurring subject and an entity much rests on are leads, and nothing is added for you", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-leads-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const interview = (...answers: string[]) => cli(["intake"], [...answers, "yes", ""].join("\n"));
  const at = (days: number) => new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z";
  const message = (from: string, days: number, subject: string, to: string[] = [], more = {}) => ({
    type: "message", native_id: from + subject + days, source_ts: at(days), thread_id: subject + days, sender_id: from + "@example.org", subject,
    body_text: "An invented line about " + (subject || "nothing") + ".",
    recipients: { to: ["sam@example.com", ...to.map((who) => who + "@example.org")], cc: [] }, is_from_self: false, ...more,
  });
  const csv = { attachments: [{ name: "gauge-readings.csv", media_type: "text/csv", data: Buffer.from("site,depth\nNorth,3\n").toString("base64") }] };
  const writes: string[] = [];
  page.on("request", (r) => {
    if (r.method() !== "GET") writes.push(new URL(r.url()).pathname);
  });
  try {
    cli(["scope", "add", "demo-mail"]);
    for (const who of ["maya", "dan", "eli", "bo"]) cli(["scope", "allow", "demo-mail", "person", who + "@example.org"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [
        ...["North bank", "South bank", "Crossing", "Weir", "Ford"].map((subject, n) => message("maya", 10 - n, subject, ["dan"])),
        ...[4, 3, 2].map((days) => message("eli", days, "Spring regatta")),
        ...["Monday", "Tuesday", "Wednesday"].map((subject, n) => message("eli", 9 - n, subject, [], csv)),
        ...[2, 1].map((days) => message("bo", days, "")),
      ],
    }));
    for (const [id, name] of [["maya", "Maya"], ["dan", "Dan"], ["eli", "Eli"]]) {
      interview(`${name} works on the river survey.`, "person", name, `I asked ${name} about the survey.`, "When the survey was due", "Replied that afternoon",
        id + "@example.org", "demo-mail");
    }
    cli(["up"]);
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    const intake = (action: object) =>
      page.evaluate(async (body) => {
        const reply = await fetch("/intake", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
        return reply.json();
      }, action);
    const add = async (input: object) => {
      const { id } = await intake({ action: "draft", input });
      expect(await intake({ action: "confirm", id })).toMatchObject({ ok: true });
    };
    await add({ mode: "thing", name: "Boathouse", kind: "place", sentence: "Where the boats are kept.", answers: ["It floods", "The river", "Will it open?", "demo-mail"] });
    for (const from of ["maya", "dan", "eli"]) {
      await add({ mode: "link", name: "uses", kind: "", sentence: "They keep a boat there.", answers: ["up", "medium"], from, to: "boathouse" });
    }
    writes.length = 0;

    await page.goto(new URL("/world", page.url()).href);
    const found = page.locator('[data-panel="world.found"]');
    const group = (name: string) => found.getByRole("region", { name, exact: true });
    const row = (name: string) => found.locator(".prop > div").filter({ has: page.locator("b").getByText(name, { exact: true }) });
    await expect(found.getByRole("heading", { level: 3 })).toHaveText(["Not in World yet · 3", "Missing link · 1", "Much depends on it · 1"]);
    await expect(found.getByText("Worth a look. Not a fact.")).toHaveCount(3);
    await expect(group("Not in World yet").locator(".prop > div b")).toHaveText(["Bo", "Spring regatta", "gauge-readings.csv"]);
    await expect(row("gauge-readings.csv")).toContainText("A file in 3 records. Nothing in World matches it.");
    await expect(row("Boathouse")).toContainText("3 links point here. No statement added yet.");

    // The pair, side by side, with the records they share.
    const pair = row("Dan and Maya");
    await expect(pair).toContainText("On 5 records together, with no link.");
    const look = pair.getByRole("button", { name: "Look" });
    await look.focus();
    await page.keyboard.press("Enter");
    await expect(look).toHaveAttribute("aria-expanded", "true");
    const behind = pair.getByRole("region", { name: "Behind Dan and Maya" });
    await expect(behind.getByRole("link", { name: "Dan", exact: true })).toHaveAttribute("href", "/world/person/dan");
    await expect(behind.getByRole("link", { name: "Maya", exact: true })).toHaveAttribute("href", "/world/person/maya");
    await expect(behind).toContainText("Records · 5");
    await expect(behind.getByRole("listitem")).toContainText(["Ford", "Weir", "Crossing", "South bank", "North bank"]);
    await row("Bo").getByRole("button", { name: "Look" }).click();
    await expect(row("Bo")).toContainText("Records · 2");
    await row("Bo").getByRole("button", { name: "Look" }).click();
    if (process.env.AGENT_SHOTS) {
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["dark", "light"] as const) {
        await page.emulateMedia({ colorScheme: theme });
        await found.screenshot({ path: join(ROOT, "web/shots/live/world-leads-" + theme + ".png") });
      }
    }
    await page.setViewportSize({ width: 360, height: 810 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    if (process.env.AGENT_SHOTS) await found.screenshot({ path: join(ROOT, "web/shots/live/world-leads-phone.png") });
    await page.setViewportSize({ width: 1280, height: 900 });
    expect(writes).toEqual([]);

    // A draft has both ends and no word of what ties them. Only your Confirm makes it a link.
    const form = page.locator("form.interview");
    const map = page.getByRole("region", { name: "Knowledge map" });
    const relations = map.locator(".relation-list");
    await row("Spring regatta").getByRole("button", { name: "Draft", exact: true }).click();
    await expect(form.getByLabel("Name", { exact: true })).toHaveValue("Spring regatta");
    await behind.getByRole("button", { name: "Draft a link" }).click();
    await expect(form.getByLabel("What are you adding?")).toHaveValue("link");
    await expect(form.locator("select[name=from]")).toHaveValue("dan");
    await expect(form.locator("select[name=to]")).toHaveValue("maya");
    await expect(form.getByLabel("Name", { exact: true })).toHaveValue("");
    await form.getByLabel("Describe it in one sentence").fill("Dan checks what Maya measures.");
    await form.getByLabel("Name", { exact: true }).fill("checks for");
    const saved = page.waitForResponse((r) => new URL(r.url()).pathname === "/intake" && r.request().method() === "POST");
    await form.getByRole("button", { name: "Save draft" }).click();
    expect((await (await saved).json()).sources, "the draft keeps where its lead came from").toContain("demo-mail");
    await expect(pair).toHaveCount(0);
    await expect(page.locator('[data-panel="world.intake"]')).toContainText("Dan → Maya");
    // The map shows your draft, and says it is one (issue 168).
    await expect(relations).toContainText(/Dan → Maya · checks for.* · assumed, not confirmed/);
    await page.locator('[data-panel="world.intake"]').getByRole("button", { name: "Confirm" }).click();
    await expect(relations).toContainText("Dan → Maya · checks for");
    await expect(relations).not.toContainText("not confirmed");
    await expect(group("Missing link")).toHaveCount(0);

    await row("Spring regatta").getByRole("button", { name: "Ignore" }).click();
    await expect(row("Spring regatta")).toHaveCount(0);
    cli(["ingest", "--stdin"], JSON.stringify({ source: "demo-mail", account_id: "sam@example.com", records: [message("eli", 0, "Spring regatta")] }));
    await page.reload();
    await expect(group("Not in World yet").locator(".prop > div b")).toHaveText(["Bo", "gauge-readings.csv"]);
    // Someone to add comes before the map. What is only worth a look comes after it.
    const first = page.locator('[data-panel^="world."]').first();
    await expect(first).toHaveAttribute("data-panel", "world.found");
    await row("Bo").getByRole("button", { name: "Ignore" }).click();
    await expect(first).toHaveAttribute("data-panel", "world.graph");
    await expect(group("Not in World yet").locator(".prop > div b")).toHaveText(["gauge-readings.csv"]);
    expect(new Set(writes)).toEqual(new Set(["/intake"]));
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});

// #187. Nobody writes to the other, and nobody says they are linked.
test("two people on one document should talk, until one writes to the other", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-should-talk-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const at = (days: number) => new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z";
  const post = (from: string, days: number, channel: string, said: string) => ({
    type: "message", native_id: from + channel + days, source_ts: at(days), thread_id: channel + days, channel_id: channel,
    sender_id: from + "@example.org", body_text: said, recipients: { to: [], cc: [] }, is_from_self: false,
  });
  const ingest = (...records: object[]) =>
    cli(["ingest", "--stdin"], JSON.stringify({ source: "demo-work", account_id: "sam@example.com", records }));
  try {
    cli(["scope", "add", "demo-work"]);
    for (const who of ["ann", "cal"]) cli(["scope", "allow", "demo-work", "person", who + "@example.org"]);
    ingest(
      post("ann", 6, "C-tide", "The tide plan is at https://docs.example.org/tide-plan"),
      post("cal", 4, "C-mill", "I changed https://docs.example.org/tide-plan this morning."),
      post("cal", 3, "C-mill", "See https://docs.example.org/tide-plan before Friday."),
    );
    for (const [id, name] of [["ann", "Ann"], ["cal", "Cal"]]) {
      cli(["intake"], [`${name} works on the tide plan.`, "person", name, `I asked ${name} about the plan.`, "When it was due", "Replied that afternoon",
        id + "@example.org", "demo-work", "yes", ""].join("\n"));
    }
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto(new URL("/world?focus=ann", page.url()).href);

    const group = page.locator('[data-panel="world.found"]').getByRole("region", { name: "Should talk", exact: true });
    await expect(group.getByRole("heading", { level: 3 })).toHaveText("Should talk · 1");
    const pair = group.locator(".prop > div").filter({ hasText: "Ann and Cal" });
    await expect(pair).toContainText("They share the link https://docs.example.org/tide-plan in 3 records. No record between them in 60 days.");
    await pair.getByRole("button", { name: "Look" }).click();
    const behind = pair.getByRole("region", { name: "Behind Ann and Cal" });
    await expect(behind).toContainText("Records · 3");
    await expect(behind.getByRole("listitem")).toContainText(["before Friday", "this morning", "The tide plan is at"]);

    // The link says how it is known, and opens the records behind it.
    const map = page.getByRole("region", { name: "Knowledge map" });
    const pin = map.getByRole("button", { name: /Same link in 3 records/ });
    await pin.click();
    const claim = map.locator(".km-claim").filter({ hasText: "Ann ↔ Cal" });
    await expect(claim).toContainText("In common · Records of each hold the same thing, and none names both. Nothing more is claimed.");
    await expect(claim).toContainText("Same link in 3 records");
    await expect(claim).toContainText("Seen in records, not confirmed as a relation");
    await expect(claim).toContainText("Records behind it · 3");
    await expect(claim.getByRole("listitem")).toContainText(["before Friday", "this morning", "The tide plan is at"]);
    for (const [width, height] of [[360, 810], [1280, 900]]) {
      await page.setViewportSize({ width, height });
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
      for (const colorScheme of ["dark", "light"] as const) {
        if (!process.env.AGENT_SHOTS) continue;
        await shotTheme(page, colorScheme);
        await group.screenshot({ path: join(ROOT, "target", `should-talk-${width}-${colorScheme}.png`) });
        await map.screenshot({ path: join(ROOT, "target", `in-common-${width}-${colorScheme}.png`) });
      }
    }

    ingest({ ...post("ann", 1, "", "Could you look at the plan with me?"), channel_id: undefined, subject: "Plan", recipients: { to: ["cal@example.org"], cc: [] } });
    await page.reload();
    await expect(map.getByRole("button", { name: /1 shared record · same link in 3 more/ })).toBeVisible();
    await expect(group).toHaveCount(0);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
