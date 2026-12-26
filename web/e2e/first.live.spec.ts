// First launch (issue 54): the production binary, `target/debug/rehearsal`, on an empty
// data folder, entered by the link `rehearsal up` prints. The screens open on one that
// works, link only to screens the server fills, and ask the server for no view it does
// not serve. An unknown situation or person explains once and leads
// back. Each test starts its own server with `up` and stops it with `down`, over its
// own port.
import { test as base, expect, type Locator, type Page } from "@playwright/test";
import { execFile, execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { existsSync, mkdtempSync, readFileSync, renameSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { removeFolder } from "./folder";
import { shotTheme } from "./shotTheme";
import { agentRequest, checkAgentLinks } from "./agentLinks";
import { moreViews, searchFor } from "./walk";

const run = promisify(execFile);
const ROOT = join(import.meta.dirname, "..", "..");
const BINARY = join(ROOT, "target", "debug", "rehearsal");

type Up = { link: string; origin: string; data: string };
/** What the page asked of the server, what failed, and what went wrong in the page. */
type Seen = { asked: string[]; failed: string[]; errors: string[] };

const test = base.extend<{ up: Up; seen: Seen }>({
  up: async ({}, use) => {
    if (!existsSync(BINARY)) throw new Error("build the binary first: cargo build -p cli");
    const dir = mkdtempSync(join(tmpdir(), "rehearsal-first-"));
    const data = join(dir, "data");
    const rehearsal = (...args: string[]) => run(BINARY, ["--data", data, ...args], { timeout: 90_000 });
    try {
      const { stdout } = await rehearsal("up");
      const link = stdout
        .split("\n")
        .find((l) => l.startsWith("Open the screens: "))
        ?.slice("Open the screens: ".length);
      if (!link) throw new Error(`rehearsal up printed no link: ${stdout}`);
      await use({ link, origin: new URL(link).origin, data });
    } finally {
      await rehearsal("down").catch(() => undefined);
      removeFolder(dir);
    }
  },
  baseURL: async ({ up }, use) => use(up.origin),
  // Nothing leaves 127.0.0.1, and nothing errs in the page or the console.
  seen: [
    async ({ page }, use) => {
      const seen: Seen = { asked: [], failed: [], errors: [] };
      const offsite: string[] = [];
      await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.hostname === "127.0.0.1") return route.continue();
        offsite.push(url.href);
        return route.abort("internetdisconnected");
      });
      page.on("request", (r) => seen.asked.push(new URL(r.url()).pathname));
      page.on("response", (r) => {
        if (r.status() >= 400) seen.failed.push(`${r.status()} ${new URL(r.url()).pathname}`);
      });
      page.on("pageerror", (e) => seen.errors.push(String(e)));
      page.on("console", (m) => {
        if (m.type() === "error") seen.errors.push(m.text());
      });
      await use(seen);
      expect(offsite, "requests that left 127.0.0.1").toEqual([]);
      expect(seen.errors, "errors in the page").toEqual([]);
    },
    { auto: true },
  ],
});

const panel = (page: Page, screen: string, id: string) => page.locator(`[data-panel="${screen}.${id}"]`);
const nav = (page: Page) => page.getByRole("navigation", { name: "Screens" }).getByRole("link");
const ready = (page: Page) => expect(page.locator("main[data-ready='true']")).toBeVisible();
const views = (seen: Seen) => [...new Set(seen.asked.filter((p) => p.startsWith("/view/")))].sort();

/** In by the link `up` printed: the token becomes a cookie, and the address loses it. */
async function enter(page: Page, up: Up) {
  await page.goto(up.link);
  await expect(page).toHaveURL(`${up.origin}/`);
  expect(page.url()).not.toContain("token");
  await ready(page);
}

/** A first run needs no upload. Import is still available. */
async function firstScreen(page: Page) {
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Today");
  const first = panel(page, "today", "situations");
  await expect(first.getByRole("link", { name: "Add a person" })).toBeVisible();
  await expect(first).toContainText("Compare choices");
  await expect(page.locator("main .btn-p")).toHaveCount(1);
  await expect(page.locator("main")).not.toContainText("0 to decide");
  await expect(nav(page)).toHaveText(["Today", "World", "Ledger", "Sources"]);
  await expect(nav(page).filter({ hasText: "Today" })).toHaveAttribute("aria-current", "page");
  await expect(page.locator("main").getByRole("link", { name: "Add a source" })).toHaveAttribute("href", "/sources");
  await expect(page.locator('a[href^="/s/"],a[href^="/chat/"],a[href^="/world/"]')).toHaveCount(0);
}

async function sourcesScreen(page: Page) {
  const sources = panel(page, "sources", "sources");
  await expect(sources).toHaveAttribute("data-state", "empty");
  await expect(sources).toContainText("Add a source");
  // One primary action, and it works: it opens the file chooser.
  await expect(page.locator("main .btn-p")).toHaveText(["Add a source"]);
  await expect(page.getByRole("button", { name: "Add a source" })).toBeEnabled();
  await page.getByText("Automated senders, storage, privacy and local model").click();
  // Nothing offered that does nothing yet: Where data lives exports and deletes (package 6.3).
  await expect(page.getByRole("button", { name: /everything/ })).toHaveText(["Export everything", "Delete everything"]);
  await expect(nav(page)).toHaveText(["Today", "World", "Ledger", "Sources"]);
  await expect(nav(page).filter({ hasText: "Sources" })).toHaveAttribute("aria-current", "page");
  // No live link names an example situation, run or entity.
  const hrefs = await page.locator("a[href]").evaluateAll((as) => as.map((a) => a.getAttribute("href") ?? ""));
  expect(hrefs.filter((h) => h !== "/world" && h !== "/today" && /^\/(today|s|chat|world)(\/|$)/.test(h))).toEqual([]);
}

test("How Rehearsal thinks replays an estimate correction without writing to the personal folder", async ({ page, up, seen }) => {
  const writes:string[] = [];
  page.on("request", r=>{ if(r.method()==="POST") writes.push(r.url()); });
  await enter(page, up);
  await firstScreen(page);
  const lesson = page.getByRole("region", { name:"How Rehearsal thinks" });
  const shot = async (step:number) => {
    if (!process.env.THINKING_SHOTS) return;
    await page.evaluate(() => document.fonts.ready);
    for (const theme of ["dark","light"] as const) {
      await shotTheme(page, theme);
      await lesson.screenshot({path: join(ROOT,"web/shots/live/thinking-"+step+"-"+theme+".png")});
    }
  };
  await expect(lesson).toBeVisible();
  await expect(lesson).toContainText("Cedar Ridge");
  const next = lesson.getByRole("button", {name:/Next/});
  for (const [i,text] of ["six hours","four hours","24 of 40","seven hours","14 of 40"].entries()) {
    if (i) await next.press("Enter");
    await expect(lesson).toContainText(text);
    if (i < 2) {
      await expect(lesson.locator('[data-place="field"]')).toHaveAttribute("data-phase", i ? "outbound" : "idle", {timeout: 2400});
    }
    if (i === 4) {
      const replays = lesson.locator(".example-runs");
      await expect(replays.first().locator("[data-hit=true]")).toHaveCount(24);
      await expect(replays.last().locator("[data-hit=true]")).toHaveCount(14);
    }
    await shot(i+1);
  }
  await page.setViewportSize({width:320,height:740});
  await expect(lesson).toContainText("10 fewer");
  expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  await lesson.getByRole("button", {name:"Start over"}).click();
  await expect(lesson).toContainText("six hours");
  expect(writes).toEqual([]);
  expect(seen.failed).toEqual([]);
});

// First run in one chat, sentence 5: an agent started the server, so no terminal showed
// the recovery phrase. Today shows its 24 words until you say you wrote them down, and
// after that neither the page nor `rehearsal up` shows them again.
test("Today shows the recovery phrase until you say you wrote it down, then never again", async ({ page, up, seen }) => {
  await enter(page, up);
  const phrase = page.getByRole("region", { name: "Your recovery phrase" });
  const words = phrase.getByRole("listitem");
  await expect(words).toHaveCount(24);
  const shown = await words.allTextContents();
  expect(new Set(shown).size).toBeGreaterThan(1);
  // The first decision keeps the one primary action.
  await firstScreen(page);
  await page.reload();
  await ready(page);
  await expect(words, "a reload before writing it down shows the same words").toHaveText(shown);
  await phrase.getByRole("button", { name: "I wrote it down" }).click();
  await expect(phrase).toHaveCount(0);
  expect(existsSync(join(up.data, "key.unshown")), "rehearsal up will not show it either").toBe(false);
  await page.reload();
  await ready(page);
  await firstScreen(page);
  await expect(page.getByRole("region", { name: "Your recovery phrase" })).toHaveCount(0);
  expect(seen.failed).toEqual([]);
});

test("the link up prints opens Today on an empty folder, with its first action, and survives a reload", async ({ page, up, seen }) => {
  await enter(page, up);
  await firstScreen(page);
  await expect(page.getByRole("button", { name: "Confirm and save" })).toHaveCount(0);
  expect(views(seen)).toEqual(["/view/today"]);
  expect(seen.failed, "requests the server refused").toEqual([]);

  await page.reload();
  await ready(page);
  await firstScreen(page);
  expect(views(seen)).toEqual(["/view/today"]);
  expect(seen.failed, "requests the server refused").toEqual([]);
  expect(seen.asked.filter((p) => p.startsWith("/fixtures/"))).toEqual([]);
});

test("add a person by keyboard, review the draft and describe the first decision on a phone", async ({ page, up, seen }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await enter(page, up);
  await page.getByRole("link", { name: "Add a person" }).press("Enter");
  const intake = panel(page, "world", "intake");
  await expect(intake.getByLabel("What are you adding")).toHaveValue("person");
  await expect(intake.getByLabel(/Describe it/)).toBeFocused();
  await intake.getByLabel(/Describe it/).fill("Maya reviews the river survey.");
  await intake.getByLabel("Name", { exact: true }).fill("Maya");
  await intake.getByLabel(/recent exchange/).fill("I asked for a review.");
  await intake.getByLabel(/going on/).fill("When the draft was ready");
  await intake.getByLabel(/What did they do/).fill("Replied that afternoon");
  await intake.getByLabel(/address/).fill("maya@example.org");
  await intake.getByLabel(/evidence/).fill("mail");
  await intake.getByRole("button", { name: "Save draft" }).press("Enter");
  const confirm = intake.getByRole("button", { name: "Confirm" });
  await expect(confirm).toBeVisible();
  await page.reload();
  await expect(confirm).toBeInViewport();
  await expect(panel(page, "world", "graph")).not.toContainText("Maya");
  await confirm.press("Enter");
  await expect(page.getByLabel(/in your words/)).toBeFocused();
  await expect(page.getByLabel("About whom")).toHaveValue("maya");
  await page.getByLabel(/in your words/).fill("Should I ask for a review today?");
  await page.getByRole("button", { name: "Find people and decisions" }).press("Enter");
  await expect(page.getByLabel("Who or what is it about?").locator("option:checked")).toHaveText("Maya");
  await page.getByRole("button", { name: "Confirm and save" }).press("Enter");
  await expect(page.getByRole("article").getByRole("link", { name: "Compare choices" })).toBeVisible({ timeout: 15_000 });
  await expect(page.getByRole("link", { name: "Add a person" })).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  expect(seen.failed).toEqual([]);
});

/** A day of the examples' week, whose Monday is 7 December 2026, moved to last week as
 * `start` moves it (#235). */
function lastWeek(day: string) {
  const back = ((new Date().getUTCDay() + 6) % 7) + 7;
  const since = Date.parse(day) - Date.parse("2026-12-07");
  return new Date(Date.now() - back * 86400_000 + since).toISOString().slice(0, 10);
}

/** An example's mail, dated as `start` dates it. */
function recent(file: string) {
  return readFileSync(join(ROOT, "integrations/examples", file), "utf8")
    .replaceAll(/2026-12-0[78]/g, (day) => lastWeek(day));
}

async function withLauncher(page: Page, mode: "personal" | "demo" | "map" | "calibration" | "updates" | "field" | "case", check: (personal: string) => Promise<void>) {
  test.setTimeout(180_000);
  const dir = mkdtempSync(join(tmpdir(), "rehearsal demo "));
  const capture = join(dir, "opened");
  const personal = join(dir, "personal");
  // Capture the operating system's browser handoff. Run the actual CLI and screens.
  for (const opener of ["open", "xdg-open"]) {
    writeFileSync(join(dir, opener), '#!/bin/sh\nprintf "%s" "$1" > "$CAPTURE"\n', { mode: 0o700 });
  }
  try {
    const { stdout, stderr } = await run(join(ROOT, "start"), mode === "personal" ? [] : [mode], {
      cwd: dir,
      env: { ...process.env, TMPDIR: dir, PATH: dir + ":" + process.env.PATH, CAPTURE: capture, REHEARSAL_HOME: personal, REHEARSAL_BIN: BINARY },
    });
    const link = readFileSync(capture, "utf8");
    const token = new URL(link).searchParams.get("token");
    expect(token).toBeTruthy();
    expect(stdout + stderr).not.toContain(token);
    expect(stdout).toContain("down");
    if (mode==="personal") {
      expect(stdout).toContain(BINARY+" --data ");
      expect(stdout).toMatch(/private terminal.* up/m);
      expect(stdout+stderr).not.toContain("shown this once");
    }
    expect(existsSync(personal)).toBe(mode === "personal");
    if (mode === "personal") expect(stdout).toContain(`Data folder: ${personal}\n`);
    const folder = mode === "personal" ? personal : stdout.match(/^Data folder: (.+)$/m)![1];
    // Only a personal folder keeps its recovery phrase waiting for Today. A temporary
    // example's key goes with its folder, so its Today shows no phrase.
    expect(existsSync(join(folder, "key.unshown")), "the recovery phrase waits").toBe(mode === "personal");
    await page.goto(link);
    await expect(page).not.toHaveURL(/token=/);
    await check(folder);
  } finally {
    await page.close();
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.isDirectory()) await run(BINARY, ["--data", join(dir, entry.name), "down"]);
    }
    removeFolder(dir);
  }
}

test("the agent opens a personal folder without importing examples and leaves a proposed person for review", async ({ page, seen }) => {
  await withLauncher(page, "personal", async (folder) => {
    await firstScreen(page);
    await expect(page.getByRole("region", { name: "Your recovery phrase" }).getByRole("listitem")).toHaveCount(24);
    await page.getByText("Start with an agent", { exact: true }).click({ timeout: 2500 });
    await checkAgentLinks(page, /connectors you have and which are missing.*up to five.*people, projects and links.*first decision.*rehearse/);
    expect(await agentRequest(page)).toMatch(/this chat.*user messages.*preview/i);
    await page.getByRole("link", { name: "Sources", exact: true }).click();
    await sourcesScreen(page);
    const home = panel(page,"sources","home");
    await expect(home).toContainText(BINARY);
    await expect(home).toContainText(folder);
    await expect(home).toContainText("private terminal");
    await page.getByText("Use a connector in Claude Code or Codex").click();
    await checkAgentLinks(page, /last 7 days/);
    const input = [
      "Rae reviews the newsletter.", "person", "Rae", "We discussed the first draft.",
      "When a draft was ready", "Returned notes", "rae@example.org", "My notes", "keep", "",
    ].join("\n");
    // Model the same handoff used by the project skill, without a model or a connector.
    execFileSync(BINARY, ["--data", folder, "intake"], { input });
    await page.getByRole("link", { name: "World", exact: true }).click();
    await expect(panel(page, "world", "intake")).toContainText("Rae");
    await expect(panel(page, "world", "graph")).not.toContainText("Rae");
    await expect(panel(page, "world", "intake").getByRole("button", { name: "Confirm" })).toBeVisible();
    expect(seen.failed).toEqual([]);
  });
});

test("the calibration demo compares three months of scored forecasts and exposes drift", async ({ page, seen }) => {
  await withLauncher(page, "calibration", async () => {
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
    const chart = panel(page, "ledger", "reliability");
    await expect(chart).toContainText("180 scored");
    await expect(chart.getByText(/If 60%/)).toBeVisible();
    await expect(chart).toContainText(/replies within a working day/i);
    await expect(chart).toContainText("30.0 points");
    await expect(chart).toContainText("0.6 points");
    await expect(chart).toContainText("29.7 points");
    for (const [month, p, observed, score] of [
      ["Sep", "90%", "60%", "0.330"], ["Oct", "59.4%", "60%", "0.240"], ["Nov", "59.7%", "30%", "0.298"],
    ]) {
      const select = chart.getByRole("button", { name: new RegExp(month + " 2026") });
      await select.press("Enter");
      await expect(select).toHaveAttribute("aria-pressed", "true");
      await expect(select).toContainText(score);
      const result = chart.getByRole("status");
      await expect(result).toContainText(p);
      await expect(result).toContainText(observed);
      if (process.env.CALIBRATION_SHOTS) {
        await select.click();
        await page.evaluate(() => document.fonts.ready);
        for (const theme of ["light", "dark"] as const) {
          await shotTheme(page, theme);
          await chart.screenshot({ path: join(ROOT, "web/shots/live/calibration-" + month.toLowerCase() + "-" + theme + ".png") });
        }
      }
    }
    await page.setViewportSize({ width: 390, height: 844 });
    await page.reload();
    await expect(chart.getByRole("button", { name: /Nov 2026/ })).toHaveAttribute("aria-pressed", "true");
    await expect(chart.getByRole("status")).toContainText("30%");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    if (process.env.CALIBRATION_SHOTS) {
      await shotTheme(page, "light");
      await page.evaluate(() => document.fonts.ready);
      await chart.screenshot({ path: join(ROOT, "web/shots/live/calibration-nov-phone.png") });
    }
    await chart.getByRole("button", { name: /Sep 2026/ }).click();
    await expect(chart.getByRole("status")).toContainText("90%");
    await page.getByRole("button", { name: "Oldest" }).first().click();
    await expect(panel(page, "ledger", "forecasts")).toContainText("90%");
    await expect(chart).toContainText("180 scored");
    expect(seen.failed).toEqual([]);
  });
});

// Screen text includes the receipt as well as the saved inbox row. A textarea's
// current value (and the text on the clipboard) isn't part of innerText.
const internalKey = /[a-f0-9]{64}|(?:sit|people)-[a-f0-9]+|sha256:/i;

test("Today cites the message behind the demo's unanswered ask", async ({ page }) => {
  await withLauncher(page, "updates", async (folder) => {
    // The example messages have no cursor. Mark the inbox read past the
    // two-day reply window so the actual unanswered-ask trigger can fire.
    const cli = ["--data", folder];
    execFileSync(BINARY, [...cli, "ingest", "--stdin"], {
      input: JSON.stringify({ source: "demo-mail", records: [], cursor: { position: "end", watermark: lastWeek("2026-12-10") + "T00:00:00Z" } }),
    });
    await run(BINARY, [...cli, "recommend", "--wait", "0"]);
    await page.reload();
    const card = page.getByRole("article").filter({ hasText: /unanswered ask/i });
    await expect(card).toBeVisible({ timeout: 30_000 });
    expect.soft(await page.locator("body").innerText()).not.toMatch(internalKey);
    const message = card.getByRole("link", { name: /maya.* · demo-mail · \d{1,2} [a-z]{3}/i });
    await expect(message).toBeVisible();
    await message.click();
    await expect(page.getByRole("region", { name: "Cited record" })).toContainText("I left notes on section one");
  });
});

test("demo sources are readable on Today, in Ask, in the copied status note and in Sources", async ({ page, context, seen }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await withLauncher(page, "demo", async () => {
    const checkScreen = async (screen: string) =>
      expect.soft(await page.locator("body").innerText(), screen).not.toMatch(internalKey);

    const decision = page.getByRole("article").filter({ hasText: "review section two" });
    await expect(decision).toBeVisible();
    await checkScreen("Today");
    await decision.getByRole("link", { name: "Compare choices" }).click();
    const send = page.getByRole("form", { name: /send them the message now/i });
    await send.getByRole("link", { name: "Rehearse" }).click();
    await page.getByRole("button", { name: "Ask about Maya" }).click();
    const question = page.getByLabel("Question about past records");
    await question.fill("What did Maya say about the river survey?");
    await question.press("Enter");
    const evidence = page.getByRole("region", { name: "Past evidence" });
    await expect(evidence).toContainText("I left notes on section one");
    await expect(evidence).toContainText(/maya.* · demo-mail · \d{1,2} [a-z]{3}/i);
    await checkScreen("Ask");
    const message = await evidence.getByRole("link").evaluateAll(links => links[0]?.getAttribute("href") ?? "");
    expect.soft(message).toMatch(/^\/sources\?record=/);

    await page.getByRole("button", { name: "Back to draft" }).click();
    await page.getByRole("link", { name: "Compare choices" }).click();
    await send.getByRole("button", { name: "I’m taking this" }).click({ timeout: 120_000 });
    await expect(page.locator('[data-panel="compare.take"]').getByRole("status")).toContainText("Nothing was sent.");
    await nav(page).filter({ hasText: "Today" }).click();
    const note = panel(page, "today", "note");
    const draft = note.getByLabel("Draft for someone else");
    await expect(draft).toHaveValue(/- Decided: .*review section two/);
    await expect(draft).toHaveValue(/- Next: .*river survey/);
    await checkScreen("Status note");
    const text = await draft.inputValue();
    expect.soft(text).not.toMatch(internalKey);
    for (const line of text.split("\n").filter(l => l.startsWith("- "))) {
      expect.soft(line).toMatch(/\[Source \d+\]$/);
    }
    expect.soft(text).toMatch(/- Decided: .*\[Source 1\]/);
    expect.soft(text).toMatch(/- Next: .*\[Source 2\]/);
    expect.soft(await note.getByRole("link").evaluateAll(links => links.map(a => a.getAttribute("href"))))
      .toEqual([expect.stringMatching(/^\/s\//), message]);
    await note.getByRole("button", { name: "Copy" }).click();
    await expect(note.getByRole("status")).toHaveText("Copied");
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect.soft(copied).toBe(text);
    expect.soft(copied).not.toMatch(internalKey);

    await nav(page).filter({ hasText: "Sources" }).click();
    const inbox = panel(page, "sources", "inbox");
    await expect(inbox).toBeVisible();
    await page.evaluate(() => {
      const clipboardData = new DataTransfer();
      clipboardData.setData("text/plain", "The survey is ready for review.");
      document.body.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true }));
    });
    await inbox.getByLabel(/Place pasted text as/).selectOption("record");
    await expect(inbox.locator(".pill")).toHaveText("Filed");
    await checkScreen("Sources");
    await expect(page.locator("[data-note]")).toContainText("Pasted text, filed as a record");
    await expect(inbox).toContainText("Filed as a record");
    expect(seen.failed).toEqual([]);
  });
});

test("the agent demo opens a private, isolated decision, practises a draft and records a choice", async ({ page, seen }) => {
  await withLauncher(page, "demo", async () => {
    const capture = async (name: string, selector: string) => {
      if (!process.env.AGENT_SHOTS) return;
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["light", "dark"] as const) {
        await shotTheme(page, theme);
        await page.locator(selector).screenshot({ path: join(ROOT, "web/shots/live/" + name + "-" + theme + ".png") });
      }
    };
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Today");
    const compare = page.getByRole("article").getByRole("link", { name: "Compare choices" });
    await expect(compare).toBeVisible();
    await expect(page.locator("main")).toContainText("Maya");
    await compare.click();
    await expect(page.locator(".cmp")).toContainText(/reply within two days/i, { timeout: 120_000 });
    await expect(page.getByRole("button", { name: "I’m taking this" }).first()).toBeEnabled({ timeout: 120_000 });
    await page.getByRole("link", { name: "Today", exact: true }).first().click();
    await expect(page.locator("main")).toContainText("Recommendation held back");
    await expect(page.locator("main")).not.toContainText("No decision is waiting");
    await compare.click();
    const reasoning = page.getByRole("region",{name:"Behind this comparison"});
    await expect(reasoning).toContainText(/50%.*starting/i);
    await expect.soft(reasoning).toContainText("Time to reply · 1 hour", {timeout:1200});
    await expect(reasoning).toContainText(/reply within two days/i);
    await expect(reasoning).toContainText("Anything they write back counts as a reply");
    const replyTime = page.locator(".cmp tr").filter({hasText:"Median among replies"});
    await expect.soft(replyTime).toContainText("How long until they reply?", {timeout:1500});
    await expect.soft(replyTime).toContainText("59 minutes",{timeout:1800});
    await expect.soft(replyTime).toContainText("2 minutes to 28 hours 16 minutes",{timeout:1800});
    await expect.soft(replyTime).not.toContainText(/\d+\.\d+ hours/,{timeout:900});
    const send = page.getByRole("form", { name: /send them the message now/i });
    await send.getByRole("link", { name: "Rehearse" }).click();
    await expect(page.locator("main")).toContainText("Nothing is sent");
    await expect(page.locator("main")).toContainText("Timing practice only");
    await page.getByLabel("Your draft").fill("Could you review section two by Friday?");
    await page.getByRole("button", { name: "Ask about Maya" }).click();
    const question = page.getByLabel("Question about past records");
    await question.fill("What did Maya say about the river survey?");
    await question.press("Enter");
    const evidence = page.getByRole("region", { name: "Past evidence" });
    await expect(evidence).toContainText("Please send the river survey one section at a time.");
    await expect(evidence).toContainText("demo-mail");
    await expect.soft(evidence).not.toContainText(/[0-9a-f]{64}/i, {timeout:1200});
    await capture("tour-evidence", '[data-panel="rehearse.chat"]');
    await page.getByRole("button", { name: "Back to draft" }).click();
    await expect(page.getByLabel("Your draft")).toHaveValue("Could you review section two by Friday?");
    await page.getByRole("button", { name: "Practise draft" }).click();
    await expect(page.locator(".msg.me")).toContainText("section two");
    await expect(page.locator(".msg:not(.me)")).toHaveCount(0);
    await page.getByRole("link", { name: "Compare choices" }).click();
    await send.getByRole("button", { name: "I’m taking this" }).click();
    await page.locator('[data-panel="compare.take"]').getByRole("link", { name: "Open Ledger" }).click();
    await expect(panel(page, "ledger", "forecasts")).toContainText(/Maya.*reply within two days/i);
    await page.reload();
    await expect(panel(page, "ledger", "forecasts")).toContainText(/Maya.*reply within two days/i);
    await nav(page).filter({hasText:"Today"}).click();
    const personal = page.getByRole("region",{name:"For you"});
    await expect(personal).toContainText("1 choice");
    await expect(personal).toContainText("1 move");
    // Maya's request is an open item you owe, so it comes before your latest choice.
    await expect(personal).toContainText(/still do this in time\.\s*Please send the river survey/);
    await personal.getByText("What shaped this suggestion?").click();
    await personal.getByLabel("My priority").selectOption("review");
    await expect(personal).toContainText("You chose");
    await capture("tour-personal", ".personal");
    await expect(personal).toContainText(/send them the message now/i);
    await page.getByRole("link", { name: "Sources", exact: true }).click();
    const handed = page.getByRole("row").filter({ hasText: "demo-mail" });
    await expect(handed).toContainText("Handed in by a coding agent");
    await expect(handed).toContainText("1 person");
    await expect(handed.locator(".num")).toHaveText("2");
    await expect(handed).toContainText("Imported");
    await expect(handed).not.toContainText("Not read yet");
    await page.getByText("Use a connector in Claude Code or Codex").click();
    const prompt = page.getByLabel("Paste this in the chat you already have open");
    await expect(prompt).toHaveValue(/last 7 days/);
    await prompt.focus();
    expect(await prompt.evaluate((el: HTMLTextAreaElement) => el.selectionEnd - el.selectionStart)).toBe((await prompt.inputValue()).length);
    await prompt.press("Tab");
    await capture("tour-handoff", ".agent-import");
    await page.getByRole("link", { name: "World", exact: true }).click();
    const graph = panel(page, "world", "graph");
    await expect(graph.locator(".relation-list")).toContainText("Maya → Cedar · Reviews");
    await expect(graph).toContainText("Cedar Mill");
    await expect(graph).toContainText("Adds delay");
    await searchFor(page, "Maya");
    await graph.getByRole("button", { name: /Recorded choice/ }).click({timeout: 4000});
    await expect(graph.getByRole("region",{name:"Selected context"})).toContainText(/send them the message now/i);
    await expect(graph.getByRole("link",{name:"Open Ledger"})).toHaveAttribute("href","/ledger");
    await capture("tour-graph", '[data-panel="world.graph"]');
    // The links under Maya's map are hers. The whole map lists the rest.
    await expect(graph.locator(".relation-list")).not.toContainText("Packing time");
    await graph.getByRole("navigation", { name: "Breadcrumb" }).getByRole("link", { name: "Map", exact: true }).click();
    await graph.getByRole("link", { name: "Packing time" }).first().click();
    await expect(page.locator("main")).toContainText("Minutes per crate · 8 to 32, best 20");
    expect(seen.failed).toEqual([]);
  });
});

// Issue #269: with nothing connected, Rehearse says once that it is timing practice and
// leads to Sources, which finds a model server already running on this machine and writes
// the opt-ins. The model is a loopback stand-in that replays one stored first draft.
const STORED_DRAFT = "Yes, I can send section two first, by Thursday.";
async function storedModel() {
  const drafts: string[] = [];
  const server = createServer((req, res) => {
    let body = "";
    req.on("data", (chunk) => (body += chunk));
    req.on("end", () => {
      const reply = (status: number, json: unknown) => {
        res.writeHead(status, { "Content-Type": "application/json" });
        res.end(JSON.stringify(json));
      };
      if (req.method === "GET" && req.url === "/v1/models") return reply(200, { object: "list", data: [{ id: "stored-local", object: "model" }] });
      if (req.method === "POST" && req.url === "/v1/chat/completions" && body.includes("You write to")) {
        drafts.push(body);
        const content = JSON.stringify({ draft: STORED_DRAFT, assumed: ["Thursday still suits you"] });
        return reply(200, { choices: [{ finish_reason: "stop", message: { content } }] });
      }
      // Only a first draft is stored. Any other call fails, as a model with no answer would.
      reply(503, { error: "no stored reply" });
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const port = (server.address() as AddressInfo).port;
  return { port, drafts, close: () => new Promise((done) => server.close(done)) };
}

test("with no model Rehearse is timing practice with one next step, and Sources sets up a running local model", async ({ page }) => {
  const model = await storedModel();
  try {
    await withLauncher(page, "demo", async () => {
      const main = page.locator("main");
      await page.getByRole("article").getByRole("link", { name: "Compare choices" }).click();
      // The page asks for a first draft once it knows where a draft would go: wait for both.
      const asked = page.waitForResponse((r) => new URL(r.url()).pathname === "/rehearse/draft");
      await page.getByRole("form", { name: /send them the message now/i }).getByRole("link", { name: "Rehearse" }).click();
      await asked;
      const chat = panel(page, "rehearse", "chat");
      await expect(chat.getByRole("heading", { name: "Timing practice" })).toBeVisible();
      await expect(main).toContainText("Timing practice only");
      // One notice and one next step: no second line about the draft, none about confirming it.
      await expect(panel(page, "rehearse", "notes")).toContainText("Practise a draft to get wording notes.");
      await expect(main.getByRole("link", { name: "Set up a local model" })).toHaveCount(1);
      await expect(main).not.toContainText(/No suggested draft|can’t be confirmed|Personal replies are unavailable/);
      await expect(page.getByLabel("Your draft")).toHaveValue("");
      const rehearse = page.url();

      await main.getByRole("link", { name: "Set up a local model" }).click();
      const setup = panel(page, "sources", "model");
      await expect(setup).toBeInViewport();
      await expect(setup).toContainText("Off");
      await setup.getByLabel("Another port").fill(String(model.port));
      await setup.getByRole("button", { name: "Find a model" }).click();
      await setup.getByLabel(new RegExp("stored-local.*port " + model.port)).check();
      const records = setup.getByLabel("Let it read my records");
      const voice = setup.getByLabel("Check replies against past messages");
      await expect(voice).toBeDisabled();
      await records.check();
      await expect(voice).toBeEnabled();
      await setup.getByRole("button", { name: "Use this model" }).click();
      await expect(setup).toContainText("On · stored-local");
      await expect(setup.locator(".btn-p")).toHaveCount(0);

      await page.goto(rehearse);
      await expect(page.getByLabel("Your draft")).toHaveValue(STORED_DRAFT);
      await expect(chat.getByRole("heading", { name: "Draft practice" })).toBeVisible();
      await expect(main).toContainText("Thursday still suits you");
      await expect(main).not.toContainText(/Timing practice only|No suggested draft/);
      await expect(main.getByRole("link", { name: "Change the local model" })).toHaveCount(1);
      expect(model.drafts).toHaveLength(1);
      expect(model.drafts[0]).toContain("Maya");
    });
  } finally {
    await model.close();
  }
});

test("the sidebar works by keyboard, holds only screens that work, and a reload keeps the screen", async ({ page, up, seen }) => {
  await enter(page, up);
  // Tab from the top of the page through the sidebar.
  const reached: string[] = [];
  for (;;) {
    await page.keyboard.press("Tab");
    const at = await page.evaluate(() => {
      const el = document.activeElement as HTMLElement | null;
      return el?.closest(".side") ? (el.textContent ?? "").trim() : null;
    });
    if (at === null) break;
    reached.push(at);
  }
  // The Claude key, after the screens, opens the panel beside them.
  expect(reached).toEqual(["Rehearsal", "/", "Today", "World", "Ledger", "Sources", "Claude"]);

  await nav(page).filter({ hasText: "Ledger" }).focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/ledger$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
  await expect(nav(page).filter({ hasText: "Ledger" })).toHaveAttribute("aria-current", "page");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");

  await page.reload();
  await ready(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");

  // The name at the top leads back to the first screen.
  await page.getByRole("link", { name: "Rehearsal" }).focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/today$/);
  await firstScreen(page);
  expect(views(seen)).toEqual(["/view/ledger", "/view/today"]);
  expect(seen.failed, "requests the server refused").toEqual([]);
});

test("Today leads to the first import and unknown decision links offer a way back", async ({ page, up, seen }) => {
  await enter(page, up);
  await page.locator("main").getByRole("link", { name: "Add a source" }).click();
  await sourcesScreen(page);
  expect(views(seen)).toEqual(["/view/sources", "/view/today"]);
  expect(seen.failed).toEqual([]);
  // Count one failed read per unknown URL. A late stream hello can refresh the view.
  await page.route("**/events", (route) => route.fulfill({ status: 204 }));
  for (const path of ["/s/q3-plan", "/s/q3-plan/runs/1", "/chat/someone"]) {
    await page.goto(path);
    await ready(page);
    await page.getByRole("link", { name: "Return to Today" }).click();
    await firstScreen(page);
  }
  expect(seen.failed).toEqual(["400 /view/compare/q3-plan", "400 /view/runs/q3-plan/1", "400 /view/rehearse/someone"]);
  expect(seen.errors.every((e) => e.includes("400"))).toBe(true);
  seen.errors.length = 0;
});

test("a view the server fills still shows its failure in words when it cannot be read", async ({ page, up, seen }) => {
  // Isolate the failed read. A late stream hello would correctly request a second read.
  await page.route("**/events", (route) => route.fulfill({ status: 204 }));
  await enter(page, up);
  await page.route("**/view/ledger", (route) =>
    route.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "the store could not be read" }) }),
  );
  await nav(page).filter({ hasText: "Ledger" }).click();
  await ready(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
  await expect(page.locator("main")).toContainText("Could not load this screen. The store could not be read.");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "failed");
  await expect(page.locator("main")).not.toContainText("Not available yet");
  // The one error expected here is the browser's own note of the 500.
  expect(seen.errors).toEqual([expect.stringContaining("500")]);
  seen.errors.length = 0;
});

test("configure a work source, inspect its scope and keep sensitive hand-off off", async ({ page, up }) => {
  await enter(page, up);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  await page.getByLabel("Source type").selectOption("handoff");
  await page.getByRole("button", { name: "Add a source" }).click();
  await page.getByLabel("Source name").fill("office");
  await page.getByLabel("Account", { exact: true }).fill("me@example.test");
  await page.getByLabel("Read access").selectOption("person");
  await page.getByLabel("Allowed person").fill("ann@example.test");
  await page.getByLabel("Sensitive").check();
  await expect(page.getByLabel("Model endpoint")).toHaveValue("local");
  await page.getByRole("button", { name: "Save source" }).click();
  const row = page.getByRole("row").filter({ hasText: "office" });
  await expect(row).toContainText("1 person");
  await expect(row).toContainText("Off");
  await expect(row).toContainText("sensitive");
  const never = panel(page, "sources", "never");
  await expect(never).toContainText("office by hand-off: sensitive");
  await expect(never).not.toContainText("until you enable it");
  await expect(page.locator("[data-note]")).toContainText(/hand-off is blocked/i);
  await expect(row.getByRole("button", { name: "Turn on" })).toHaveCount(0);
  await page.reload();
  await expect(row).toContainText("Hand-off");
  await expect(row).toContainText("local");
  await page.getByRole("button", { name: "Sync now" }).click();
  await expect(row).toContainText("Off");
});

test("sign-in stays on the local screen until approved and has recovery instructions", async ({ page, up }) => {
  await enter(page, up);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  await page.getByLabel("Source type").selectOption("graph_mail");
  await page.getByRole("button", { name: "Add a source" }).click();
  await page.getByLabel("Source name").fill("work-inbox");
  await page.getByLabel("Account").fill("me@example.test");
  await page.getByLabel("Entra client ID").fill("invented-app");
  await page.getByRole("button", { name: "Continue to sign-in" }).click();
  const href = await page.getByRole("link", { name: "Sign in to Outlook" }).getAttribute("href");
  expect(new URL(href!).searchParams.get("scope")).toBe("offline_access Mail.Read");
  const row = page.getByRole("row").filter({ hasText: "work-inbox" });
  await expect(row).toContainText("Sign-in needed");
  await expect(row).toContainText("Off");
  await page.getByRole("button", { name: "Done", exact: true }).click();
  await row.getByText("Turn on").click();
  await page.getByRole("button", { name: "Sync now" }).click();
  await expect(row).toContainText("Needs attention");
  await expect(row).toContainText("reconnect");
  await expect(page.locator("body")).not.toContainText("invented-app");
});

test("the export chooser explains sender recognition and routes other files to the Inbox help", async ({ page, up, seen }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await enter(page, up);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  const inbox = panel(page, "sources", "inbox");
  const input = page.getByLabel("An export file to add");
  await page.getByLabel("Your email addresses").fill("sam@example.com");
  const request = page.waitForRequest((req) => new URL(req.url()).pathname === "/drop");
  await input.setInputFiles(join(ROOT, "crates", "server", "tests", "fixtures", "mail", "first.mbox"));
  expect((await request).headers()["x-rehearsal-me"]).toBe("sam@example.com");
  await expect(page.locator("[data-note]")).toContainText("Read first.mbox into mail: 2 new records");
  await expect(inbox).toContainText(/Export file.*\.mbox.*\.ics.*\.ofx/i);
  await expect(inbox).toContainText(/paste/i);
  await input.setInputFiles({ name: "guide.bin", mimeType: "application/octet-stream", buffer: Buffer.from("Use a short agenda.") });
  await expect(page.locator("[data-note]")).toContainText(/drop.*Inbox/i);
  await input.setInputFiles(join(ROOT, "integrations/examples/cedar-conversation.txt"));
  await inbox.getByLabel(/Place cedar-conversation.txt as/).selectOption("record");
  await expect(inbox).toContainText("Filed");
  expect(seen.asked.filter((path) => path === "/drop")).toHaveLength(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

// Issue #128: notices are marked automated as they arrive, counted by sender, and you
// can overrule a sender either way. The mailbox is invented.
test("notices are counted by sender and a sender can be overruled either way", async ({ page, up }) => {
  await enter(page, up);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  const mail = (n: number, from: string, header: string, body: string) =>
    `From ${from} Tue Dec  8 10:0${n}:00 2026\nFrom: ${from}\nTo: sam@example.com\n` +
    `Date: Tue, 08 Dec 2026 10:0${n}:00 +0000\nMessage-ID: <e${n}@example.org>\nSubject: Note ${n}\n${header}\n${body}\n\n`;
  const mbox = [
    mail(1, "builds@code.test", "List-Id: <builds.code.test>\n", "Build 1 passed."),
    mail(2, "builds@code.test", "List-Id: <builds.code.test>\n", "Build 2 passed."),
    mail(3, "maya@example.org", "", "Lunch on Friday?"),
  ].join("");
  await page.getByLabel("Your email addresses").fill("sam@example.com");
  await page.getByLabel("An export file to add").setInputFiles({ name: "notices.mbox", mimeType: "application/mbox", buffer: Buffer.from(mbox) });
  await expect(page.locator("[data-note]")).toContainText("3 new records");
  await page.getByText("Automated senders, storage, privacy and local model").click();
  const automated = panel(page, "sources", "automated");
  await expect(automated).toContainText("2 records from 1 sender are read as automated");
  const builds = automated.locator(".klist > div").filter({ hasText: "builds@code.test" });
  await expect(builds).toContainText("List-Id");
  await expect(automated).not.toContainText("maya@example.org");

  await builds.getByRole("button", { name: "Treat as a person" }).click();
  await expect(page.locator("[data-note]")).toContainText("builds@code.test is read as a person.");
  await expect(builds).toContainText("A person");
  await expect(builds.getByRole("button", { name: "Undo" })).toBeVisible();

  await automated.getByLabel("Mark a sender as automated").fill("maya@example.org");
  await automated.getByRole("button", { name: "Mark", exact: true }).click();
  const maya = automated.locator(".klist > div").filter({ hasText: "maya@example.org" });
  await expect(maya).toContainText("you said it is a machine");
  await expect(automated).toContainText("1 record from 1 sender is read as automated");

  await builds.getByRole("button", { name: "Undo" }).click();
  await expect(builds.getByRole("button", { name: "Treat as a person" })).toBeVisible();
  await expect(automated).toContainText("3 records from 2 senders are read as automated");
});

// Startup jobs can finish after the screen becomes idle. Exercise that
// burst explicitly instead of relying on the machine's scheduling speed.
async function hearJobs(page: Page) {
  await page.addInitScript(() => {
    window.EventSource = class extends window.EventSource {
      constructor(url: string | URL, init?: EventSourceInit) {
        super(url, init);
        window.addEventListener("simulate-jobs", () => {
          for (let i=0; i<5; i++) this.dispatchEvent(new MessageEvent("job", {data:"{}"}));
        });
      }
    };
  });
}
const finishJobs = (page: Page) => page.evaluate(() => window.dispatchEvent(new Event("simulate-jobs")));

test("the knowledge map walks from a dated message to a statement, model link and live decision", async ({ page, seen }) => {
  await hearJobs(page);
  await withLauncher(page, "map", async () => {
    await expect(page).toHaveURL(/\/world\?focus=maya$/);
    // #169. The demo was all added today, so nothing in it is quiet yet. Show the two with no
    // record as they will be after 60 days, to see that hiding them changes no run.
    await page.route((url) => url.pathname === "/view/world", async (route) => {
      const response = await route.fetch();
      const json = await response.json();
      for (const n of json.panels.graph.data.nodes) if (["cedar-mill", "packing-time"].includes(n.id)) n.state = "quiet";
      await route.fulfill({ response, json });
    });
    await page.reload();
    const map = page.getByRole("region",{name:"Knowledge map"});
    const detail = map.getByRole("region",{name:"Selected context"});
    const select = (name:RegExp) => map.getByRole("button",{name}).first().click({timeout:5000});
    await expect(map).toBeVisible();
    // Her messages are steps of the walkthrough. The picture has only what is linked to her.
    await expect(map.locator(".km-plane")).not.toContainText(/message/i);
    await select(/Walk through/);
    await select(/Next step/);
    await expect(detail).toContainText("one section at a time");
    await expect(detail).toContainText("demo-mail");
    const received = new Date(JSON.parse(recent("cedar-review.json")).records[1].source_ts);
    await expect.soft(detail).toContainText(received.toTimeString().slice(0,5), {timeout:1200});
    await expect.soft(detail).not.toContainText(" UTC", {timeout:1200});
    await expect.soft(map.getByRole("button",{name:/^Statement.*Replied/}).first()).not.toContainText("Observation");
    await select(/Statement.*Replied/);
    await expect.soft(detail).not.toContainText("What the model believes");
    await expect(detail).toContainText("When the draft was ready");
    await expect(detail).toContainText("Your statement");
    const quiet = map.getByRole("switch", { name: "Show quiet ones" });
    await expect(map).toContainText("2 quiet hidden");
    await expect(map.locator(".relation-list")).toContainText("Maya → Cedar");
    await expect(map.locator(".relation-list")).not.toContainText("Cedar Mill");
    await quiet.check();
    await select(/Reviews.*Cedar/);
    await expect(detail).toContainText("medium");
    await expect(detail.getByRole("region", {name:"About Cedar"})).toContainText("2 records");
    await expect(detail).toContainText(/assumption/i);
    await select(/Decision.*section two/);
    await expect(detail).toContainText(/reply within two days/i, {timeout:120000});
    await expect(detail.getByRole("link",{name:"Compare choices"})).toBeVisible();
    await expect(detail).toContainText(/runs · done/, {timeout:120000});
    // #169. A hidden relation still belongs to the world that produced this run.
    const comparison = await detail.getByRole("link", { name: "Compare choices" }).getAttribute("href");
    const snapshot = () => page.evaluate(async (id) => {
      const get = async (path: string) => (await fetch("/view/" + path)).json();
      const graph = (await get("world")).panels.graph.data;
      const { shown } = await get("compare/" + id);
      const { forecasts, tiles } = (await get("ledger")).panels;
      return { graph, shown, forecasts, tiles };
    }, comparison!.split("/").pop());
    const full = await snapshot();
    expect(full.graph.links).toContainEqual(expect.objectContaining({ from: "maya", to: "cedar" }));
    expect(full.shown.choices.length).toBeGreaterThan(1);
    expect(full.forecasts.data.rows.length).toBeGreaterThan(0);
    await quiet.uncheck();
    await expect(map.locator(".relation-list")).toContainText("Maya → Cedar");
    await expect(map.locator(".relation-list")).not.toContainText("Cedar Mill");
    await expect(detail).toContainText(/runs · done/);
    expect(await snapshot()).toEqual(full);
    await quiet.check();
    await expect(map.locator(".relation-list")).toContainText("Maya → Cedar");
    expect(await snapshot()).toEqual(full);
    await page.unrouteAll({ behavior: "ignoreErrors" });
    // The desktop demo should expose both actions without scrolling inside a panel.
    const clipped = await detail.evaluate(el => {
      const edge = el.getBoundingClientRect().bottom;
      return [...el.querySelectorAll("a")].filter(a=>a.getBoundingClientRect().bottom > edge).map(a=>a.innerText);
    });
    expect(clipped).toEqual([]);
    await expect(map).toContainText("Select a node to show details");
    for (const line of await detail.locator(".km-outcome").all()) {
      await expect(line.locator("small")).toHaveCount(1);
      await expect(line.getByText(/starting estimate/i)).toBeVisible();
      await expect(line.getByText(/80% interval/)).toBeVisible();
      await expect(line).toContainText(/assumed/i);
    }
    const before = seen.asked.filter(u=>u.startsWith("/view/compare/")).length;
    await finishJobs(page);
    await page.waitForTimeout(2400);
    expect(seen.asked.filter(u=>u.startsWith("/view/compare/"))).toHaveLength(before);
    if (process.env.AGENT_SHOTS) {
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["dark", "light"] as const) {
        await shotTheme(page, theme);
        await map.screenshot({ path: join(ROOT, "web/shots/live/knowledge-map-" + theme + ".png") });
      }
    }
    await select(/Outcome.*Simulated results/);
    await expect(detail).toContainText("80% interval", {timeout:120000});
    await expect(detail.getByRole("link",{name:"Open a run"})).toBeVisible();
    await detail.getByRole("link",{name:"Compare choices"}).click();
    await expect(page.locator(".cmp")).toContainText(/within two days/i,{timeout:120000});
    await page.getByRole("link",{name:"Open map"}).click();
    await expect(detail).toContainText("Maya");
    await select(/Walk through/);
    await expect(detail).toContainText("Could you review");
    await select(/Next step/);
    await expect(detail).toContainText("one section at a time");
    await map.getByRole("searchbox").fill("Packing");
    await select(/Show Packing time/);
    await expect(detail).toContainText("Minutes per crate");
    await page.reload();
    await expect(detail).toContainText("Packing time");
    await page.setViewportSize({width:360,height:810});
    await select(/Adds delay.*Cedar Mill/);
    await expect(detail).toContainText("strong");
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    expect(seen.failed).toEqual([]);
  });
});

test("a profile labels suggestions separately from evidence and explains the model without starting a simulation", async ({ page, seen }) => {
  await withLauncher(page, "map", async () => {
    const writes: string[] = [];
    page.on("request", r => { if (r.method() === "POST") writes.push(new URL(r.url()).pathname); });
    const map = page.getByRole("region", { name: "Knowledge map" });
    await map.getByRole("link", { name: /Open Maya/ }).click({timeout:5000});
    const insights = page.getByRole("region", { name: "At a glance" });
    await expect(insights).toContainText("one section at a time");
    await expect(insights).toContainText("demo-mail");
    for (const label of ["What we know","What we assume","Why this method","What to check","Next step"]) {
      await expect(insights.getByText(label,{exact:true})).toBeVisible();
    }
    await expect(insights.getByText(/^50% is the starting chance of a reply/i)).toBeVisible();
    await expect(insights.getByText("Suggestions only · No simulation",{exact:true})).toBeVisible();
    await insights.getByLabel("My goal").selectOption("check");
    await expect(insights).toContainText("counterexample");
    await insights.getByText("How this is modeled").click();
    await expect(insights).toContainText("people/reply_assumed");
    await expect(insights).toContainText("50%");
    await expect(insights).toContainText("Time to reply 0.25–24 hours");
    await expect(insights).toContainText("Voice");
    expect(writes).toEqual([]);
    await page.getByRole("link", { name: "Open map" }).click();
    await map.getByRole("searchbox").fill("Packing");
    await map.getByRole("button", { name: /Show Packing time/ }).click();
    await map.getByRole("link", { name: /Open Packing time/ }).click();
    await expect(insights).toContainText("Minutes per crate");
    await expect(insights).toContainText(/measurement/i);
    await page.setViewportSize({ width: 360, height: 800 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    expect(seen.failed).toEqual([]);
  });
});

test("guide review groups visible passages by chapter and section across revisions", async ({ page, seen }) => {
  await withLauncher(page, "personal", async (folder) => {
    const path = join(folder, "Shift handbook.html");
    const html = readFileSync(join(ROOT, "crates/intake/tests/fixtures/shift-guide.html"), "utf8");
    const draft = (text: string) => {
      writeFileSync(path, text);
      execFileSync(BINARY, ["--data", folder, "methods", "draft", path]);
    };
    draft(html);
    await page.goto(new URL("/world?methods=1", page.url()).href);
    const methods = panel(page, "world", "methods");
    const list = methods.getByRole("group", { name: "Ideas by source" });
    // A long guide shows its chapters, and the points of the one that holds the open point.
    await expect(list.getByRole("heading", { level: 4 })).toHaveText(["Intake & triage", "Handoff", "Closeout"]);
    await expect(list.locator(".method-chapter > details > summary small")).toHaveText(["9 drafts", "9 drafts", "9 drafts"]);
    await expect(list.getByRole("button")).toHaveCount(9);
    for (const chapter of ["Handoff", "Closeout"]) await list.getByRole("heading", { name: chapter, exact: true }).click();
    await expect(list.getByRole("button")).toHaveCount(27);
    await expect(list.getByText("Practice", { exact: true })).toHaveCount(3);
    await expect(list).not.toContainText("How do you answer?");
    await methods.getByText("Source passage").click();
    await expect(methods.locator("q")).toHaveText("Claim: A clear owner saves time.");
    if (process.env.GUIDE_SHOTS) {
      for (const colorScheme of ["light", "dark"] as const) {
        await shotTheme(page, colorScheme);
        await methods.screenshot({ path: join(ROOT, "target", "guide-" + colorScheme + ".png") });
      }
    }
    await methods.getByRole("button", { name: "Accept", exact: true }).click();
    await expect(methods.locator(".method")).toContainText("Assumed belief");
    draft(html.replace("Offer a copy of the receipt.", "Offer a printed copy."));
    await page.reload();
    await expect(list.getByRole("button")).toHaveCount(9);
    await expect(list.getByText("Assumed belief", { exact: false })).toHaveCount(1);
    await list.getByRole("heading", { name: "Closeout", exact: true }).click();
    await expect(list.getByRole("button")).toHaveCount(18);
    await list.getByRole("button", { name: /Offer a printed copy/ }).click();
    await expect(methods.locator(".method")).toContainText("Closeout");
    await expect(methods.locator(".method")).toContainText("How to do it");
    await expect(methods.getByRole("button", { name: "Accept", exact: true })).toBeVisible();
    await page.setViewportSize({ width: 375, height: 800 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
    // With a second guide the page opens on the list of them, and on no point.
    const other = join(folder, "Asking well.txt");
    writeFileSync(other, "Claim: People answer the last question.\n");
    execFileSync(BINARY, ["--data", folder, "methods", "draft", other]);
    await page.reload();
    await expect(list.getByRole("heading")).toHaveText(["Shift handbook", "Asking well"]);
    await expect(methods.locator(".method")).toHaveCount(0);
    // Alone the list is as tall as it needs. Beside a point it is not, and keeps your choice in sight.
    for (const name of ["Asking well", "Shift handbook"]) await list.getByRole("heading", { name }).click();
    for (const chapter of await list.locator(".method-chapter summary").all()) await chapter.click();
    const scrolls = () => list.evaluate((el) => { const at = el.scrollTop; el.scrollTop = 1e4; const to = el.scrollTop; el.scrollTop = at; return to; });
    expect(await scrolls()).toBe(0);
    const last = list.getByRole("button", { name: /the last question/ });
    await last.click();
    await expect(methods.locator(".method")).toContainText("People answer the last question.");
    await expect(last).toBeInViewport({ ratio: 1 });
    expect(await scrolls()).toBeGreaterThan(0);
    expect(seen.failed).toEqual([]);
  });
});

test("an agent can propose cited guidance and the reader can change its use without changing the passage", async ({ page, seen }) => {
  await withLauncher(page, "personal", async (folder) => {
    const path = join(folder, "Planning.txt");
    writeFileSync(path, "Discuss deadlines. Ask which date works. Record the answer.");
    const draft = (passage: string) => execFileSync(BINARY, ["--data", folder, "methods", "draft", path, "--stdin"], {
      input: JSON.stringify([{passage, kind:"claim", text:"Check the deadline."}]), stdio:["pipe", "pipe", "pipe"]
    });
    expect(() => draft("Invented quote.")).toThrow(/passage/);
    draft("Ask which date works.");
    await page.goto(new URL("/world?methods=1", page.url()).href);
    const methods = panel(page,"world","methods");
    await expect(methods).toBeVisible();
    await expect(methods).toContainText("Check the deadline.");
    await methods.getByText("Edit mapping").click();
    await methods.getByLabel("Map as").selectOption("move");
    await methods.getByLabel("Working wording").fill("Check which date works first.");
    await methods.getByLabel("Pack template").selectOption("people/person_ask_them");
    await methods.getByRole("button", {name:"Accept",exact:true}).click();
    await expect(methods).toContainText("Choice · Ask them · People",{timeout:1800});
    await page.reload();
    await expect(methods).toContainText("Check which date works first.");
    await methods.getByText("Source passage").click();
    await expect(methods).toContainText("Ask which date works.");
    expect(seen.failed).toEqual([]);
  });
});

test("changing a decision goal reruns the same choices and shows the selected outcome on reload", async ({ page, seen }) => {
  await withLauncher(page, "map", async () => {
    const map = page.getByRole("region", { name: "Knowledge map" });
    await map.getByRole("button", {name:/Decision.*section two/}).click();
    await map.getByRole("link", {name:"Compare choices"}).click();
    await expect(page.locator(".cmp")).toContainText("Yes · your starting estimate", {timeout:120000});
    // #267: the assumed 50% less the replies after two days, the same for any seed.
    await expect(page.locator(".cmp")).toContainText("49%");
    await expect(page.locator(".cmp")).toContainText("50% reply chance · 2.1% of replies come too late");
    await page.getByText("Change goal", {exact:true}).click({timeout:120000});
    await page.getByLabel("Desired outcome").selectOption("people/replies_within-v1/no");
    await expect(page.locator(".cmp")).toContainText("Yes · your starting estimate");
    await page.getByRole("button", {name:"Run with this goal"}).click();
    await expect(page.locator(".cmp")).toContainText("No · your starting estimate", {timeout:120000});
    await page.reload();
    await expect(page.locator(".cmp")).toContainText("No · your starting estimate");
    await expect(page.getByRole("button",{name:"I’m taking this"})).toBeVisible();
    expect(seen.failed).toEqual([]);
  });
});

test("fresh measurements prompt review and correcting an assumption leaves a durable before and after", async ({ page, seen }) => {
  await withLauncher(page, "map", async () => {
    const notices = page.getByRole("region", { name: "What changed" });
    const ingest = async (line: string) => {
      await page.getByRole("link", { name: "Sources", exact:true }).click();
      await page.locator('[data-panel="sources.inbox"]').waitFor();
      await page.evaluate(text => {
        const clipboardData = new DataTransfer();
        clipboardData.setData("text/plain", text);
        document.body.dispatchEvent(new ClipboardEvent("paste", {clipboardData, bubbles:true}));
      }, line);
      await page.getByLabel(/Place pasted text as/).last().selectOption("record");
      await expect(page.locator("main")).toContainText("Saved as a document");
      await nav(page).filter({hasText:"Today"}).click();
    };
    await ingest("Packing time: 25 minutes per crate\nPacking time: 777 minutes per pallet\nCedar Mill: delivery moved to Friday.");
    await expect(notices).toContainText("20 → 25");
    await expect(notices).not.toContainText("777");
    await expect(notices).toContainText("Cedar Mill");
    await notices.getByRole("link",{name:"Packing time",exact:true}).click();
    await expect(page.getByRole("region",{name:"At a glance"})).toContainText("best 20");
    await page.getByText("Review estimate", {exact:true}).click();
    await expect(page.getByLabel("Best estimate")).toHaveValue("25");
    await page.getByLabel("Best estimate").fill("24");
    await page.getByRole("button",{name:"Save estimate"}).click();
    await expect(page.getByRole("region",{name:"At a glance"})).toContainText("best 24");
    await page.reload();
    await expect(page.locator('[data-panel="entity.changes"]')).toContainText("20 → 24");
    await nav(page).filter({hasText:"Today"}).click();
    await expect(notices).toContainText("20 → 24");
    const more=notices.getByText(/more update/);
    if (await more.isVisible()) await more.click();
    await notices.getByRole("button",{name:"Mark reviewed"}).click();
    await expect(notices).toHaveCount(0);
    await page.reload();
    await expect(notices).toHaveCount(0);
    await ingest("Packing time: 39 minutes per crate");
    await expect(notices).toContainText("24 → 39");
    await expect(notices).toContainText("Outside the range");
    expect(seen.failed).toEqual([]);
  });
});

test("a supplier relationship can be corrected without changing past runs", async ({ page, seen }) => {
  await withLauncher(page,"map",async()=>{
    const map=page.getByRole("region",{name:"Knowledge map"});
    await map.getByRole("searchbox").fill("Cedar Mill");
    await map.getByRole("button",{name:/Show Cedar Mill/}).click();
    await map.getByRole("link",{name:/Open Cedar Mill/}).click();
    await page.getByText("Review connections",{exact:true}).click({timeout:3000});
    await page.getByLabel("Strength").selectOption("weak");
    await page.getByRole("button",{name:"Save connection"}).click();
    await expect(page.getByRole("region",{name:"Relationship overview"})).toContainText("up weak");
    await page.reload();
    await expect(page.locator('[data-panel="entity.changes"]')).toContainText("up strong → up weak");
    await page.getByRole("link",{name:"Open map"}).click();
    await map.getByRole("button",{name:/^Show Adds delay.*Packing time/}).click();
    await expect(map.getByRole("region",{name:"Selected context"})).toContainText("weak");
    expect(seen.failed).toEqual([]);
  });
});

test("the demo opens on its decision, not on its own set-up, and a later edit still shows", async ({ page, seen }) => {
  await withLauncher(page, "demo", async () => {
    const me = page.getByRole("region", { name: "For you" });
    const changes = page.getByRole("region", { name: "What changed" });
    // It is about the decision on the card above, which asks the question already.
    await expect(me.locator(".my-advice")).toContainText("Answer Maya before following up: ");
    await expect(me).not.toContainText("Should I ask Maya to review section two today?");
    await expect(changes).toHaveCount(0);
    await nav(page).filter({ hasText: "World" }).click();
    const map = page.getByRole("region", { name: "Knowledge map" });
    await map.getByRole("searchbox").fill("Cedar Mill");
    await map.getByRole("button", { name: /Show Cedar Mill/ }).click();
    await map.getByRole("link", { name: /Open Cedar Mill/ }).click();
    await page.getByText("Review connections", { exact: true }).click({ timeout: 3000 });
    await page.getByLabel("Strength").selectOption("weak");
    await page.getByRole("button", { name: "Save connection" }).click();
    await expect(page.getByRole("region", { name: "Relationship overview" })).toContainText("up weak");
    await nav(page).filter({ hasText: "Today" }).click();
    await expect(changes).toContainText("Model updated");
    await expect(changes).toContainText("Cedar Mill");
    await expect(changes).toContainText("up strong → up weak");
    await expect(changes).not.toContainText("Maya");
    expect(seen.failed).toEqual([]);
  });
});

test("updates demo turns a supplier email into a reviewable measurement and back into history", async ({ page, seen }) => {
  await withLauncher(page, "updates", async () => {
    const changes = page.getByRole("region", { name: "What changed" });
    await expect(changes).toContainText("20 → 25");
    // The supplier's evidence is listed, the launcher's own set-up is not (#262).
    await expect(changes).not.toContainText("Model updated");
    await changes.getByRole("link", { name: "Packing time" }).click();
    await expect(page.getByRole("region", { name: "At a glance" })).toContainText("25 minutes per crate");
    await expect(page.getByRole("region", {name:"At a glance"})).toContainText("demo-operations");
    await page.getByText("Review estimate", { exact: true }).click();
    await expect(page.getByLabel("Best estimate")).toHaveValue("25");
    await page.getByLabel("Best estimate").fill("24");
    await page.getByRole("button", { name: "Save estimate" }).click();
    const history = panel(page,"entity","changes");
    await expect(history).toContainText("20 → 24");
    await expect.soft(history).not.toContainText(/8–32 → 8–32|80% → 80%/);
    await page.reload();
    const glance = page.getByRole("region",{name:"At a glance"});
    await expect(glance).toContainText("best 24");
    await expect.soft(glance).toContainText("25 minutes per crate",{timeout:1800});
    await expect.soft(glance).toContainText("demo-operations",{timeout:1800});
    await expect.soft(glance).not.toContainText("needs your review");
    await page.getByText("Review estimate", { exact: true }).click();
    await expect(page.getByLabel("Best estimate")).toHaveValue("24");
    await page.getByRole("link", { name:"Today",exact:true }).click();
    await expect(changes).toContainText("20 → 24");
    await expect(changes).not.toContainText("New measurement");
    expect(seen.failed).toEqual([]);
  });
});

test("field demo opens a four-choice simulation for a new kind and checks the original estimate", async ({ page, seen }) => {
  await withLauncher(page, "field", async folder => {
    // Both comparisons can run thousands of samples in a debug server under load.
    test.setTimeout(420_000);
    const waitForComparison = async () => {
      await expect(page.locator("[data-job=done]")).toBeVisible({timeout:180_000});
      await expect(page.getByRole("button", {name:"I’m taking this"})).toBeEnabled();
    };
    await expect(page.locator("main")).toContainText("Cedar Ridge");
    await expect(page.locator("article .choice").first()).not.toContainText("Suggested for");
    await page.getByRole("article").getByRole("link", { name:"Compare choices" }).click();
    await expect(page.locator(".cmp")).toContainText(/relay window/i, { timeout:120_000 });
    await expect(page.getByRole("radio")).toHaveCount(4);
    await waitForComparison();
    await expect(page.locator(".cmp")).toContainText("80% interval");
    await expect(page.locator(".comparison-summary")).toContainText(/no past results|scored forecasts|no scored history/i);
    await expect(page.locator(".cmp .cell b")).toHaveText(["37.5%", "46.3%", "0%", "71.3%"], {timeout:1500});
    const firstComparison = page.url();
    const explanation = page.getByRole("region",{name:"Behind this comparison"});
    await expect(explanation).toContainText("4 hours");
    await expect.soft(explanation).toContainText("Hours per upload · 4 hours",{timeout:1200});
    await expect.soft(page.locator(".explain-comparison")).toContainText("Would a higher estimate for “Hours per upload” change your choice?", {timeout:1600});
    await expect.soft(panel(page,"compare","ranking")).toContainText("At 2 hours instead of 4 hours, “Ask for a signal check and start in one hour” would lead.", {timeout:1600});
    await expect.soft(panel(page,"compare","split")).not.toContainText("Cedar-ridge", {timeout:1200});
    await page.getByRole("link",{name:"Open map"}).click();
    await page.getByRole("link",{name:/Open Cedar Ridge/}).click();
    const info = page.getByRole("region",{name:"At a glance"});
    await expect(info).toContainText("best 4");
    await expect(info.getByText("What we assume",{exact:true})).toBeVisible();
    await page.getByRole("link",{name:"Sources",exact:true}).click();
    await page.locator('[data-panel="sources.inbox"]').waitFor();
    const log = readFileSync(join(ROOT,"integrations/examples/fieldsite-observation.txt"),"utf8");
    await page.evaluate(text=>{
      const clipboardData = new DataTransfer();
      clipboardData.setData("text/plain", text);
      document.body.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles:true }));
    },log);
    await page.getByLabel(/Place pasted text as/).selectOption("record");
    await expect(page.locator("main")).toContainText("Saved as a document");
    await expect(page.locator("main")).not.toContainText(/sha256:/i);
    await nav(page).filter({hasText:"Today"}).click();
    await page.getByRole("region",{name:"What changed"}).getByRole("link",{name:"Cedar Ridge"}).click();
    await expect(info.getByText(/7 hours per upload/).first()).toBeVisible();
    await expect(info).toContainText("best 4");
    await page.getByText("Review estimate",{exact:true}).click();
    await expect(page.getByLabel("Best estimate")).toHaveValue("7");
    await page.getByRole("button",{name:"Save estimate"}).click();
    await expect(info).toContainText("best 7");
    await expect(panel(page,"entity","changes")).toContainText("4 → 7");
    const {stdout}=await run(BINARY,["--data",folder,"recommend","Cedar Ridge · Will the upload arrive with seven hours per transfer?","--about","cedar-ridge","--wait","0","--json"]);
    await page.goto(new URL("/s/"+JSON.parse(stdout).described,page.url()).href);
    await waitForComparison();
    await expect(page.locator(".cmp")).toContainText("80% interval");
    await expect(page.locator("main")).toContainText("seven hours per transfer");
    await expect(explanation).toContainText("7 hours");
    await expect(page.locator(".cmp .cell b").last()).toHaveText("35%");
    await expect(page.getByRole("status").filter({ hasText: "paired runs" })).toContainText("120 paired runs");
    await page.goto(firstComparison);
    await expect(explanation).toContainText("4 hours");
    await expect(explanation).not.toContainText("7 hours");
    expect(seen.failed).toEqual([]);
  });
});

test("agent snapshots stay in scope and a new message appears on Today without a reload", async ({ page, seen }) => {
  await withLauncher(page, "demo", async folder => {
    // A different, transcript-scoped Maya must not shadow the email handle.
    const api = async (path:string, data:unknown) => {
      const r=await page.request.post(new URL(path,page.url()).href,{data});
      expect(r.ok()).toBeTruthy();
      return r.json();
    };
    await api("/mcp/document",{text:"Maya: No notes yet.\nAlex: Is the form ready?\nMaya: Tomorrow."});
    const list=await api("/intake",{action:"list"});
    const duplicate=list.find((d:{input:{name:string}})=>d.input.name==="Maya");
    expect(duplicate).toBeTruthy();
    await api("/intake",{action:"confirm",id:duplicate.id});
    // The sample setup is not a change (#262), so nothing is listed before the incoming thread.
    await page.reload();
    await expect(page.getByRole("region", { name: "For you" })).toContainText("Maya");
    await expect(page.getByRole("region", { name: "What changed" })).toHaveCount(0);
    const dir = mkdtempSync(join(tmpdir(), "rehearsal-approved-"));
    const snapshot = join(dir, "conversation.json");
    const cli = ["--data", folder, "watch"];
    writeFileSync(snapshot,recent("cedar-review.json"));
    const watcher = spawn(BINARY, [...cli,snapshot,"--source","demo-mail","--account","sam@example.com","--every","1"], {stdio:"ignore"});
    const link = (name:string) => page.getByRole("link",{name,exact:true}).first().click();
    try {
      await link("Sources");
      const status = page.getByRole("region",{name:"Agent updates"});
      await expect(status).toContainText("1 snapshot", {timeout:9000});
      await page.getByText("Use a connector in Claude Code or Codex").click();
      await page.getByLabel("Import frequency").selectOption("monitor");
      await checkAgentLinks(page,/schedule.*approval/i);
      await link("Today");
      const item = page.locator("#my-actions li").first();
      const ask = "Please send the river survey one section at a time.";
      await expect(item).toContainText("Maya · " + ask, {timeout:18000});
      await expect(item.getByText(ask)).toHaveCount(1);
      await expect(item).not.toContainText("maya@example.org");
      const draft = page.getByLabel("Draft for someone else");
      await expect(draft).toHaveValue(/\nCedar\n- Next: answer Maya/);
      const fresh = JSON.parse(recent("cedar-rescheduled.json"));
      fresh.records[2].source_ts = new Date().toISOString().slice(0,19)+"Z";
      writeFileSync(snapshot+".new",JSON.stringify(fresh));
      renameSync(snapshot+".new",snapshot);
      const changed = page.getByRole("region",{name:"What changed"});
      await expect(changed).toContainText("New message",{timeout:18000});
      await expect.soft(changed).not.toContainText("Cedar Mill",{timeout:900});
      await expect(draft).toHaveValue(/\nCedar\n- Next: answer Maya/);
      await expect.soft(page.locator("main")).not.toContainText(/1 open action items|two days ago and you|Record people-[a-f0-9]{20}/,{timeout:900});
      await changed.getByRole("link",{name:"Maya",exact:true}).first().click();
      await expect(page.getByRole("region",{name:"Relationship overview"})).toContainText("Thursday noon", {timeout:18000});
      await expect.soft(page.getByRole("region",{name:"Relationship overview"})).not.toContainText(" UTC",{timeout:900});
      await link("Sources");
      await expect(status).toContainText("2 snapshots");
      await status.getByRole("button",{name:"Stop watching"}).click();
      await expect(status).toHaveCount(0,{timeout:12000});
      await expect.poll(()=>watcher.exitCode).toBe(0);
      expect(seen.failed).toEqual([]);
    } finally {
      await run(BINARY,[...cli,"stop"]);
      removeFolder(dir);
    }
  });
});

test("For you separates my sent activity from incoming evidence and remembers my priority", async ({page,seen})=>{
  await withLauncher(page,"demo",async ()=>{
    const me = page.getByRole("region",{name:"For you"});
    const focus = me.getByLabel("My priority");
    // What it rests on is one press away, and closed until then.
    const basis = me.getByText("What shaped this suggestion?");
    await expect(me).toBeVisible();
    await expect(focus).toBeHidden();
    await basis.click();
    const prior = Number((await me.locator("[data-sent]").getAttribute("data-sent")));
    await expect(me).toContainText(prior+" sent");
    await expect(me).toContainText("0 choices");
    // The first suggestion is the demo's decision, not the launcher's own set-up (#262).
    await expect(me).toContainText("Answer Maya before following up: ");
    await expect(me).not.toContainText("changed assumption");
    await expect.soft(me.locator(".my-advice")).toContainText(/automatic.*follow-up/i, {timeout:1300});
    await focus.selectOption("review");
    await expect(me).toContainText("No choices recorded");
    await page.reload();
    await expect(focus).toHaveValue("review");
    const snapshot = JSON.parse(recent("cedar-rescheduled.json"));
    const sent = {...snapshot.records[0],native_id:"own-follow-up",source_ts:new Date(Date.now()-60000).toISOString().slice(0,19)+"Z",body_text:"Would the map by itself be enough?"};
    const add = async (record:typeof sent)=>{
      const result = await page.request.post(new URL("/ingest",page.url()).href, {data:{...snapshot,records:[record]}});
      expect(result.ok()).toBeTruthy();
    };
    await add(snapshot.records[2]);
    await page.reload();
    await expect(me.locator("[data-sent]")).toHaveAttribute("data-sent",String(prior));
    await add(sent);
    await page.reload();
    await expect(me.locator("[data-sent]")).toHaveAttribute("data-sent",String(prior+1));
    await basis.click();
    await focus.selectOption("follow_up");
    await expect(me).toContainText(/Maya/);
    await me.getByRole("link",{name:"Open card"}).click();
    await expect(page.getByRole("region",{name:"At a glance"})).toContainText("Thursday noon");
    await nav(page).filter({hasText:"Today"}).click();
    await expect(focus).toHaveValue("follow_up");
    await basis.click();
    await me.getByRole("link",{name:"My connections"}).click({timeout:3000});
    const context = page.getByRole("region",{name:"Selected context"});
    await expect(context).toContainText("Your conversations");
    await page.getByRole("button",{name:"Messages · Maya"}).click();
    await expect(context).toContainText("2 sent · 2 received");
    await expect(context.getByRole("region", { name: "About Maya" })).toBeVisible();
    if (process.env.AGENT_SHOTS) {
      for (const theme of ["dark","light"] as const) {
        await shotTheme(page, theme);
        await page.locator(".km-workspace").screenshot({path:join(ROOT,"web/shots/live/tour-my-map-"+theme+".png")});
      }
    }
    await expect(context.getByRole("link",{name:/Open Maya/})).toBeVisible();
    await page.setViewportSize({width:360,height:820});
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    expect(seen.failed).toEqual([]);
  });
});

test("map search selects a suggestion on pointer click", async ({page,browserName}) => {
  console.log("Search engine",browserName);
  await withLauncher(page,"map",async()=>{
    const search=page.getByRole("searchbox",{name:"Find a name"});
    await search.fill("Packing");
    await page.locator(".km-results button").filter({hasText:"Packing time"}).click({timeout:4000});
    await expect(page.getByRole("region",{name:"Selected context"})).toContainText("Minutes per crate");
  });
});

test("map hops keep World mounted and keyboard focus follows the target", async ({page})=>{
  await withLauncher(page,"map",async()=>{
    const settings=page.getByRole("button",{name:/Model settings/});
    await settings.click();
    await page.locator(".km").evaluate(el=>el.setAttribute("data-mounted","yes"));
    const search=page.getByRole("searchbox",{name:"Find a name"});
    await search.fill("Packing");
    await search.press("Enter");
    await expect(page.getByRole("region",{name:"Selected context"})).toContainText("Minutes per crate");
    await expect(page.locator(".km")).toHaveAttribute("data-mounted","yes");
    await expect(settings).toHaveAttribute("aria-expanded","true");
    await expect(page.locator(".km-pin[aria-pressed=true]")).toBeFocused();
  });
});
test("an unknown map id never opens a different card", async ({page,up})=>{
  await enter(page,up);
  await page.goto(new URL("/world?focus=missing-card",page.url()).href);
  await expect(page.locator("main")).toContainText("This card is unavailable");
  await expect(page.locator(".km-open")).toHaveCount(0);
});
test("Sources stops polling an idle file watcher", async ({page,up,seen})=>{
  await hearJobs(page);
  await enter(page,up);
  await page.getByRole("link",{name:"Sources",exact:true}).click();
  await expect.poll(()=>seen.asked.filter(x=>x==="/agent-watch").length).toBeGreaterThan(0);
  await page.waitForTimeout(500);
  const n=seen.asked.filter(x=>x==="/agent-watch").length;
  await finishJobs(page);
  await page.waitForTimeout(2400);
  expect(seen.asked.filter(x=>x==="/agent-watch")).toHaveLength(n);
});
test("only the tab carries the pixel stamp",async({page,up})=>{
  await enter(page,up);
  const icon=page.locator('head link[rel=icon]');
  await expect(icon).toHaveAttribute("href",/\.svg$/);
  const res=await page.request.get(new URL((await icon.getAttribute("href"))!,page.url()).href);
  expect(res.headers()["content-type"]).toContain("image/svg+xml");
  expect(await res.text()).toContain("crispEdges");
  await expect(page.locator('body img[src*="stamp"]')).toHaveCount(0);
});

// #271: the demo's one decision opens Today, held back or not, with Compare choices on the
// first screen of a laptop and of a phone. Everything else follows it or folds away.
test("the demo's decision is the first block on Today, with Compare choices on the first screen", async ({ page }) => {
  await withLauncher(page, "demo", async () => {
    const blocks = (column: string) =>
      page.locator(column).evaluate((el) =>
        [...el.children].map((c) => c.getAttribute("data-panel") ?? c.getAttribute("aria-label")),
      );
    // The simulation runs in the background, and takes minutes on a busy machine.
    test.setTimeout(420_000);
    await expect(page.locator("main")).toContainText("Recommendation held back", { timeout: 240_000 });
    const card = panel(page, "today", "situations").getByRole("article");
    await expect(card).toHaveCount(1);
    await expect(card).toContainText("Recommendation held back");
    await expect(panel(page, "today", "note")).toBeVisible();
    const left = await blocks(".cols > .stack:first-child");
    expect(left[0]).toBe("today.situations");
    const after = ["For you", "today.doing", "What changed", "today.more", "today.actions"];
    expect(left.slice(1)).toEqual(after.filter((b) => left.includes(b)));
    expect(await blocks(".cols > aside")).toEqual(["today.checkins", "today.note", "today.model"]);
    const compare = await card.getByRole("link", { name: "Compare choices" }).getAttribute("href");
    for (const [width, height] of [[1440, 900], [390, 844]]) {
      await page.setViewportSize({ width, height });
      await page.reload();
      await expect(panel(page, "today", "actions")).toBeVisible();
      await expect(card.getByRole("link", { name: "Compare choices" }), `${width} by ${height}`).toBeInViewport({ ratio: 1 });
    }
    // The held-back row keeps its count, and names the decision with a link to it.
    const more = panel(page, "today", "more");
    await more.getByText("Held back", { exact: true }).click();
    await expect(more.getByRole("link", { name: await card.getByRole("heading").innerText() })).toHaveAttribute("href", compare!);
    // Model health, triggers and corrections are one part, closed until asked.
    const model = panel(page, "today", "model");
    await expect(model).not.toHaveAttribute("open");
    await expect(model.getByText("Triggers", { exact: true })).toBeHidden();
    await model.getByText("How the model is doing").click();
    for (const part of [/^Model health/, /^Triggers$/, /^Corrected this week$/]) {
      await expect(model.getByRole("heading", { name: part })).toBeVisible();
    }
  });
});

test("demo explains an exact model tie inline", async({page})=>{
  await withLauncher(page,"demo",async()=>{
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    await expect(page.locator(".cmp")).toContainText(/reply within two days/i,{timeout:120000});
    await expect(page.getByText(/same reply model/)).toBeVisible();
    await expect(page.locator("[data-job=done]")).toBeVisible({timeout:120000});
    const status=page.getByRole("status").filter({hasText:"paired runs"});
    await expect(status).toContainText("Same score in all 40 paired runs");
    await expect(page.locator(".cmp .cell b")).toHaveText(["49%", "49%", "0%"], {timeout:1500});
    await expect.soft(status).toContainText("total", {timeout:1000});
    await expect.soft(page.locator("[data-settings] a").first()).toBeHidden({timeout:1000});
    await page.getByText("How to read these numbers").click();
    await expect(page.locator(".comparison-guide[open]")).toContainText("99%");
  });
});

// Issue 256: Maya reviews Cedar, a link the demo confirms and no behaviour of a reply reads.
test("Compare lists who else the decision touches in a closed part", async({page, seen})=>{
  await withLauncher(page,"demo",async()=>{
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    const behind=page.getByRole("region",{name:"Behind this comparison"});
    const part=behind.locator("details").filter({hasText:"Who else this touches"});
    await expect(part).toBeVisible({timeout:120000});
    await expect(part).not.toHaveAttribute("open");
    expect(seen.asked.filter(p=>p.endsWith("/touches"))).toEqual([]);
    await part.getByText("Who else this touches").click();
    await expect(part.getByRole("listitem")).toHaveText(["Maya → Cedar · Reviews · up medium · not modelled"]);
    await expect(part).toContainText("changes no share, range or ranking");
    expect(seen.failed).toEqual([]);
  });
});

test("recorded choice stays marked when the user explores other rows",async({page})=>{
  await withLauncher(page,"demo",async()=>{
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    const url=page.url();
    const choices=page.getByRole("radio");
    await choices.nth(1).check();
    await page.getByRole("button",{name:"I’m taking this"}).click({timeout:120000});
    await page.locator('[data-panel="compare.take"]').getByRole("link", { name: "Open Ledger" }).click();
    await expect(page).toHaveURL(/ledger/);
    await page.goto(url);
    await expect(choices.nth(1)).toBeChecked();
    await choices.first().check();
    await expect(choices.nth(1)).toHaveAccessibleName(/Your choice/i);
    await expect(page.locator(".choice-picker").getByText("Your choice",{exact:true})).toBeVisible();
    await nav(page).filter({hasText:"Today"}).click();
    const personal=page.getByRole("region",{name:"For you"});
    await personal.getByText("What shaped this suggestion?").click();
    await personal.getByLabel("My priority").selectOption("review");
    await expect(personal.getByText(/ask them what they think/i).first()).toBeVisible();
  });
});

test("a completed comparison labels runs that reached precision", async({page})=>{
  await withLauncher(page,"demo",async()=>{
    await page.route(/\/view\/compare\/[^/]+$/, async route=>{
      const response = await route.fetch();
      const data = await response.json();
      if (data.progress) {
        data.progress.state="done";
        if (data.shown) delete data.shown.order;
        data.progress.runs={done:960,asked:960,failed:0,stopped_early:true};
      }
      await route.fulfill({response,json:data});
    });
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    await expect(page.getByRole("status").filter({hasText:"960"})).toContainText("precision target reached");
    await expect(page.locator("main")).not.toContainText("stopped early");
  });
});

// A change the server announces, such as a scheduler tick's jobs, reads Compare again.
// The parts the reader opened stay open, and the screen never drops back to "Loading…".
test("parts opened on Compare stay open while change events read it again", async ({ page }) => {
  await hearJobs(page);
  await withLauncher(page, "demo", async () => {
    await page.getByRole("article").getByRole("link", { name: "Compare choices" }).click();
    const part = (name: string) => page.locator("details", { has: page.locator("summary", { hasText: name }) });
    const parts = [part("How to read these numbers"), part("Forecast details")];
    for (const p of parts) {
      await p.locator("summary").click({ timeout: 120_000 });
      await expect(p).toHaveAttribute("open", "");
    }
    const opened = await Promise.all(parts.map((p) => p.elementHandle()));
    await page.evaluate(() => {
      const w = window as unknown as { dropped: boolean };
      w.dropped = false;
      const main = document.querySelector("main")!;
      new MutationObserver(() => {
        if (main.dataset.ready === "false") w.dropped = true;
      }).observe(main, { attributes: true, attributeFilter: ["data-ready"] });
    });
    const again = page.waitForResponse((r) => /^\/view\/compare\/[^/]+$/.test(new URL(r.url()).pathname));
    await finishJobs(page);
    await again;
    await ready(page);
    for (const d of opened) expect(await d!.evaluate((el) => el.isConnected && (el as HTMLDetailsElement).open)).toBe(true);
    expect(await page.evaluate(() => (window as unknown as { dropped: boolean }).dropped), "the screen said Loading…").toBe(false);
  });
});

test("Ledger describes a nudge and its evidence without internal IDs",async({page})=>{
  await withLauncher(page,"demo",async()=>{
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    await page.getByRole("button",{name:"I’m taking this"}).click({timeout:120000});
    await page.locator('[data-panel="compare.take"]').getByRole("link", { name: "Open Ledger" }).click();
    await expect(panel(page,"ledger","forecasts")).toContainText("Maya");
    await expect(page.locator("main")).not.toContainText(/advisor\/nudge|Sit-[a-f0-9]+|below the display threshold|\b[0-9a-f]{64}\b/i);
    await expect(panel(page,"ledger","forecasts")).toContainText(/suggestion/i);
  });
});

test("unknown page opens the app with navigation and unknown APIs stay JSON",async({page,up,seen})=>{
  await enter(page,up);
  const response = await page.goto(new URL("/old-bookmark",up.origin).href);
  expect(response?.status()).toBe(404);
  await expect(page.getByRole("heading",{name:"No such screen"})).toBeVisible();
  await expect(nav(page).first()).toBeVisible();
  // Chromium reports the intentional document 404 on the console.
  if (seen.errors.length) expect(seen.errors.shift()).toMatch(/^Failed to load resource: .*404/);
  const api=await page.request.get(new URL("/view/nonexistent",up.origin).href,{headers:{Accept:"text/html"}});
  expect(api.status()).toBe(404);
  expect((await api.json()).error).toBeTruthy();
});

test("a missing spot-check reply does not expose a record hash",async({page,up})=>{
  await enter(page,up);
  await page.route("**/judge/checks", route=>route.fulfill({json:{checks:[
    {id:"1",about:"Maya",record:"a".repeat(64),outcome:"yes",outcomes:[]}
  ]}}));
  await page.getByRole("link",{name:"Ledger",exact:true}).click();
  await expect(panel(page,"ledger","judge")).toContainText(/reply unavailable/);
  await expect(panel(page,"ledger","judge")).not.toContainText("a".repeat(64));
});

test("the draft and its plan use the completed comparison's reply timing", async ({page})=>{
  await withLauncher(page,"demo",async()=>{
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    await expect(page.getByRole("button",{name:"I’m taking this"})).toBeEnabled({timeout:120_000});
    const table = page.locator(".cmp");
    const share = await table.locator("tbody tr").first().locator("td").nth(1).locator(".cell b").innerText();
    const median = await table.locator("tr").filter({hasText:/how long until they reply/i}).locator("td").nth(1).locator("b").innerText();
    expect(median).toMatch(/^(\d+ minutes?|about \d+ (hours|days))$/);
    // Opened from a choice, the page asks once for a first draft, and Practise draft is off
    // until the answer. A press that lands in between does nothing.
    const opened = page.waitForResponse("**/rehearse/draft");
    await page.getByRole("link",{name:"Rehearse",exact:true}).click();
    await opened;
    await page.getByLabel("Your draft").fill("Can you review this by Friday?");
    await page.getByRole("button",{name:"Practise draft"}).click();
    const timing = page.locator(".reply-timing summary");
    await expect(timing).toContainText(share+" of cases, your starting estimate");
    await expect(timing).toContainText("median among replies "+median);
    await expect(timing).not.toContainText(/expected/i);
    const plan = page.getByRole("heading",{name:"If-then plan"}).locator("..");
    await expect(plan).toContainText(/check in.*2 days/i);
    await expect(plan).toContainText("If Maya hasn’t replied");
    // The line under the draft says what it rests on, and says it once.
    await expect(plan).not.toContainText(/of cases|expected/i);
  });
});

test("a missing subject in a populated World never falls back to Maya", async ({page}) => {
  await withLauncher(page,"map",async()=>{
    await expect(page.locator(".km-open")).toContainText("Maya");
    await page.goto(new URL("/world?focus=missing-card",page.url()).href);
    await expect(page.getByText("This card is unavailable.",{exact:false})).toBeVisible();
    await expect(page.locator(".km-open")).toHaveCount(0);
    // The map opens on its first level (#164). This world has four things, so it draws them
    // by name with no group (#265): Maya is on the map, and her card stays closed.
    await page.getByRole("link",{name:"Open map",exact:true}).click();
    await expect(page.getByRole("region",{name:"Map",exact:true}).getByRole("group",{name:"Map",exact:true}).getByRole("link",{name:"Maya",exact:true})).toBeVisible();
    await expect(page.locator(".km-open")).toHaveCount(0);
  });
});

test("Today counts one open action item and two", async ({page}) => {
  let copies = 1;
  await page.route("**/view/today", async route => {
    const response = await route.fetch();
    const data = await response.json();
    // The demo owes one. The second is the same item again.
    data.items.you_owe = Array(copies).fill(data.items.you_owe[0]).map((x, i) => ({...x, id: x.id + i}));
    await route.fulfill({response,json:data});
  });
  await withLauncher(page,"demo",async()=>{
    await expect(page.locator("main")).toContainText("· 1 open action item.");
    copies = 2;
    await page.reload();
    await expect(page.locator("main")).toContainText("· 2 open action items.");
  });
});

test("a decision I requested stays actionable when delivery groups it for today", async ({page}) => {
  // Hold the scheduling state fixed so this also runs outside the local batch window.
  await page.route("**/view/today", async route => {
    const response = await route.fetch();
    const data = await response.json();
    const card = data.cards.find((c: {trigger:string}) => c.trigger === "advisor/described");
    if (card) {
      card.verdict = null;
      data.board.grouped = [{kind:"situation", eligible:true, of:card.id, due:card.deadline}];
    }
    await route.fulfill({response,json:data});
  });
  await withLauncher(page,"field",async()=>{
    await expect(page.locator("main")).toContainText("Cedar Ridge");
    await expect(page.getByRole("article").getByRole("link",{name:"Compare choices"})).toBeVisible();
    await expect(page.getByText("Grouped for today")).toHaveCount(0);
  });
});

test("a saved belief keeps its form until the card shows the new words", async ({ page }) => {
  await withLauncher(page, "demo", async () => {
    await page.goto(new URL("/world/person/maya", page.url()).href);
    const beliefs = panel(page, "entity", "beliefs");
    const then = beliefs.getByLabel("Then", { exact: true });
    const save = beliefs.getByRole("button", { name: "Save", exact: true });
    const old = beliefs.getByRole("cell", { name: "Replied that afternoon", exact: true });
    await expect(old).toBeVisible();
    // Hold back every later read of the card, as a busy machine does.
    let release!: () => void;
    const held = new Promise<void>((resolve) => { release = resolve; });
    await page.route("**/view/entity/maya", async (route) => {
      await held;
      await route.continue();
    });
    await beliefs.getByRole("button", { name: "Edit", exact: true }).click();
    await then.fill("Asked for one section at a time");
    const reread = page.waitForRequest("**/view/entity/maya");
    await save.click();
    await expect(page.getByText("Statement saved.")).toBeVisible();
    await reread;
    // Whatever the page does with the reply is drawn by the second frame.
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    expect(await old.count()).toBe(0);
    await expect(then).toHaveValue("Asked for one section at a time");
    await expect(save).toBeDisabled();
    release();
    await expect(beliefs.getByRole("cell", { name: "Asked for one section at a time", exact: true })).toBeVisible();
    await expect(then).toHaveCount(0);
    // Saving the same words changes no row, so there is no new row to wait for.
    await beliefs.getByRole("button", { name: "Edit", exact: true }).click();
    await save.click();
    await expect(then).toHaveCount(0);
    await expect(beliefs.getByRole("cell", { name: "Asked for one section at a time", exact: true })).toBeVisible();
  });
});

test("a late card response cannot steal focus while searching the map", async ({page}) => {
  await withLauncher(page,"map",async()=>{
    // Let the launch navigation finish before holding back the next card.
    await expect(page.locator(".km-open")).toContainText("Maya");
    let release!: () => void;
    const ready = new Promise<void>(resolve => { release=resolve; });
    await page.route("**/view/entity/maya", async route => {
      await ready;
      await route.continue();
    });
    const started = page.waitForRequest("**/view/entity/maya",{timeout:5000});
    await page.goto(new URL("/world?focus=maya",page.url()).href);
    await started;
    const search = page.getByRole("searchbox",{name:"Find a name"});
    await search.fill("Packing");
    await expect(page.locator(".km-results")).toContainText("Packing time");
    release();
    await expect(page.locator(".km-open")).toContainText("Maya");
    await expect(search).toBeFocused();
    await page.getByRole("button",{name:"Show Packing time",exact:true}).click({timeout:5000});
    await expect(page.locator(".km-pin[aria-pressed=true]")).toBeFocused();
  });
});


test("a reply estimate that cannot change the lead asks for nothing, and a conversation request names no one and reads no connector", async ({page}) => {
  await withLauncher(page,"demo",async()=>{
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    const why=page.getByRole("region",{name:"Behind this comparison"});
    await expect(why).toContainText("Time to reply · 1 hour.",{timeout:30000});
    await expect(page.locator("main")).not.toContainText(/starting delay|delay of/i);
    // Issue 299: neither end of its range moves the lead, so it is listed apart and the
    // next step asks for nothing to fetch.
    const held=page.locator('[data-panel="compare.ranking"] .missing-held');
    await expect(held.locator("summary")).toContainText("Cannot change the lead");
    await expect(held).toContainText("Time to reply · Maya");
    await expect(why).toContainText("Check the latest exchange and deadline in Open map.");
    await expect(why.getByRole("link",{name:"Check one conversation"})).toHaveCount(0);
    const writes:string[]=[];
    page.on("request",request=>{if(request.method()==="POST") writes.push(new URL(request.url()).pathname);});
    await page.goto(new URL("/sources?need=conversation",page.url()).href);
    await checkAgentLinks(page,/one comparable conversation.*Gmail, Outlook or Slack.*before reading/i);
    await expect(page.getByLabel("Paste this in the chat you already have open")).not.toHaveValue(/Maya|river survey/i);
    await expect(page.getByLabel("Import frequency")).toHaveValue("import");
    expect(writes).toEqual([]);
  });
});

test("an assumed duration asks for a dated measurement", async ({page}) => {
  await withLauncher(page,"field",async()=>{
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    const why=page.getByRole("region",{name:"Behind this comparison"});
    await expect(why).toContainText("dated log",{timeout:120000});
    // #202: one estimate has one name here, in the ranking note and on the card.
    await expect(why).toContainText("Hours per upload · 4 hours");
    await expect(page.locator("main")).not.toContainText(/starting delay|delay of/i);
    await expect(why).not.toContainText("Gmail");
    await why.getByRole("link",{name:"Check a measurement"}).click();
    await checkAgentLinks(page,/measurement.*units.*before reading/i);
    await expect(page.getByLabel("Paste this in the chat you already have open")).not.toHaveValue(/Cedar Ridge/i);
  });
});

test("a public decision case traces competing hypotheses back to dated sources and accepts corrections", async ({page}) => {
  await withLauncher(page,"case",async folder=>{
    const recording=process.env.REHEARSAL_RECORD_DEMOS==="1";
    const linger=async()=>{if(recording) await page.waitForTimeout(2300);};
    const map=page.getByRole("region",{name:"Knowledge map"});
    const detail=map.getByRole("region",{name:"Selected context"});
    await expect(detail).toContainText("Aster Audio");
    await expect(detail).toContainText("June 2027");
    await expect(detail).toContainText("Ranks 1 of 3. 2 links to evidence");
    await linger();
    // Pick the relationship itself so its label stays in view.
    const support = map.getByRole("button", { name: /^Show Supported by.*Design talk/ });
    await support.click();
    await expect(support).toBeVisible();
    await expect(map.locator(".km-group")).toHaveCount(0);
    await expect(detail).toContainText("assumption");
    await linger();
    await detail.getByRole("button",{name:"Show Design talk"}).click();
    await expect(detail).toContainText("12 May 2026");
    await linger();
    await page.goBack();
    await map.getByRole("button",{name:/^Challenged by.*Pilot report/}).click();
    // This vertical link has no separate label. Fold the node, retaining its context.
    await page.keyboard.press("Escape");
    await expect(support).toBeVisible();
    await expect(map.locator(".km-group")).toHaveCount(0);
    await expect(detail).toContainText("Challenged by");
    await linger();
    await detail.getByRole("button",{name:"Show Pilot report"}).click();
    await expect(detail).toContainText("September 2026");
    await linger();
    await page.goBack();
    await detail.getByRole("link",{name:/Open One device/}).click();
    const card=page.getByRole("region",{name:"At a glance"});
    await expect(card).toContainText("No simulation");
    await expect(card.getByRole("link",{name:"Review a source"})).toBeVisible();
    await page.getByText("Review connections",{exact:true}).click();
    const pilot=page.locator("form.interview").filter({hasText:"Challenged by"});
    await pilot.getByLabel("Strength").selectOption("weak");
    await pilot.getByRole("button",{name:"Save connection"}).click();
    await expect(page.getByText(/Connection updated/).first()).toBeVisible();
    await linger();
    await page.reload();
    await page.getByText("Review connections",{exact:true}).click();
    await expect(pilot.getByLabel("Strength")).toHaveValue("weak");
    const {stdout}=await run(BINARY,["--data",folder,"context","one-device"]);
    expect(new URL(stdout.trim()).pathname).toBe("/world/hypothesis/one-device");
    await card.getByRole("link",{name:"Review a source"}).click();
    await checkAgentLinks(page,/hypothesis.*dated source.*alternative explanation/);
    await linger();
  });
});

test("slash commands navigate locally and never intercept a draft or run a shell", async ({page}) => {
  await withLauncher(page,"map",async()=>{
    const writes:string[]=[];
    page.on("request",req=>{if(req.method()==="POST")writes.push(new URL(req.url()).pathname);});
    const dialog=page.getByRole("dialog",{name:"Commands"});
    const input=dialog.getByRole("textbox",{name:"Command"});
    async function command(text:string){
      await page.keyboard.press("/");
      await expect(input).toBeFocused();
      await input.fill(text);
      await input.press("Enter");
    }
    await expect(page.locator("html")).toHaveCSS("color-scheme","dark",{timeout:2500});
    await command("/theme");
    await expect(page.getByRole("button",{name:"Commands",exact:true})).toBeFocused();
    await expect(page.locator("html")).toHaveCSS("color-scheme","light");
    await page.reload();
    await expect(page.locator("main[data-ready=true]")).toBeVisible();
    await expect(page.locator("html")).toHaveCSS("color-scheme","light");
    await command("/theme");
    await expect(page.locator("html")).toHaveCSS("color-scheme","dark");
    await command("/context maya");
    await expect(page).toHaveURL(/world\?focus=maya/);
    await expect(page.locator(".km-open")).toContainText("Maya");
    await page.getByRole("searchbox").fill("Maya");
    await page.keyboard.type("/");
    await expect(page.getByRole("searchbox")).toHaveValue("Maya/");
    await expect(dialog).not.toBeVisible();
    await page.getByRole("button",{name:"Commands",exact:true}).click();
    await input.fill("/ch");
    await expect(dialog.getByRole("button",{name:/^\/chat/})).toBeVisible({timeout:2500});
    await input.fill("/unknown");
    await input.press("Enter");
    await expect(dialog).toContainText("No matching command");
    await input.press("Escape");
    await expect(dialog).not.toBeVisible();
    await command("/hypothesis");
    await expect(page.getByLabel("What kind is it?")).toHaveValue("hypothesis");
    await page.getByLabel(/Describe it/).fill("A signal check could help.");
    await page.keyboard.type("/");
    await expect(dialog).not.toBeVisible();
    await page.getByRole("button",{name:"Commands",exact:true}).click();
    await input.fill("/entity");
    await input.press("Escape");
    await expect(page.getByLabel(/Describe it/)).toHaveValue("A signal check could help./");
    await page.getByRole("heading",{name:"World",exact:true}).click();
    await command("/link");
    await expect(page.getByLabel("What are you adding")).toHaveValue("link");
    await page.setViewportSize({width:375,height:740});
    await page.getByRole("button",{name:"Commands",exact:true}).click();
    await input.fill("/met");
    await dialog.getByRole("button",{name:/^\/methods/}).click();
    await expect(page.getByRole("heading",{name:"Methods",exact:true}).first()).toBeVisible();
    await command("/map");
    await expect(page.getByRole("searchbox")).toBeVisible();
    await command("/simulate");
    await expect(page.getByLabel(/in your words/)).toBeVisible();
    await page.getByRole("button",{name:"Commands",exact:true}).click();
    await input.fill("/agent");
    await input.press("Enter");
    await checkAgentLinks(page,/connectors you have and which are missing.*up to five.*people, projects and links.*first decision.*rehearse/);
    expect(await agentRequest(page)).not.toMatch(/Maya/);
    await expect(dialog).toBeInViewport();
    expect(writes).toEqual([]);
  });
});

test("one start offers a scoped conversation or sample without reading a connector",async ({page,up})=>{
  await enter(page,up);
  const writes:string[]=[];
  page.on("request",req=>{if(req.method()==="POST")writes.push(new URL(req.url()).pathname);});
  // Sources and knowledge come before the first comparison.
  await expect(page.locator(".first-steps li b")).toHaveText(["Connect your sources","Review what it found","Compare choices"]);
  await expect(page.locator(".first-steps li").first()).toContainText(/agent checks/i);
  // One way to connect Gmail, its steps on the page. Each source's own request stays on Sources.
  await expect(page.locator(".first-steps li").first().locator("a, button")).toHaveText(["Connect Gmail"]);
  const today=page.url();
  for (const [label,kind] of [["Gmail","gmail"],["Slack","slack"],["Outlook","graph_mail"]]) {
    await page.goto(new URL("/sources?connect="+kind,today).href);
    await expect(page.getByLabel("Source type")).toHaveValue(kind);
    await checkAgentLinks(page,/up to five.*last 30 days.*before reading.*confirm.*decision to compare/i);
    await expect(page.getByLabel("Paste this in the chat you already have open")).toHaveValue(new RegExp(label));
  }
  await page.goto(today);
  await page.getByRole("button",{name:"Try a sample"}).click();
  await checkAgentLinks(page,/demo.*invented.*separate/i);
  await expect(page.getByLabel("Paste this in the chat you already have open")).not.toHaveValue(/@example|name=|token=/);
  expect(writes).toEqual([]);
});

test("a first imported station suggests a real comparison without an automatic run",async ({page})=>{
  await withLauncher(page,"personal",async folder=>{
    const cli=async(...args:string[])=>(await run(BINARY,["--data",folder,...args],{cwd:ROOT})).stdout;
    await cli("pack","add","integrations/examples/fieldsite");
    await cli("intake","import","integrations/examples/fieldsite-world.json","--apply","--json");
    const runs:string[]=[];
    page.on("request",req=>{if(req.method()==="POST" && new URL(req.url()).pathname==="/recommend")runs.push(req.method());});
    await page.reload();
    const next=page.locator(".review-next");
    await expect(next).toContainText("Cedar Ridge");
    await expect(next).toContainText(/relay window/i);
    await expect(next).not.toContainText(/reply rate|follow up with/i);
    expect(runs).toEqual([]);
    await next.getByRole("button",{name:"Compare choices"}).click();
    await expect(page.locator(".cmp")).toContainText(/relay window/i,{timeout:120000});
    await expect(page.getByRole("radio")).toHaveCount(4);
    expect(runs).toEqual(["POST"]);
  });
});

test("a reviewed chat excerpt suggests an estimate correction on the existing card", async ({ page }) => {
  await withLauncher(page, "personal", async folder => {
    const cli = (args: string[], input?: string) =>
      execFileSync(BINARY, ["--data", folder, ...args], { cwd: ROOT, encoding: "utf8", input });
    cli(["pack", "add", "integrations/examples/fieldsite"]);
    cli(["intake", "import", "integrations/examples/fieldsite-world.json", "--apply", "--json"]);
    const excerpt = [
      { role: "assistant", text: "Cedar Ridge: 9 hours per upload" },
      { role: "user", text: "Cedar Ridge: 7 hours per upload" },
    ].map(row => JSON.stringify(row)).join("\n");
    const preview = cli(["session", "--stdin"], excerpt);
    const { source, records } = JSON.parse(preview);
    expect(records.map((r: { body_text: string }) => r.body_text)).toEqual(["Cedar Ridge: 7 hours per upload"]);
    await page.reload();
    await expect(page.getByRole("region", { name: "What changed" })).toHaveCount(0);

    // Stand in for approval of the exact preview, with no connector or agent process.
    cli(["scope", "add", source]);
    cli(["scope", "allow", source, "all"]);
    expect(JSON.parse(cli(["ingest", "--stdin"], preview)).stored[0].outcome).toBe("added");
    await page.reload();
    await page.getByRole("region", { name: "What changed" }).getByRole("link", { name: "Cedar Ridge" }).click();
    const card = page.getByRole("region", { name: "At a glance" });
    await expect(card).toContainText("best 4");
    await card.getByText("Review estimate", { exact: true }).click();
    await expect(card.getByLabel("Best estimate")).toHaveValue("7");
  });
});

test("a crowded map explains its limits and opens hidden links without leaving the subject", async ({page}) => {
  await withLauncher(page, "map", async folder => {
    // Every linked subject needs a real card.
    const file = join(folder, "orchards.json");
    writeFileSync(file, JSON.stringify({entities: Array.from({length: 8}, (_, i) => ({
      mode: "thing", name: "Orchard " + i, kind: "work/project", sentence: "A survey site.",
      event: "A milestone slips", dependencies: "The survey runs late",
      prediction: "Will it land on time?", source: "demo-mail",
    }))}));
    execFileSync(BINARY, ["--data", folder, "intake", "import", file, "--apply"]);
    await page.route(/\/view\/entity\/maya(\?|$)/, async route => {
      const response = await route.fetch();
      const view = await response.json();
      view.overview.links = [
        ...view.overview.links.slice(0,1),
        ...Array.from({length:8}, (_, i) => ({
          known:"observed", records:1, incoming:false, kind:"project", label:"1 shared record",
          relation:"Seen together", about:"Both are named on the same records.", since:"2026-12-01T09:00:00Z", drawn:true,
          name:"Orchard " + i, id:"orchard-" + i,
        })),
      ];
      view.modelled = Array.from({length:4}, (_,i)=>({part:"Field rule " + i, grounding:"assumed"}));
      await route.fulfill({response, json:view});
    });
    await page.reload();
    const map = page.getByRole("region",{name:"Knowledge map"});
    const detail = map.getByRole("region",{name:"Selected context"});
    await expect(detail).toContainText("Last record", {timeout:15000});
    const last = new Date(JSON.parse(recent("cedar-review.json")).records[1].source_ts);
    await expect(detail.locator(".km-state")).toContainText("Last record " + last.getDate() + " " + last.toLocaleDateString("en", {month:"short"}));
    await expect(map.locator(".km-guide")).toContainText("5 of 9 connections");
    await expect(map.getByRole("button",{name:/Reviews.*Cedar/}).last()).toHaveAccessibleDescription(/assumption/i);
    await detail.getByText("4 model parts").click();
    await expect(detail.getByText(/Field rule 3/)).toBeVisible();
    await detail.getByText("All 9 connections").click();
    await detail.getByRole("button",{name:/Orchard 7/}).press("Enter");
    await expect(detail).toContainText("No influence is implied");
    await expect(detail.getByRole("region", { name: "About Orchard 7" })).toBeVisible();
    await expect(map.locator('.km-pin[aria-pressed=true]')).toHaveAccessibleName(/Orchard 7/);
    await expect(map.locator('.km-pin[aria-pressed=true]')).toBeFocused();
    await expect(detail.locator(".km-open")).toContainText("Maya");
    const filter = map.getByRole("button",{name:"Model links"});
    await moreViews(page);
    await filter.click();
    await expect(filter).toHaveAttribute("aria-pressed","false");
    await expect(page).toHaveURL(/known=observed/);
    await expect(map.locator(".km-guide")).toContainText("5 of 8 connections");
    await expect(map.locator(".km-pin").filter({hasText:"Cedar"})).toHaveCount(0);
    await filter.click();
    await expect(page).not.toHaveURL(/known=/);
    await expect(map.locator(".km-guide")).toContainText("5 of 9 connections");
    await page.setViewportSize({width:320,height:740});
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  });
});

test("People story reuses the actual comparison, rejects changed storyboards and records nothing", async ({page}) => {
  await withLauncher(page,"demo", async folder => {
    await page.getByRole("article").getByRole("link",{name:"Compare choices"}).click();
    await expect(page.getByRole("button",{name:"I’m taking this"}).first()).toBeEnabled({timeout:120000});
    // The verdict is stored a tick after the runs finish. A story opened before then
    // changes when it arrives, and the dialog closes: open it on the stored verdict.
    await expect(page.locator(".comparison-summary")).toContainText("Recommendation held back", {timeout:30000});
    const writes:string[]=[];
    page.on("request", req=>{if(req.method()==="POST")writes.push(new URL(req.url()).pathname)});
    const launch=page.getByRole("button",{name:"Watch comparison"});
    await expect(launch).toBeVisible({timeout:3000});
    await launch.click();
    const modal=page.getByRole("dialog",{name:"Rehearsal story"});
    await modal.getByRole("button",{name:"Comparison",exact:true}).click();
    await expect(modal).toContainText("80% interval");
    await expect(modal).toContainText("Your starting estimate");
    await modal.getByRole("button",{name:"Choice",exact:true}).click();
    await expect(modal).toContainText(/held back|No recommendation/i);
    await expect(modal).not.toContainText("Your choice");
    await modal.getByText("Storyboard", {exact:true}).click();
    const plan=modal.getByLabel("Storyboard JSON");
    const parsed=JSON.parse(await plan.inputValue());
    await plan.fill(JSON.stringify({...parsed,caption:"Guaranteed approval"}));
    await modal.getByRole("button",{name:"Apply plan"}).click();
    await expect(modal.getByRole("alert")).toContainText("does not match");
    await expect(modal.getByRole("button",{name:"Save GIF"})).toBeDisabled();
    await plan.fill(JSON.stringify({...parsed,skin:"office"}));
    await modal.getByRole("button",{name:"Apply plan"}).click();
    await expect(modal.getByLabel("Skin")).toHaveValue("office");
    await modal.getByRole("button",{name:"Close",exact:true}).click();
    await expect(launch).toBeFocused();
    // The agent uses the same selected option and gets the same fingerprint.
    await page.getByRole("radio").nth(1).check();
    await launch.click();
    await modal.getByText("Storyboard", {exact:true}).click();
    await expect(plan).not.toHaveValue("");
    const second = JSON.parse(await plan.inputValue());
    expect(second.revision).not.toBe(parsed.revision);
    const id = new URL(page.url()).pathname.split("/").pop()!;
    const out = join(folder, "story.json");
    await run(process.execPath, [
      join(ROOT, "web/scripts/story.mjs"), "--data", folder, "--compare", id, "--choice", "2", "--out", out,
    ], { env: {...process.env, REHEARSAL_BIN: BINARY} });
    expect(JSON.parse(readFileSync(out,"utf8"))).toEqual(second);
    expect(writes).toEqual([]);
  });
});

// Reproduce the four conversations in the personal walkthrough. The ordinary
// Maya demo deliberately starts with just one exchange.
test("personal walkthrough follows seven sent messages through a recorded choice", async ({ page, seen }) => {
  await withLauncher(page, "demo", async (folder) => {
    const cli = (args: string[], input?: string) =>
      execFileSync(BINARY, ["--data", folder, ...args], { input, encoding: "utf8" });
    const native = JSON.parse(readFileSync(join(ROOT, "integrations/examples/cedar-review.json"), "utf8"));
    // The sample setup is not a change (#262). Watch only this exercise's changes.
    await expect(page.getByRole("region", { name: "For you" })).toContainText("Maya");
    await expect(page.getByRole("region", { name: "What changed" })).toHaveCount(0);
    // Keep the original exchange within the rolling activity window,
    // even when running the walkthrough months after the sample was written.
    const day = new Date(Date.now() - 7 * 86400_000).toISOString().slice(0, 10);
    for (const record of native.records) record.source_ts = day + record.source_ts.slice(10);
    cli(["ingest", "--stdin"], JSON.stringify(native));
    for (const [i, [name, topic, request, response]] of [
      ["Eli", "Survey map", "Is the scale correct on the draft?", "Yes. I checked the legend too."],
      ["Noor", "Permit log", "Did the index cover both days?", "I added the second date to the index."],
      ["Jess", "Site photos", "Could we use the wide shot?", "Yes, the wide shot shows the whole bank."],
    ].entries()) {
      const addr = name.toLowerCase() + "@example.org";
      cli(["scope", "allow", "demo-mail", "person", addr]);
      cli(
        ["intake"],
        [
          name + " helped with the survey.",
          "person",
          name,
          request,
          "When asked about " + topic.toLowerCase(),
          response,
          addr,
          "demo-mail",
          "yes",
          "",
        ].join("\n"),
      );
      const records = [];
      for (let j = 0; j <= i; j++) {
        const date = new Date(Date.now() - (23 - 7 * i - j) * 86400 * 1000).toISOString().slice(0, 10);
        records.push({
          ...native.records[0],
          native_id: name + j + "-out",
          thread_id: name + j,
          source_ts: date + "T17:00:00Z",
          recipients: { to: [addr], cc: [] },
          subject: topic,
          body_text: request,
        });
        records.push({
          ...native.records[1],
          native_id: name + j + "-in",
          thread_id: name + j,
          source_ts: date + "T19:00:00Z",
          sender_id: addr,
          subject: "Re: " + topic,
          body_text: response,
        });
      }
      cli(["ingest", "--stdin"], JSON.stringify({ ...native, records }));
    }
    await page.reload();
    const me = page.getByRole("region", { name: "For you" });
    const focus = me.getByLabel("My priority");
    await expect(me).toBeVisible();
    await expect(me).toContainText("7 sent");
    await expect(page.locator("main")).not.toContainText("Cedar Mill");
    await expect.soft(page.getByLabel("Draft for someone else")).toHaveValue(/\nCedar\n- Next: answer Maya/, {timeout:1500});
    await me.getByText("What shaped this suggestion?").click();
    await focus.selectOption("review");
    await expect(me).toContainText("No choices recorded");
    await focus.selectOption("follow_up");
    await expect(me).toContainText(/Maya/);
    await me.getByRole("link", { name: "My connections" }).click();
    const context = page.getByRole("region", { name: "Selected context" });
    await expect(context).toContainText("Your conversations");
    await page.getByRole("button", { name: "Messages · Maya" }).click();
    await expect(context).toContainText("1 sent · 1 received");
    await context.getByRole("link", { name: /Open Maya/ }).click();
    const insights = page.getByRole("region", { name: "At a glance" });
    await expect(insights).toContainText("one section at a time");
    await insights.getByLabel("My goal").selectOption("plan");
    await page.getByRole("link", { name: "Compare choices", exact: true }).first().click();
    const take = page.locator('[data-panel="compare.take"]');
    await expect(take.getByRole("button", { name: "I’m taking this" })).toBeEnabled({ timeout: 120000 });
    await take.getByRole("radio", { name: /ask/i }).first().check();
    await take.getByRole("button", { name: "I’m taking this" }).click();
    await take.getByRole("link", { name: "Open Ledger" }).click();
    await expect(panel(page, "ledger", "forecasts")).toContainText(/Maya.*reply within two days/i);
    await nav(page).filter({ hasText: "Today" }).click();
    await expect(me).toContainText("1 choice");
    await me.getByText("What shaped this suggestion?").click();
    await focus.selectOption("review");
    await expect(me).toContainText("You chose");
    await expect(page.getByLabel("Draft for someone else")).not.toHaveValue(/\nOther\n/);
    await expect(page.getByLabel("Draft for someone else")).toHaveValue(/\nCedar\n- Decided: .*section two.*\[Source 1\]/, {timeout:3500});
    expect(seen.failed).toEqual([]);
  });
});

test("a finished comparison with no successful runs shows a failure rather than a result", async ({ page }) => {
  await withLauncher(page, "demo", async () => {
    await page.route(/\/view\/compare\/[^/]+$/, async (route) => {
      const original = await route.fetch();
      const data = await original.json();
      data.progress = { state: "done", partial: false, runs: { done: 0, asked: 80, failed: 80, stopped_early: false } };
      data.verdict = null;
      data.shown = {
        lead: { question: "people/replies_within-v1", outcome: "yes" },
        unread: [],
        choices: data.choices.map(({ choice }: { choice: string }) => ({
          choice,
          done: 0,
          asked: 40,
          failed: 40,
          questions: [],
          seeds_done: [],
          paths: { groups: [] },
        })),
      };
      await route.fulfill({ response: original, json: data });
    });
    await page.getByRole("article").getByRole("link", { name: "Compare choices" }).click();
    const results = page.locator('[data-panel="compare.outcomes"]');
    await expect(results).toContainText("No runs succeeded", { timeout: 3500 });
    await expect(results).not.toContainText(/Waiting|Clear lead|No recommendation/);
    await expect(page.getByRole("button", { name: "I’m taking this" })).toBeEnabled();
    await expect(page.locator('[data-panel="compare.take"]')).toContainText("without a forecast");
    await expect(page.getByRole("button", { name: "Watch comparison" })).toHaveCount(0);
  });
});

// Issue 273. Words a newcomer will not know, on the four main screens and in the day
// form. Settings keep them.
const JARGON = /\b(?:entit(?:y|ies)|identifiers?|intake|kinds|packs|handles?|situations?|sort it)\b|which way does it push/i;

/** The lines outside Settings that use one of those words: the text, closed parts and
 * options included, and the labels a screen reader reads. */
async function jargon(scope: Locator) {
  await expect(scope.locator('[data-state="loading"]')).toHaveCount(0);
  const text = await scope.evaluate((root) => {
    const copy = root.cloneNode(true) as Element;
    copy.querySelectorAll("[data-settings]").forEach((e) => e.remove());
    const labels = [...copy.querySelectorAll("[aria-label],[placeholder],[title]")]
      .flatMap((e) => ["aria-label", "placeholder", "title"].map((a) => e.getAttribute(a) ?? ""));
    copy.querySelectorAll("*").forEach((e) => e.append("\n"));
    return [copy.textContent ?? "", ...labels].join("\n");
  });
  return [...new Set(text.split("\n").map((l) => l.trim()).filter((l) => JARGON.test(l)))];
}

/** Each main screen from the sidebar, and World's form for each thing it adds. */
async function plainScreens(page: Page) {
  for (const screen of ["Today", "World", "Ledger", "Sources"]) {
    await nav(page).filter({ hasText: screen }).click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText(screen);
    await ready(page);
    expect.soft(await jargon(page.locator("main")), screen).toEqual([]);
    if (screen !== "World") continue;
    await page.getByRole("button", { name: "Add something" }).click();
    const what = page.getByLabel("What are you adding?");
    for (const option of await what.locator("option:not([disabled])").allTextContents()) {
      await what.selectOption({ label: option });
      // A person's later questions show once the first is answered.
      const first = page.locator('input[name="answer0"]');
      if (await first.count()) await first.fill("We met at the office.");
      expect.soft(await jargon(page.locator("main")), "World, adding " + option).toEqual([]);
    }
    await page.getByRole("button", { name: "Cancel" }).click();
  }
}

/** The day form, with a new person and a link between two people. */
async function plainDayForm(page: Page) {
  await nav(page).filter({ hasText: "Today" }).click();
  await ready(page);
  const more = page.getByRole("button", { name: "Describe what happened" });
  if (await more.count()) await more.click();
  await page.getByLabel(/in your words/).fill("I met Dan at the survey office. Dan manages Maya. Should I ask Dan for the dates?");
  await page.getByRole("button", { name: "Find people and decisions", exact: true }).click();
  const ask = page.getByRole("dialog");
  for (const name of ["Dan", "Maya"]) {
    const what = ask.getByLabel(`What is ${name}?`);
    if (await what.count()) await what.selectOption(PERSON);
  }
  expect.soft(await jargon(ask), "the questions the day form asks").toEqual([]);
  await expect(ask.getByLabel("Does Dan help or slow Maya’s work?").locator("option:not([disabled])")).toHaveText(["Helps", "Slows"]);
  await ask.getByRole("button", { name: "Back to my words" }).click();
  expect.soft(await jargon(page.locator("main")), "the day form").toEqual([]);
}
const PERSON = "people/person";

test("a new folder says person, project, thread and decision outside Settings", async ({ page, seen }) => {
  await withLauncher(page, "personal", async () => {
    await firstScreen(page);
    await plainScreens(page);
    await plainDayForm(page);
    expect(seen.failed).toEqual([]);
  });
});

test("the demo says person, project, thread and decision outside Settings", async ({ page, seen }) => {
  await withLauncher(page, "demo", async () => {
    await expect(page.getByRole("article").getByRole("link", { name: "Compare choices" })).toBeVisible();
    // 3. Today lists decisions, Compare compares one and Ledger records them.
    await expect(panel(page, "today", "situations").getByRole("heading", { level: 2 })).toHaveText("Decisions");
    await expect(panel(page, "today", "more").getByRole("heading", { level: 2 })).toContainText("More decisions");
    await plainScreens(page);
    await plainDayForm(page);
    await nav(page).filter({ hasText: "Today" }).click();
    await page.getByRole("article").getByRole("link", { name: "Compare choices" }).click();
    await ready(page);
    expect.soft(await jargon(page.locator("main")), "Compare").toEqual([]);
    expect(seen.failed).toEqual([]);
  });
});
