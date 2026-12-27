// What an agent concludes from the records, on one invented folder through the real CLI and
// server: a card opens with it, the map says it on names and lines and draws a tie without
// contact dotted, a comparison opens with its question and with what to know, and you can take
// each of them back. AGENT_SHOTS keeps pictures.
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

test("the screens say what the records add up to, and join two who never write to each other", async ({ page }) => {
  test.setTimeout(240_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-knows-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const post = (id: string, from: string, days: number, channel: string, body_text: string, to: string[] = []) => ({
    type: "message", native_id: `${channel}/${id}`, source_ts: new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z",
    thread_id: `${channel}/${id}`, channel_id: channel, sender_id: from + "@example.org",
    recipients: { to, cc: [] }, is_from_self: false, body_text,
  });
  const shoot = async (name: string, of: Page | Locator = page) => {
    if (!process.env.AGENT_SHOTS) return;
    mkdirSync(join(ROOT, "web/shots/live"), { recursive: true });
    await page.evaluate(() => document.fonts.ready);
    for (const theme of ["dark", "light"] as const) {
      await shotTheme(page, theme);
      await of.screenshot({ path: join(ROOT, `web/shots/live/knows-${name}-${theme}.png`), ...(of === page && { fullPage: true }) });
    }
    await page.setViewportSize({ width: 390, height: 844 });
    await page.screenshot({ path: join(ROOT, `web/shots/live/knows-${name}-phone.png`), fullPage: true });
    await page.setViewportSize({ width: 1280, height: 900 });
  };
  const fits = async () => {
    await page.setViewportSize({ width: 360, height: 810 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    await page.setViewportSize({ width: 1280, height: 900 });
  };
  try {
    cli(["scope", "add", "demo-chat"]);
    cli(["scope", "allow", "demo-chat", "all"]);
    const { stored } = JSON.parse(cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-chat", account_id: "sam@example.com",
      channels: { CWEIR: "weir-survey", CDOCK: "dock-crew" },
      records: [
        post("raw", "maya", 9, "CWEIR", "Send the raw readings before we pick a bank."),
        post("where", "maya", 6, "CWEIR", "Where are the raw readings for the weir?"),
        post("date", "maya", 3, "CWEIR", "No date for the Ferry log until the gauges agree."),
        post("ask", "maya", 1, "DMAYA", "Can you send me the gauge readings by Friday?", ["sam@example.com"]),
        post("report", "maya", 2, "CWEIR", "I am working on the gauge table for the weir."),
        post("ferry", "dan", 5, "CDOCK", "The Ferry log is copied up to June. I need gauge numbers for the rest."),
        post("rest", "dan", 2, "CDOCK", "Still no gauge numbers, so the Ferry log waits."),
        post("hello", "dan", 4, "DDAN", "Can you ask around for gauge numbers?", ["sam@example.com"]),
      ],
    })));
    for (const name of ["Maya", "Dan"])
      cli(["intake"], [`${name} works on the river.`, "person", name, `I asked ${name} about the survey.`, "When it was due", "Replied that afternoon", name.toLowerCase() + "@example.org", "demo-chat", "yes", ""].join("\n"));
    cli(["intake"], ["Ferry log is a project on the river.", "thing", "Ferry log", "work/project", "A milestone slips", "The river rises", "Will it land on time?", "demo-chat", "yes", ""].join("\n"));
    const cite = (id: string, excerpt: string) => ({ record: stored.find((r: { native_id: string }) => r.native_id.endsWith("/" + id)).id, excerpt });
    const file = join(data, "insights.json");
    writeFileSync(file, JSON.stringify({ insights: [
      { about: "Maya", topic: "focus", short: "one table all gauges agree on", says: "Wants every gauge to agree before anything gets a date, and is building the table that would show it.",
        records: [cite("report", "gauge table for the weir"), cite("date", "until the gauges agree")] },
      { about: "Maya", topic: "style", short: "evidence first", says: "Asks for the raw readings before any choice, and does not settle for a summary.",
        records: [cite("raw", "Send the raw readings"), cite("where", "Where are the raw readings")] },
      { about: "Dan", topic: "between", with: "Maya", short: "needs the gauge table of", says: "Dan's log is stuck on numbers that Maya already has. They ask for them in different channels.",
        records: [cite("rest", "Still no gauge numbers"), cite("report", "gauge table for the weir")] },
      { about: "Ferry log", topic: "state", short: "half done, no numbers", says: "Copied up to June. The rest waits for numbers nobody has sent.",
        records: [cite("ferry", "copied up to June"), cite("rest", "so the Ferry log waits")] },
    ] }));
    const receipt = JSON.parse(cli(["intake", "draft", file, "--json"]));
    expect(receipt.insights).toHaveLength(4);
    cli(["sync"]);
    cli(["recommend", "Should I send Maya the gauge readings today or wait?", "--about", "maya", "--wait", "60"]);

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    const open = (path: string) => page.goto(new URL(path, page.url()).href);
    const main = page.locator("main");
    // The invented folder's own words. No picture needs them.
    await open("/today");
    await page.getByRole("button", { name: "I wrote it down" }).click();

    // Her card opens with it. The words behind it wait in one fold.
    await open("/world/person/maya");
    const know = main.getByRole("region", { name: "What to know" });
    await expect(main.getByRole("heading", { level: 2 }).first()).toHaveText("What to know");
    await expect(know.locator("dt")).toHaveText(["Focus now", "How they work", "With Dan"]);
    await expect(know).toContainText("does not settle for a summary");
    await expect(know.getByText("Send the raw readings")).toBeHidden();
    await expect(main.getByText("Their own report")).toBeVisible();
    await fits();
    await shoot("person");
    await know.getByText(/^Read by your agent from \d+ records$/).click();
    await expect(know.getByText("Send the raw readings")).toBeVisible();

    // The map says it on the names, and on a dotted line between two who never wrote to
    // each other. The line has the records of both behind it.
    await open("/world");
    const map = page.getByRole("region", { name: "Knowledge map" });
    await expect(map.locator(".ml-node", { hasText: "Ferry log" })).toContainText("half done, no numbers");
    await expect(map.locator(".ml-node", { hasText: "Maya" })).toContainText("one table all gauges agree on");
    await expect(map.locator('path[data-known="apart"]')).not.toHaveCount(0);
    await expect(map.getByRole("group", { name: "Legend" })).toContainText("No direct contact");
    await fits();
    await shoot("map", map);
    const detail = map.getByRole("region", { name: "Selected context" });
    await detail.getByRole("button", { name: /^Dan ⋯ Maya|^Maya ⋯ Dan/ }).click();
    await expect(detail).toContainText("They ask for them in different channels.");
    await expect(detail).toContainText("None shows the two dealing with each other directly.");
    await shoot("dotted", map);
    // So does the map of one of them.
    await open("/world?focus=dan");
    await expect(map.locator('line[data-known="apart"]')).toHaveCount(1);
    await expect(map.locator(".km-pin", { hasText: "Maya" })).toBeVisible();
    await fits();
    await shoot("one", map);

    // Today says it in place of the points of a report.
    await open("/today");
    const doing = page.locator('[data-panel="today.doing"]');
    await expect(doing).toContainText("Wants every gauge to agree before anything gets a date");
    await expect(doing).not.toContainText("I am working on");
    await fits();
    await shoot("today");

    // The decision page is its question, what it is for, and what to know of her.
    await page.getByRole("link", { name: "Compare choices" }).first().click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Should I send Maya the gauge readings today or wait?");
    await expect(main.locator(".head")).toContainText(/Choose (how to answer|what to do about) Maya\. Your choice is only written down\. Nothing is sent\./);
    await expect(main.getByRole("region", { name: "What to know about Maya" })).toContainText("Asks for the raw readings before any choice");
    await fits();
    await shoot("compare");

    // You take one back. The rest stays, and the agent cannot hand the same words in again.
    await open("/world/person/maya");
    await know.getByText(/^Read by your agent from/).click();
    await know.locator(".knows-behind", { hasText: "How they work" }).getByRole("button", { name: "Not right" }).click();
    await expect(know.locator("dt")).toHaveText(["Focus now", "With Dan"]);
    expect(JSON.parse(cli(["intake", "draft", file, "--json"])).insights).toHaveLength(3);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
