// Guides in Methods and on the map (#193): the production binary on a fresh folder of
// invented records. A guide is listed by chapter with its counts, a point leads to the
// decision that used it and on to its Ledger row, and the map draws the guide on request.
import { expect as check, test, type Locator, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { markSize } from "../src/screens/Importance";
import { shotTheme } from "./shotTheme";

const expect = check.configure({ timeout: 15_000 });
const ROOT = join(import.meta.dirname, "..", "..");
const MAYA = "maya@example.org";
const GUIDE = `# Shift handbook

## Intake

### First hour

Claim: A short ask gets a faster reply.

### Open asks

Claim: An ask that waits two days is often forgotten.

## Closeout

### Before you leave

Claim: A reply within two days is worth waiting for.

Claim: Everyone reads the log.

Claim: A tidy desk helps the next shift.

Move: Write down what is left.
`;

type Point = { id: string; text: string };
type Tie = { type: string; id: string };

/** Review one draft, as Accept and Reject do. */
const review = (page: Page, id: string, body: { accept: boolean; tie?: Tie }) =>
  page.evaluate(async ([id, body]) => {
    const reply = await fetch("/methods/" + id, { method: "POST", headers: { "content-type": "application/json" }, body });
    if (!reply.ok) throw new Error(await reply.text());
  }, [id, JSON.stringify({ kind: "claim", ...body })]);

async function shoot(page: Page, panel: string, name: string) {
  if (!process.env.AGENT_SHOTS) return;
  await page.evaluate(() => document.fonts.ready);
  for (const theme of ["dark", "light"] as const) {
    await shotTheme(page, theme);
    await page.locator(`[data-panel="${panel}"]`).screenshot({ path: join(ROOT, `web/shots/live/guides-${name}-${theme}.png`) });
  }
}

/** The pins, names and cards that lie over each other, by their words. */
const overlaps = (board: Locator) =>
  board.locator(".km-dot, .km-label, .km-group").evaluateAll((all) => {
    const boxes = all.map((el) => ({ text: el.textContent, box: el.getBoundingClientRect() }));
    return boxes.flatMap((a, i) => boxes.slice(i + 1).flatMap((b) =>
      a.box.left < b.box.right && b.box.left < a.box.right && a.box.top < b.box.bottom && b.box.top < a.box.bottom ? [a.text + " / " + b.text] : []));
  });

/** Nothing scrolls the page sideways, and nothing moves by itself. */
async function still(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  expect(await page.evaluate(() => document.getAnimations().filter((a) => a.playState === "running").length)).toBe(0);
}

test("a guide is listed by chapter, leads from a used point to its Ledger row, and is drawn on the map on request", async ({ page }) => {
  test.setTimeout(240_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-guides-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const at = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString().slice(0, 19) + "Z";
  const message = (id: string, hours: number, subject: string, mine = false) => ({
    type: "message", native_id: id, thread_id: "gauges", source_ts: at(hours), subject, is_from_self: mine,
    sender_id: mine ? "sam@example.com" : MAYA, body_text: "An invented note about the river.",
    recipients: { to: [mine ? MAYA : "sam@example.com"], cc: [] },
  });
  const ingest = (...records: object[]) => cli(["ingest", "--stdin"], JSON.stringify({ source: "demo-mail", account_id: "sam@example.com", records }));
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  try {
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "person", MAYA]);
    ingest(message("m1", 30, "Gauges"), message("m2", 28, "Gauges", true));
    cli(["intake"], ["Maya works on the river survey.", "person", "Maya", "I asked Maya for a date.", "When a date was asked for",
      "Replied that afternoon", MAYA, "demo-mail", "yes", ""].join("\n"));
    const file = join(data, "Shift handbook.md");
    writeFileSync(file, GUIDE);
    cli(["methods", "draft", file]);
    const other = join(data, "Asking well.txt");
    writeFileSync(other, "Claim: People answer the last question.\n");
    cli(["methods", "draft", other]);
    const points = (JSON.parse(cli(["methods", "list", "--json"])) as { statements: Point[] }).statements;
    const point = (words: string) => points.find((p) => p.text.includes(words))!.id;
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await review(page, point("short ask"), { accept: true, tie: { type: "person", id: "maya" } });
    await review(page, point("waits two days"), { accept: true, tie: { type: "trigger", id: "people/unanswered_ask-v1" } });
    await review(page, point("worth waiting"), { accept: true, tie: { type: "question", id: "people/replies_within-v1" } });
    await review(page, point("last question"), { accept: true, tie: { type: "kind", id: "people/person" } });
    await review(page, point("reads the log"), { accept: false });
    await review(page, point("tidy desk"), { accept: true });

    // Take a choice, and tick the point about Maya as used.
    const decision = "Should I send Maya the gauge readings?";
    const situation = cli(["recommend", decision, "--about", "maya", "--wait", "60"]).match(/sit-\w+/)![0];
    await page.goto(new URL("/s/" + situation, page.url()).href);
    const take = page.locator('[data-panel="compare.take"]');
    await take.getByRole("radio", { name: /send them the message now/i }).check();
    await take.getByText("Guidance used").click();
    await take.getByRole("checkbox", { name: /short ask/ }).check();
    await page.getByRole("button", { name: "I’m taking this" }).click();
    await expect(take.getByRole("button", { name: "I’m taking this" })).toHaveCount(0);
    ingest(message("m3", 0, "Gauges", true));
    const sent = at(0);

    // 1. By source, then chapter and section, with the counts.
    await page.goto(new URL("/world?methods=1", page.url()).href);
    const methods = page.locator('[data-panel="world.methods"]');
    const list = methods.getByRole("group", { name: "Ideas by source" });
    const guide = list.getByRole("region", { name: "Shift handbook" });
    await expect(guide.locator("header").first()).toContainText("1 draft · 3 accepted · 1 note · 1 rejected");
    await expect(guide.getByRole("heading", { level: 4 })).toHaveText(["Intake", "Closeout"]);
    await expect(guide.locator(".method-chapter header small")).toHaveText(["2 accepted", "1 draft · 1 accepted · 1 note · 1 rejected"]);
    await expect(guide.getByRole("heading", { level: 5 })).toHaveText(["First hour", "Open asks", "Before you leave"]);
    await expect(guide).not.toContainText("reads the log");

    // 2. The decision that used a point, and the way to its Ledger row.
    await list.getByRole("button", { name: /waits two days/ }).click();
    await expect(methods.locator(".method")).toContainText("Not used in a decision yet.");
    await list.getByRole("button", { name: /short ask/ }).click();
    const uses = methods.getByRole("region", { name: "Decisions that used this point" });
    await expect(uses).toContainText("Used in 1 decision");
    await expect(uses.getByRole("link", { name: decision })).toHaveAttribute("href", "/s/" + situation);
    await expect(uses).toContainText("Send them the message now");
    const result = uses.locator(".method-result");
    await expect(result).toHaveCount(1);
    await expect(result).toContainText("Open");
    // Maya answers, and the same row says so. A message's time is in whole seconds.
    await expect.poll(() => at(0) > sent).toBe(true);
    ingest(message("m4", 0, "Gauges"));
    // The first pass reads the reply off the message, and the next one settles with it.
    cli(["sync"]);
    cli(["sync"]);
    await page.reload();
    await list.getByRole("button", { name: /short ask/ }).click();
    await expect(result).toContainText("Yes");
    await shoot(page, "world.methods", "methods");
    await result.getByRole("link", { name: /^Ledger row/ }).click();
    await expect(page).toHaveURL(/\/ledger\?through=\d+&row=\d+$/);
    const row = page.locator('[data-panel="ledger.forecasts"] tr[aria-current="true"]');
    await expect(row).toHaveCount(1);
    await expect(row).toContainText(/reply within two days.*Yes/i);
    await expect(row).toBeFocused();
    await expect(row).toBeInViewport();

    // 3. The map starts without the guide.
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    const board = map.getByRole("group", { name: "Guide · Shift handbook" });
    const detail = map.getByRole("region", { name: "Selected context" });
    const filter = map.getByRole("switch", { name: "Guides" });
    await expect(map.locator(".km-open")).toBeVisible();
    await expect(filter).not.toBeChecked();
    await expect(board).toHaveCount(0);

    // On, it shows the guide, its chapters, and each accepted point joined to its tie.
    await filter.check();
    await expect(page).toHaveURL(/\/world\?focus=maya&guides$/);
    await expect(board.getByRole("region")).toHaveCount(2);
    await expect(board.getByRole("region", { name: "Intake" }).getByRole("button")).toHaveCount(2);
    await expect(board.getByRole("region", { name: "Closeout" }).getByRole("button")).toHaveCount(1);
    await expect(map).toContainText("3 accepted points · 1 used in a decision");
    await expect(map).toContainText("1 draft and 1 note in Methods");
    await expect(board).not.toContainText(/tidy desk|reads the log|what is left/);
    const trigger = board.getByRole("button", { name: "Trigger · Unanswered ask", exact: true });
    const waits = board.getByRole("button", { name: "An ask that waits two days is often forgotten. · Trigger · Unanswered ask", exact: true });
    await expect(trigger).toBeVisible();
    await expect(board.getByRole("button", { name: "Question · Replies within", exact: true })).toBeVisible();
    expect(await overlaps(board)).toEqual([]);
    // Maya is an entity, so her mark is as large as her score says. A trigger has none.
    const person = board.getByRole("link", { name: "Person · Maya" }).locator(".km-dot");
    const score = await page.evaluate(() => fetch("/view/world").then((reply) => reply.json()).then((view) =>
      (view.panels.graph.data.nodes as { id: string; score: number }[]).find((n) => n.id === "maya")!.score));
    expect(score).toBeGreaterThan(0);
    expect((await person.boundingBox())!.width).toBe(markSize(score));
    expect((await trigger.locator(".km-dot").boundingBox())!.width).toBe(46);
    // The line runs from the point to the trigger it is tied to.
    await waits.click();
    await expect(detail).toContainText("Tied to Trigger · Unanswered ask");
    const line = board.locator('line[data-tone="model"][data-active="true"]');
    await expect(line).toHaveCount(1);
    const ends = await line.evaluate((el: SVGLineElement) => {
      const { x, y } = el.ownerSVGElement!.getBoundingClientRect();
      return { from: y + el.y1.baseVal.value, to: [x + el.x2.baseVal.value, y + el.y2.baseVal.value] };
    });
    const [from, to] = [(await waits.boundingBox())!, (await trigger.boundingBox())!];
    expect(Math.abs(ends.from - (from.y + from.height / 2))).toBeLessThan(2);
    expect(Math.hypot(ends.to[0] - (to.x + to.width / 2), ends.to[1] - (to.y + to.height / 2))).toBeLessThan(2);
    await trigger.click();
    await expect(detail).toContainText("An ask that waits two days is often forgotten.");
    await board.getByRole("button", { name: /short ask.*Person · Maya · used in 1 decision$/ }).click();
    await expect(detail.getByRole("link", { name: /^Ledger row/ })).toHaveAttribute("href", /^\/ledger\?through=\d+&row=\d+$/);
    await shoot(page, "world.graph", "map");

    // Another guide takes the place of the first, and the address keeps which one.
    const pick = map.getByRole("combobox", { name: "Guide" });
    await expect(pick.locator("option")).toHaveText(["Shift handbook", "Asking well"]);
    await pick.selectOption("Asking well");
    await page.reload();
    await expect(pick.locator("option:checked")).toHaveText("Asking well");
    await expect(board).toHaveCount(0);
    const asking = map.getByRole("group", { name: "Guide · Asking well" });
    await expect(asking.getByRole("button", { name: "People answer the last question. · Kind · Person", exact: true })).toBeVisible();
    await pick.selectOption("Shift handbook");
    await expect(page).toHaveURL(/\/world\?focus=maya&guides=given%3AShift\+handbook$/);

    // An entity has its own place on the map, and the filter goes off and back to it.
    await board.getByRole("link", { name: "Person · Maya" }).click();
    await expect(page).toHaveURL(/\/world\?focus=maya$/);
    await expect(filter).not.toBeChecked();
    await expect(map.locator(".km-open")).toBeVisible();

    // 4. On a phone, with reduced motion.
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.setViewportSize({ width: 375, height: 800 });
    await filter.check();
    await expect(waits).toContainText("Trigger · Unanswered ask");
    await expect(waits.getByText("Trigger · Unanswered ask")).toBeVisible();
    await expect(board.locator("svg").first()).toBeHidden();
    await still(page);
    expect(await overlaps(board)).toEqual([]);
    for (const button of await board.locator("button, a").all()) expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await shoot(page, "world.graph", "map-phone");
    await page.goto(new URL("/world?methods=1", page.url()).href);
    await list.getByRole("button", { name: /short ask/ }).click();
    await expect(uses).toContainText("Yes");
    await still(page);
    await shoot(page, "world.methods", "methods-phone");
    expect(errors).toEqual([]);
  } finally {
    await page.close();
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
});
