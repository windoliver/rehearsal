// How important each entity is (#167): the production binary on a fresh folder of invented
// records. Search lists what matters most first, and the map says how that is worked out.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { shotTheme } from "./shotTheme";

const ROOT = join(import.meta.dirname, "..", "..");

test("search lists what matters most first, and the map says how importance works", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-importance-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const interview = (...answers: string[]) => cli(["intake"], [...answers, "yes", ""].join("\n"));
  const project = (name: string) =>
    interview(`${name} is an invented survey project.`, "thing", name, "work/project", "A milestone slips", "Maya reviews the draft",
      "Will it land on time?", "demo-mail");
  try {
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "person", "maya@example.org"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [{
        type: "message", native_id: "draft", source_ts: new Date(Date.now() - 86_400_000).toISOString().slice(0, 19) + "Z",
        thread_id: "draft", sender_id: "maya@example.org", subject: "Section two", body_text: "The draft is ready for a look.",
        recipients: { to: ["sam@example.com"], cc: [] }, is_from_self: false,
      }],
    }));
    // By name they come the other way round.
    project("Alder");
    project("Cedar");
    interview("Maya reviews the river survey.", "person", "Maya", "I asked Maya to check the last draft.", "When the draft was ready",
      "Replied that afternoon", "maya@example.org", "demo-mail");
    interview("Maya reviews Cedar before publication.", "link", "Reviews", "maya", "cedar", "up", "strong");
    cli(["recommend", "Should I ask Maya to review section two today?", "--about", "maya", "--wait", "0"]);

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    const detail = map.getByRole("region", { name: "Selected context" });
    await expect(detail).toContainText("Ranks 1 of 3. 1 open decision about it.");

    // The mark of an entity is as large as its score says, selected or not.
    const width = (name: string) => map.locator(".km-pin").filter({ hasText: name }).locator(".km-dot").evaluate((el) => (el as HTMLElement).offsetWidth);
    const [maya, cedar] = [await width("Maya"), await width("Cedar")];
    expect(maya).toBeGreaterThan(cedar);
    await page.goto(new URL("/world?focus=cedar", page.url()).href);
    await expect(detail).toContainText("Ranks 2 of 3.");
    expect([await width("Maya"), await width("Cedar")]).toEqual([maya, cedar]);
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    await expect(detail).toContainText("Ranks 1 of 3.");

    await map.getByRole("searchbox").click();
    const results = map.locator(".km-results button");
    await expect(results).toHaveText([/^Maya/, /^Cedar/, /^Alder/]);
    await map.getByRole("searchbox").fill("project");
    await expect(results).toHaveText([/^Cedar/, /^Alder/]);
    await page.keyboard.press("Escape");

    const how = map.locator(".km-importance");
    const limit = how.getByText("It ranks what needs a look in your world now. It does not measure anyone.");
    await expect(limit).toBeHidden();
    await how.getByText("How importance works", { exact: true }).focus();
    await page.keyboard.press("Enter");
    await expect(limit).toBeVisible();
    await expect(how).toContainText("Activity is not closeness or influence.");
    await expect(how).toContainText("gives a flat ranking");
    await expect(how).toContainText("An entity's mark on the map grows with its score.");
    await expect(how.locator("tbody td:nth-child(2)")).toHaveText(["40", "30", "15", "15"]);
    await expect(how.getByRole("row", { name: /^Confirmed links/ })).toContainText("10 strong links");

    const shoot = async (name: string) => {
      if (!process.env.AGENT_SHOTS) return;
      for (const theme of ["light", "dark"] as const) {
        await shotTheme(page, theme);
        await page.evaluate(() => document.fonts.ready);
        await map.screenshot({ path: join(ROOT, `web/shots/live/importance-${name}${theme}.png`) });
      }
    };
    await shoot("");
    await page.setViewportSize({ width: 360, height: 810 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    expect(await how.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    // The narrow columns wrap between words, never inside one.
    const broken = await how.locator("th, td").evaluateAll((cells) =>
      cells.flatMap((cell) => {
        const text = cell.firstChild!;
        return [...text.textContent!.matchAll(/\S+/g)].filter((word) => {
          const range = document.createRange();
          range.setStart(text, word.index);
          range.setEnd(text, word.index + word[0].length);
          return new Set([...range.getClientRects()].map((r) => r.top)).size > 1;
        }).map((word) => word[0]);
      }));
    expect(broken).toEqual([]);
    await shoot("phone-");
    await how.getByText("How importance works", { exact: true }).click();
    await expect(limit).toBeHidden();
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true });
  }
});

// Before a folder has any records, World draws a plain grid of boxes.
test("a box on the plain grid is as large as its score, and the largest covers nothing", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-importance-grid-"));
  const cli = (args: string[]) => execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8" });
  const names = ["North", "South", "West", "East", "Hill", "Dune"].map((n) => n + " Relay");
  const id = (name: string) => name.toLowerCase().replace(" ", "-");
  try {
    const file = join(data, "world.json");
    writeFileSync(file, JSON.stringify({
      entities: names.map((name) => ({ mode: "thing", kind: "relay", name, sentence: name + " in the invented survey.",
        event: "Reports", dependencies: "Weather", prediction: "Will it report?", source: "Site log" })),
      // All but Dune pass their signal to North.
      links: names.slice(1, 5).map((name) => ({ from: id(name), to: "north-relay", label: "Relays to", direction: "up", strength: "strong", sentence: "It passes the signal on." })),
    }));
    cli(["intake", "import", file, "--apply"]);
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world", page.url()).href);
    const graph = page.locator('[data-panel="world.graph"]');
    await expect(graph.locator("svg [data-node]")).toHaveCount(6);
    const boxes = () => graph.locator("svg [data-node]").evaluateAll((all) => all.map((node) => {
      const rect = node.querySelector("rect")!;
      const [x, y, width, height] = ["x", "y", "width", "height"].map((name) => Number(rect.getAttribute(name)));
      return { id: node.getAttribute("data-node")!, x, y, width, height };
    }));
    const height = Object.fromEntries((await boxes()).map((b) => [b.id, b.height]));
    expect(height["north-relay"]).toBeGreaterThan(height["south-relay"]);
    expect(height["south-relay"]).toBeGreaterThan(height["dune-relay"]);
    expect(height["south-relay"]).toBe(height["west-relay"]);
    if (process.env.AGENT_SHOTS) {
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["dark", "light"] as const) {
        await shotTheme(page, theme);
        await graph.screenshot({ path: join(ROOT, `web/shots/live/importance-grid-${theme}.png`) });
      }
    }

    // Every second box gets the highest score there is. A quiet one is the tallest: it has
    // a third line.
    const view = await page.evaluate(() => fetch("/view/world").then((reply) => reply.json()));
    view.panels.graph.data.nodes.forEach((n: object, i: number) => Object.assign(n, { score: i % 2 ? 100 : 0, state: "quiet" }));
    await page.route(/\/view\/world(\?|$)/, (route) => route.fulfill({ json: view }));
    for (const width of [1280, 360]) {
      await page.setViewportSize({ width, height: 810 });
      await page.goto(new URL("/world?quiet=1", page.url()).href);
      await expect(graph.locator("svg [data-node]")).toHaveCount(6);
      await expect(graph.locator("svg").getByText(/^Quiet since/)).toHaveCount(6);
      const all = await boxes();
      expect(new Set(all.map((b) => b.height)).size).toBe(2);
      expect(Math.max(...all.map((b) => b.height))).toBe(2 * Math.min(...all.map((b) => b.height)));
      const [, , w, h] = await graph.locator("svg.wg").evaluate((el) => el.getAttribute("viewBox")!.split(" ").map(Number));
      for (const b of all) expect(b.x >= 0 && b.y >= 0 && b.x + b.width <= w && b.y + b.height <= h, b.id).toBe(true);
      // No box covers another, the words on a link or the words in a box.
      const covered = await graph.locator("svg").evaluate((svg) => {
        const seen = [...svg.querySelectorAll("[data-node] rect, .wl")].map((el) => [el.parentElement!.textContent, el.getBoundingClientRect()] as const);
        return seen.flatMap(([a, p], i) => seen.slice(i + 1).flatMap(([b, q]) =>
          p.left < q.right - 1 && q.left < p.right - 1 && p.top < q.bottom - 1 && q.top < p.bottom - 1 ? [a + " / " + b] : []));
      });
      expect(covered).toEqual([]);
      const outside = await graph.locator("svg [data-node]").evaluateAll((nodes) => nodes.filter((node) => {
        const box = node.querySelector("rect")!.getBoundingClientRect();
        return [...node.querySelectorAll("text")].some((t) => t.getBoundingClientRect().top < box.top || t.getBoundingClientRect().bottom > box.bottom);
      }).length);
      expect(outside).toBe(0);
    }
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
});
