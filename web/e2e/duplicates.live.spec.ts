// Issue 186, on an isolated folder and the real CLI. Every project is invented.
import { expect as check, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { shotTheme } from "./shotTheme";

const expect = check.configure({ timeout: 15_000 });
const shots = process.env.REHEARSAL_DUPLICATE_SHOTS;

test("two names for one project wait for a choice, and a merge can be undone", async ({ page }) => {
  test.setTimeout(120_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-duplicates-"));
  const cli = (args: string[], input?: string) => execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"),
    ["--data", data, ...args], { encoding: "utf8", input });
  const draft = (name: string, end: string) =>
    cli(["intake"], ["Move the billing.", "thing", name, "work/project", "It ships", "Review", "Will it ship?", "Plan", end, ""].join("\n"));
  const world = async () => (await (await page.request.get(new URL("/view/world", page.url()).href)).json()).panels;
  const nodes = async () => (await world()).graph.data.nodes.map((n: { name: string }) => n.name).sort();
  const found = page.locator('[data-panel="world.found"]');
  const intake = page.locator('[data-panel="world.intake"]');
  const press = (panel: typeof found, name: string) => panel.getByRole("button", { name, exact: true }).click();
  try {
    draft("Harbor billing", "yes");
    draft("Harbor billing migration", "keep");
    // Two cards you wrote by hand are compared as well.
    for (const [id, name] of [["kestrel", "Kestrel"], ["kestrel-dashboard", "Kestrel dashboard"]])
      writeFileSync(join(data, "kinds", id + ".yaml"), `name: ${name}\nentity:\n  id: ${id}\n  kind: work/project\n`);
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world", page.url()).href);

    await expect(intake).toContainText("Harbor billing migration may be Harbor billing.");
    await expect(intake.getByRole("button", { name: "Confirm", exact: true })).toHaveCount(0);
    await expect(found).toContainText("Kestrel dashboard and Kestrel");
    for (const panel of [intake, found])
      for (const name of ["Same thing", "Part of", "Different"])
        await expect(panel.getByRole("button", { name, exact: true })).toHaveCount(1);
    for (const [width, height, scheme] of [[1280, 900, "light"], [1280, 900, "dark"], [390, 844, "light"], [390, 844, "dark"]] as const) {
      await page.setViewportSize({ width, height });
      await shotTheme(page, scheme);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
      for (const button of await found.getByRole("button").all()) {
        const box = (await button.boundingBox())!;
        expect(box.x >= 0 && box.x + box.width <= width).toBe(true);
      }
      if (shots) await page.screenshot({ path: join(shots, `world-${width}-${scheme}.png`), fullPage: true });
    }

    await press(found, "Part of");
    await expect(found).toHaveCount(0);
    const links = (await world()).graph.data.links;
    expect(links).toContainEqual(expect.objectContaining({ from: "kestrel-dashboard", to: "kestrel", known: "confirmed" }));
    expect(JSON.stringify(links)).toContain("part of");

    await press(intake, "Same thing");
    await expect(found).toContainText("Harbor billing migration and Harbor billing");
    expect(await nodes()).toEqual(["Harbor billing", "Kestrel", "Kestrel dashboard"]);
    // Only the other name says "migration".
    await page.getByRole("searchbox", { name: "Find an entity" }).fill("migration");
    await expect(page.getByRole("button", { name: "Show Harbor billing", exact: true })).toContainText("also called Harbor billing migration");
    await page.goto(new URL("/world/project/harbor-billing", page.url()).href);
    const identifiers = page.getByRole("region", { name: "Record identifiers" });
    await expect(identifiers).toContainText("Also called · Harbor billing migration");
    await expect(identifiers).toContainText("No record joins by a name");
    await expect(identifiers.getByRole("button", { name: /^Remove/ })).toHaveCount(0);
    if (shots) await identifiers.screenshot({ path: join(shots, "card.png") });

    await page.goto(new URL("/world", page.url()).href);
    await press(found, "Undo merge");
    await expect(found).toHaveCount(0);
    expect(await nodes()).toEqual(["Harbor billing", "Harbor billing migration", "Kestrel", "Kestrel dashboard"]);
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 5 });
  }
});
