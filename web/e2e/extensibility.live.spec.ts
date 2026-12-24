// The real field demo. Only the fixed, invented example authorizes automatic import.
import { removeFolder } from "./folder";
import { shotTheme } from "./shotTheme";
import { expect, test, type Locator } from "@playwright/test";
import { execFile } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { searchFor, unfold } from "./walk";

const root = join(import.meta.dirname, "../..");
const bin = process.env.REHEARSAL_BIN || join(root, "target/debug/rehearsal");
const run = promisify(execFile);

test("a local station pack can run a previewed world while the field guide remains a draft", async () => {
  test.setTimeout(120_000);
  const data = mkdtempSync(join(tmpdir(), "field world "));
  const cli = async (...args: string[]) => (await run(bin, ["--data", data, ...args], { cwd: root })).stdout;
  const world = ["intake", "import", "integrations/examples/fieldsite-world.json"];
  try {
    await cli("pack", "add", "integrations/examples/fieldsite");
    const plan = JSON.parse(await cli(...world, "--json"));
    expect(plan.applied).toBe(false);
    expect(plan.kinds).toContainEqual(expect.objectContaining({ id: "yours/relay" }));
    expect(plan.entities).toEqual(expect.arrayContaining([
      expect.objectContaining({
        id: "cedar-ridge", kind: "fieldsite/station", range: expect.objectContaining({ low: 2, best: 4, high: 8 }),
      }),
      expect.objectContaining({ id: "north-relay", kind: "yours/relay" }),
    ]));
    expect(plan.links).toEqual([expect.objectContaining({ from: "north-relay", to: "cedar-ridge", label: "Adds delay" })]);
    expect(JSON.parse(await cli(...world, "--apply", "--json"))).toEqual({ ...plan, applied: true });
    await cli("methods", "draft", "integrations/examples/fieldsite-guide.txt");
    const result = JSON.parse(await cli("simulate", "cedar-ridge", "fieldsite/upload_now", "fieldsite/batch_later",
      "fieldsite/check_signal", "fieldsite/hold", "--seed", "17", "--runs", "40", "--max", "40", "--wait", "90", "--json"));
    expect(result.shown.state).toBe("done");
    expect(result.shown.lead.question).toBe("fieldsite/arrived-v1");
    expect(result.shown.choices).toHaveLength(4);
    expect(result.shown.choices).toContainEqual(expect.objectContaining({
      choice: "fieldsite/upload_now", done: 40, failed: 0, lead: expect.objectContaining({ share: 24 / 40 }),
    }));
    const { statements } = JSON.parse(await cli("methods", "list", "--json"));
    expect(statements).toHaveLength(3);
    for (const statement of statements) expect(statement.state).toBe("draft");
  } finally {
    await cli("down");
    removeFolder(data);
  }
});

test("field demo connects a relay to a station and applies a reviewed method only to its matching choice", async ({ page }) => {
  test.setTimeout(180_000);
  const dir = mkdtempSync(join(tmpdir(), "field launch "));
  const capture = join(dir, "opened");
  const personal = join(dir, "personal");
  for (const opener of ["open", "xdg-open"]) {
    writeFileSync(join(dir, opener), '#!/bin/sh\nprintf "%s" "$1" > "$CAPTURE"\n', { mode: 0o700 });
  }
  const errors: string[] = [];
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    if (url.hostname === "127.0.0.1") return route.continue();
    errors.push(url.hostname);
    return route.abort();
  });
  page.on("pageerror", error => errors.push(error.message));
  const pauseForVideo = async () => {
    if (process.env.REHEARSAL_RECORD_DEMOS === "1") await page.waitForTimeout(2000);
  };
  const show = async (panel: Locator, name: string) => {
    if (process.env.FIELD_SHOTS) {
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["dark", "light"] as const) {
        await shotTheme(page, theme);
        await panel.screenshot({ path: join(root, "web/shots/live/field-" + name + "-" + theme + ".png") });
      }
    }
    await pauseForVideo();
  };
  try {
    await run(join(root, "start"), ["field"], {
      cwd: dir,
      env: { ...process.env, TMPDIR: dir, PATH: dir + ":" + process.env.PATH, CAPTURE: capture, REHEARSAL_HOME: personal, REHEARSAL_BIN: bin },
    });
    expect(existsSync(personal)).toBe(false);
    await page.goto(readFileSync(capture, "utf8"));
    await expect(page.locator("main")).toContainText("Cedar Ridge");
    await pauseForVideo();
    await page.getByRole("link", { name: "World", exact: true }).click();
    const map = page.getByRole("region", { name: "Knowledge map" });
    const detail = map.getByRole("region", { name: "Selected context" });
    await searchFor(page, "Cedar Ridge");
    await expect(map).toContainText("North Relay");
    const delay = map.getByRole("button", { name: /^Show Adds delay.*North Relay/ });
    await delay.click();
    await expect(delay).toBeVisible();
    await expect(map.locator(".km-group")).toHaveCount(0);
    await expect(detail).toContainText("medium");
    await expect(detail).toContainText(/assumption/i);
    await expect(detail.getByRole("region", { name: "About North Relay" })).toBeVisible();
    await show(map, "context");

    await page.getByRole("link", { name: "Methods", exact: true }).click();
    const methods = page.locator('[data-panel="world.methods"]');
    const move = methods.getByRole("group", { name: "Ideas by source" }).getByRole("button", { name: /Ask for a signal check/ });
    await move.click();
    await methods.getByText("Source passage").click();
    await expect(methods.locator(".method-source")).toContainText("Ask for a signal check");
    await methods.getByText("Edit mapping").click();
    await methods.getByLabel("Pack template").selectOption("fieldsite/check_signal");
    await expect(methods.getByLabel("Pack template").locator("option:checked")).toHaveText("Check signal · Fieldsite");
    await show(methods, "method");
    await methods.getByRole("button", { name: "Accept", exact: true }).click();
    await expect(move).toContainText("Choice · Check signal · Fieldsite");
    await page.getByRole("link", { name: "Today", exact: true }).first().click();
    await page.getByRole("article").getByRole("link", { name: "Compare choices" }).click();
    await expect(page.locator(".cmp")).toContainText("80% interval", { timeout: 120_000 });
    await expect(page.getByRole("button", { name: "I’m taking this" })).toBeEnabled({ timeout: 120_000 });
    await expect(page.locator('[data-panel="compare.outcomes"]')).not.toContainText("Waiting for simulation results.");
    await pauseForVideo();
    await expect(page.getByRole("radio")).toHaveCount(4);
    await unfold(page, "compare.split");
    const matrix = page.locator('[data-panel="compare.split"] .run-matrix');
    await expect(matrix).toHaveCount(4);
    for (const row of await matrix.all()) {
      const count = await row.locator("[data-result]").count();
      expect(count).toBeGreaterThanOrEqual(40);
      expect(count).toBeLessThanOrEqual(200);
      const hits = await row.locator('[data-result="hit"]').count();
      await expect(row).toHaveAccessibleName(new RegExp(hits + " of " + count + " completed runs"));
    }
    await page.getByRole("radio", { name: /Start the survey upload now/ }).check();
    const suggests = page.getByRole("region", { name: "What your guides suggest here" });
    await expect(suggests).toHaveCount(0);
    await page.getByRole("radio", { name: /Ask for a signal check/ }).check();
    await expect(suggests).toBeVisible();
    const choice = page.getByRole("checkbox", { name: /Ask for a signal check/i });
    await expect.soft(choice).not.toHaveAccessibleName(/fieldsite\//, {timeout:1200});
    await expect(choice).toBeVisible();
    await expect(choice).not.toBeChecked();
    await show(page.locator('[data-panel="compare.take"]'), "choice");
    await page.getByRole("link", { name: "Open the runs" }).click();
    const paths = page.locator('[data-panel="runs.tree"]');
    await expect(paths).toContainText(/ask for a signal check/i);
    const scene = page.locator('[data-panel="runs.run"] .story-scene');
    await expect(scene).toHaveAttribute("data-place", "field");
    await expect(scene.locator("[data-actor]")).toHaveAttribute("data-actor", "operator", {timeout:3000});
    await expect(scene.locator("[data-actor] img")).toHaveJSProperty("naturalWidth", 256);
    const events = page.locator('[data-panel="runs.run"] [data-state-line]');
    await expect(events.first()).toContainText("Cedar Ridge",{timeout:2200});
    const received = (await events.allTextContents()).some(line => /received/i.test(line));
    await expect(scene).toHaveAttribute("data-phase", received ? "arrived" : "outbound");
    // A live sample can be a whole percentage. Measure a decimal in the same grid.
    await page.evaluate(() => document.fonts.ready);
    const lines = await paths.locator(".share").first().evaluate(row => {
      const probe = row.cloneNode(true) as HTMLElement;
      const value = probe.querySelector("b")!;
      value.textContent = "62.5%";
      row.after(probe);
      const range = document.createRange();
      range.selectNodeContents(value);
      const count = range.getClientRects().length;
      probe.remove();
      return count;
    });
    expect(lines, "Keep 62.5% together on one line").toBe(1);
    await pauseForVideo();
    expect(errors).toEqual([]);
  } finally {
    await page.close();
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.isDirectory()) await run(bin, ["--data", join(dir, entry.name), "down"]);
    }
    removeFolder(dir);
  }
});
