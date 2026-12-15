import { test, expect, open } from "./support";
import { readFileSync } from "node:fs";
import { join } from "node:path";

test("Ledger compares the saved forecast with a result and exports the same story locally", async ({ page }, info) => {
  await open(page, "/ledger");
  const action = page.getByRole("button", { name: /Watch outcome/ }).first();
  await expect(action).toBeVisible({ timeout: 2400 });
  const row = action.locator("xpath=ancestor::tr");
  const score = await row.locator("[data-score]").innerText();
  const result = await row.locator("td").nth(3).innerText();
  await action.click();
  const modal = page.getByRole("dialog", { name: "Rehearsal story" });
  await expect(modal).toBeVisible();
  await modal.getByRole("button", { name: "Pause", exact: true }).click();
  await modal.getByRole("button", { name: "Real life", exact: true }).click();
  await expect(modal.locator("canvas")).toHaveAttribute("data-scene", "real");
  await expect(modal).toContainText(result.split("\n")[0]);
  await modal.getByLabel("Skin").selectOption("office");
  await modal.getByRole("button", { name: "Score", exact: true }).click();
  await expect(modal).toContainText(score.split("\n")[0]);
  await expect(modal.locator("figcaption b")).not.toContainText("Score · Score");
  const download = page.waitForEvent("download");
  await modal.getByRole("button", { name: "Save GIF" }).click();
  const gif = await download;
  const path = info.outputPath("ledger.gif");
  await gif.saveAs(path);
  expect(readFileSync(path).toString("ascii", 0, 6)).toBe("GIF89a");
  await page.keyboard.press("Escape");
  await expect(action).toBeFocused();
});

test("reduced motion offers the same Ledger story as stills at phone width", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 360, height: 760 });
  await open(page, "/ledger");
  const data = JSON.parse(readFileSync(join(import.meta.dirname, "../public/fixtures/ledger/filled.json"), "utf8"));
  const scores = data.panels.forecasts.data.rows.filter(
    (r: { score?: string; superseded?: boolean }) => r.score && !r.superseded,
  );
  const actions = page.getByRole("button", { name: /Watch outcome/ });
  await expect(actions).toHaveCount(scores.length, { timeout: 2000 });
  await actions.first().click();
  const modal = page.getByRole("dialog", { name: "Rehearsal story" });
  await expect(modal.locator("canvas")).toHaveCount(4);
  await expect(modal.locator("canvas[data-scene=real]")).toHaveCount(1);
  await expect(modal.getByRole("button", { name: "Pause", exact: true })).toHaveCount(0);
  expect(await modal.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});
