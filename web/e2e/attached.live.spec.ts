// Expanding an entity on the knowledge map (#165): the production binary on a fresh folder
// of invented records. Maya has 200 links and more than one page of records. What is
// attached is drawn around her by type, each with its total, and folds away again. No entity moves,
// one is expanded at a time, and nothing is written.
import { expect, test, type Locator } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";
import { shotTheme } from "./shotTheme";

const ROOT = join(import.meta.dirname, "..", "..");
const HOUR = 3_600_000;
// More than one page. crates/server/tests/attached.rs has the totals of 1,000.
const RECORDS = 120;
const MAYA = "maya@example.org";
const PROJECTS = ["Cedar river survey", "Reed bridge", "Boat store", "Gauge house", "North weir", "Mill footpath"];
const SUBJECTS = ["Cedar river survey", "Section two", "Site map", "Gauge readings", "Boat store keys", "Weir photographs"];

test("an entity expands in place to everything attached to it, by type, and folds without moving another", async ({ page }) => {
  test.setTimeout(240_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-attached-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const writes: string[] = [];
  page.on("request", (r) => {
    if (r.method() !== "GET") writes.push(r.url());
  });
  try {
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "person", MAYA]);
    const kinds = join(data, "kinds");
    mkdirSync(kinds, { recursive: true });
    const put = (name: string, text: string) => writeFileSync(join(kinds, name + ".yaml"), text);
    put("project", "kind: project\nabout: A piece of work, such as the river survey\n");
    const links = Array.from({ length: 150 }, (_, n) => {
      const name = PROJECTS[n] ?? "Plot " + n;
      put(`project-${n}`, `name: ${name}\nentity: {id: project-${n}, kind: yours/project}\n`);
      const strength = ["strong", "medium", "weak"][n % 3];
      return `  - {to: project-${n}, label: Reviews, direction: up, strength: ${strength}, since: 2026-11-01T00:00:00Z}\n`;
    });
    const team = Array.from({ length: 50 }, (_, n) => {
      put(`colleague-${n}`, `name: Colleague ${n}\nentity: {id: colleague-${n}, kind: people/person, keys: {email: c${n}@example.org}}\n`);
      return `c${n}@example.org`;
    });
    const statements = ["sends the readings first", "asks for one section at a time", "replies that afternoon", "wants the map beside the text"]
      .map((then, n) => `  - {when: draft ${n + 1} is ready, then: ${then}}\n`);
    put("maya", `name: Maya\nentity: {id: maya, kind: people/person, keys: {email: ${MAYA}}}\nstatements:\n${statements.join("")}links:\n${links.join("")}`);
    const at = (hours: number) => new Date(Date.now() - hours * HOUR).toISOString().slice(0, 19) + "Z";
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      // The oldest, 90 days old, is the colleagues' one record (#169).
      records: Array.from({ length: RECORDS }, (_, n) => ({
        type: "message", native_id: "m" + n, thread_id: "t" + n, source_ts: at(n < RECORDS - 1 ? n + 1 : 90 * 24), sender_id: MAYA, is_from_self: false,
        subject: SUBJECTS[n % SUBJECTS.length], body_text: `Field note ${RECORDS - n}: the crossing is clear.`,
        recipients: { to: ["sam@example.com"], cc: n < RECORDS - 1 ? [] : team },
      })),
    }));
    // The first look at World reads the files above into it.
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world", page.url()).href);
    await expect(page.locator(".ml-group").first()).toBeVisible({ timeout: 60_000 });
    for (const ask of ["Should I ask Maya to review section two today?", "Should I send Maya the gauge readings now?"])
      cli(["recommend", ask, "--about", "maya", "--wait", "0"]);
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    const detail = map.getByRole("region", { name: "Selected context" });
    const ring = (name: string) => map.getByRole("group", { name: "Attached to " + name });
    const group = (name: string) => ring("Maya").getByRole("region", { name, exact: true });
    const maya = map.getByRole("button", { name: "person · Maya" });
    const places = () => map.locator(".km-pin").evaluateAll((all) => Object.fromEntries(all.map((pin) => {
      const [box, board] = [pin.getBoundingClientRect(), pin.closest(".km-plane")!.getBoundingClientRect()];
      return [pin.getAttribute("aria-label"), [box.x - board.x, box.y - board.y, box.width].map(Math.round)];
    })));
    await expect(maya).toHaveAttribute("aria-expanded", "false", { timeout: 60_000 });
    // #169. The colleagues are quiet. Her links count only the 150 projects, and the server
    // filters before it pages them, until the switch shows the quiet ones.
    const quiet = map.getByRole("switch", { name: "Show quiet ones" });
    await expect(map).toContainText("50 quiet hidden");
    await maya.click();
    await expect(group("Links").locator("header span")).toHaveText("150");
    // The details count all 200. The card says where the other 50 went, uncut.
    await expect(detail).toContainText("200 links");
    await expect(group("Links")).toContainText("50 quiet hidden");
    const uncut = () => ring("Maya").locator("header span, .km-sorted small, .km-sorted button").evaluateAll((all) =>
      all.filter((el) => el.scrollWidth > el.clientWidth + 1 || el.getBoundingClientRect().right > el.closest(".km-group")!.getBoundingClientRect().right).map((el) => el.textContent));
    expect(await uncut()).toEqual([]);
    await group("Links").getByRole("button", { name: "Show all 150 links" }).click();
    await expect(detail.locator(".km-item")).toHaveCount(20, { timeout: 20_000 });
    await expect(detail.locator(".km-item").first()).toContainText("Strength: strong.");
    await expect(detail).toContainText("1 / 8");
    await expect(detail.locator(".km-item", { hasText: "Colleague" })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await quiet.check();
    const folded = await places();
    expect(Object.keys(folded).length).toBeGreaterThan(4);

    // Every type with its total, its order and its first few.
    await maya.click();
    await expect(maya).toHaveAttribute("aria-expanded", "true");
    const groups: [string, string, number, string][] = [
      ["Records", String(RECORDS), 3, "Newest first"],
      ["Links", "200", 3, "Strongest first"],
      ["Topics", "6", 3, "Most records first"],
      ["Open decisions", "2", 2, "Newest first"],
    ];
    // Whole words, and whole numbers: neither is cut to fit its card.
    expect(await uncut()).toEqual([]);
    for (const [name, total, rows, sorted] of groups) {
      await expect(group(name).locator("header span")).toHaveText(total);
      await expect(group(name).locator(".km-row")).toHaveCount(rows);
      await expect(group(name)).toContainText(sorted);
      await expect(group(name).getByRole("button", { name: /^Show all/ })).toHaveCount(rows < 3 ? 0 : 1);
    }
    // A type with nothing in it has no card.
    await expect(ring("Maya").getByRole("region")).toHaveCount(5);
    await expect(group("Open forecasts")).toHaveCount(0);
    await expect(group("Links").locator(".km-row").first()).toContainText("up strong");
    await expect(group("Records").locator(".km-row").first()).toHaveAttribute("title", SUBJECTS[0]);

    // The colours of the legend say how each is known.
    const colour = (of: Locator) => of.evaluate((el) => getComputedStyle(el).getPropertyValue("--tone"));
    const legend = (name: string) => colour(map.locator(".km-legend span", { hasText: name }));
    for (const [name, tone] of [["Records", "Observed"], ["Statements", "Model"], ["Open decisions", "Decision"]])
      expect(await colour(group(name).locator(".km-row").first()), name).toBe(await legend(tone));

    // Each entity still drawn is where it was, and no card covers another or an entity.
    for (const [name, place] of Object.entries(await places())) expect(place, name).toEqual(folded[name]);
    const overlaps = await map.locator(".km-plane").evaluate((plane) => {
      const boxes = [...plane.querySelectorAll(".km-group, .km-dot, .km-label")].map((el) => [el.className + " " + el.textContent, el.getBoundingClientRect()] as const);
      return boxes.flatMap(([a, p], i) => boxes.slice(i + 1).flatMap(([b, q]) =>
        p.left < q.right - 1 && q.left < p.right - 1 && p.top < q.bottom - 1 && q.top < p.bottom - 1 ? [a + " / " + b] : []));
    });
    expect(overlaps).toEqual([]);
    if (process.env.AGENT_SHOTS) {
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["dark", "light"] as const) {
        await shotTheme(page, theme);
        // The colours change over a moment.
        await page.waitForTimeout(400);
        const [all, board] = [(await map.boundingBox())!, (await map.locator(".km-workspace").boundingBox())!];
        const clip = { ...all, height: board.y + board.height + 14 - all.y };
        await page.screenshot({ path: join(ROOT, "web/shots/live/map-expanded-" + theme + ".png"), clip, fullPage: true });
      }
    }

    // One of them in full, then all of them, a page at a time.
    await group("Records").locator(".km-row").first().click();
    await expect(detail).toContainText("Field note " + RECORDS);
    await group("Records").getByRole("button", { name: `Show all ${RECORDS} records` }).click();
    await expect(detail.getByRole("heading", { name: "Records · " + RECORDS })).toBeFocused();
    const seen = new Set<string>();
    for (let n = 1; n <= RECORDS / 20; n++) {
      if (n > 1) await detail.getByRole("button", { name: "Next records" }).click();
      await expect(detail).toContainText(`${n} / ${RECORDS / 20}`);
      // A page waits its turn behind the reads a running comparison causes.
      await expect(detail.locator(".km-item").first()).toContainText(`Field note ${RECORDS - 20 * (n - 1)}:`, { timeout: 20_000 });
      for (const text of await detail.locator(".km-item blockquote").allTextContents()) seen.add(text);
    }
    expect(seen.size).toBe(RECORDS);

    // Escape folds it, and the map is as it was.
    await page.keyboard.press("Escape");
    await expect(ring("Maya")).toHaveCount(0);
    expect(await places()).toEqual(folded);
    await expect(maya).toBeFocused();

    // Expanding another folds the first. The keyboard does both.
    await page.keyboard.press("Enter");
    await expect(ring("Maya")).toBeVisible();
    const other = map.locator(".km-pin[aria-expanded=false]").first();
    const label = (await other.locator(".km-label").getAttribute("title"))!;
    await other.focus();
    await page.keyboard.press("Enter");
    await expect(ring(label)).toBeVisible();
    await expect(ring("Maya")).toHaveCount(0);
    await expect(map.locator("[aria-expanded=true]")).toHaveCount(1);
    await expect(detail.getByRole("link", { name: `Open ${label}’s card ↗` })).toBeVisible();
    for (const [name, place] of Object.entries(await places())) expect(place, name).toEqual(folded[name]);
    expect(page.url()).toContain("focus=maya");

    // So does a click on the background.
    await map.locator(".km-plane").click({ position: { x: 320, y: 8 } });
    await expect(ring(label)).toHaveCount(0);
    expect(await places()).toEqual(folded);
    // What you had chosen is still beside the map.
    await expect(detail.getByRole("link", { name: `Open ${label}’s card ↗` })).toBeVisible();

    await page.setViewportSize({ width: 360, height: 810 });
    await maya.click();
    await expect(group("Links")).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    expect(writes).toEqual([]);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
