// Issue 299 · what a decision is missing, on Compare. The field example's invented world,
// prepared as `./start field` prepares it and with its seed: the low end of "Hours per
// upload" puts another choice in the lead. No run calls a model.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "../..");

test("Compare lists the estimate that would change the lead, about whom and with what, and keeps a skip", async ({ page }) => {
  test.setTimeout(300_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-missing-"));
  const cli = (...args: string[]) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], {
      cwd: ROOT, encoding: "utf8", env: { ...process.env, REHEARSAL_EXAMPLE_ROOT: data, REHEARSAL_EXAMPLE_SEED: "3363905197" },
    });
  try {
    const open = cli("up").match(/Open the screens: (\S+)/)![1];
    cli("pack", "add", "integrations/examples/fieldsite");
    cli("intake", "import", "integrations/examples/fieldsite-world.json", "--apply", "--json");
    const { described } = JSON.parse(cli("recommend", "Cedar Ridge · Can the survey upload before the relay sleeps?",
      "--about", "cedar-ridge", "--wait", "0", "--json"));
    await page.goto(open);
    await page.goto(new URL("/s/" + described, page.url()).href);

    const ranking = page.locator('[data-panel="compare.ranking"]');
    const entry = ranking.locator(".missing-entry").first();
    await expect(entry).toBeVisible({ timeout: 240_000 });
    await expect(entry.locator("b")).toHaveText("Hours per upload · Cedar Ridge");
    await expect(entry.locator(".tag")).toHaveText("Can change the lead");
    await expect(entry).toContainText(/At \d+ hours? instead of 4 hours, “Ask for a signal check and start in one hour” would lead\./);
    await expect(entry).toContainText(/Would settle it: a dated measurement of Hours per upload, from \d+ \w+ to \d+ \w+\./);
    // The sentence's input clause moved into the list: it is not said twice.
    await expect(ranking).not.toContainText("if Hours per upload were");
    // The next step asks for what the first entry needs.
    const basis = page.locator(".explain-comparison");
    await expect(basis.getByRole("link", { name: "Check a measurement" })).toBeVisible();

    await entry.getByRole("button", { name: "Skip this" }).click();
    await expect(entry.locator(".tag")).toHaveText("Skipped");
    await expect(basis.getByRole("link", { name: "Check a measurement" })).toHaveCount(0);
    await page.reload();
    await expect(entry.locator(".tag")).toHaveText("Skipped", { timeout: 30_000 });
    await entry.getByRole("button", { name: "Look for it again" }).click();
    await expect(entry.locator(".tag")).toHaveText("Can change the lead");
    await expect(basis.getByRole("link", { name: "Check a measurement" })).toBeVisible();
  } finally {
    try { cli("down"); } catch { /* already stopped */ }
    rmSync(data, { recursive: true, force: true });
  }
});
