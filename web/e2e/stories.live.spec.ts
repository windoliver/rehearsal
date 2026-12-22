// Recreate the tour's policy and packing stories in an isolated checkout demo.
// TOUR_SHOTS=1 additionally saves the displays that the offline guide references.
import { removeFolder } from "./folder";
import { shotTheme } from "./shotTheme";
import { expect, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { walkTo } from "./walk";

const root = join(import.meta.dirname, "../..");
const binary = join(root, "target/debug/rehearsal");
const policy = [
  "Claim: Short review requests get answers sooner.",
  "Move: Ask for a date before setting a deadline.",
  "Cue: Another review is overdue.",
  "Measure: Reply within two days.",
].join("\n");

async function capture(page: Page, name: string, selector: string) {
  if (!process.env.TOUR_SHOTS) return;
  await page.evaluate(() => document.fonts.ready);
  for (const colorScheme of ["light", "dark"] as const) {
    await shotTheme(page, colorScheme);
    await page.locator(selector).screenshot({
      path: join(root, "web/shots/live", `tour-${name}-${colorScheme}.png`),
      animations: "disabled",
    });
  }
  await shotTheme(page, "light");
}

test("tour replay connects the policy, evidence, choice and a supplier correction", async ({ page }) => {
  test.setTimeout(180_000);
  const dir = mkdtempSync(join(tmpdir(), "rehearsal-tour-"));
  const opened = join(dir, "opened");
  for (const name of ["open", "xdg-open"]) {
    writeFileSync(join(dir, name), '#!/bin/sh\nprintf "%s" "$1" > "$OPENED"\n', { mode: 0o700 });
  }
  const link = (name: string) => page.getByRole("link", { name, exact: true }).first();
  const inbox = page.locator('[data-panel="sources.inbox"]');
  const drop = async (name: string, body: string) => {
    const transfer = await page.evaluateHandle(
      ({ name, body }) => {
        const data = new DataTransfer();
        data.items.add(new File([body], name, { type: "text/plain" }));
        return data;
      },
      { name, body },
    );
    await inbox.dispatchEvent("drop", { dataTransfer: transfer });
    await transfer.dispose();
    return inbox.getByLabel("Place " + name + " as");
  };
  const errors: string[] = [];
  page.on("pageerror", (err) => errors.push(err.message));
  await page.route("**/*", (route) => {
    if (new URL(route.request().url()).hostname === "127.0.0.1") return route.continue();
    errors.push("Offsite request");
    return route.abort();
  });
  try {
    execFileSync(join(root, "start"), ["demo"], {
      env: {
        ...process.env,
        PATH: dir + ":" + process.env.PATH,
        TMPDIR: dir,
        REHEARSAL_HOME: join(dir, "personal"),
        REHEARSAL_BIN: binary,
        OPENED: opened,
      },
    });
    await page.goto(readFileSync(opened, "utf8"));
    await expect(page).not.toHaveURL(/token=/);
    await link("Sources").click();
    const route = await drop("Review policy.txt", policy);
    await expect(route).toBeVisible();
    await capture(page, "policy-file", '[data-panel="sources.inbox"]');
    await route.selectOption("method");
    await expect(inbox).toContainText("4 draft method statements");
    await expect(page.locator("main")).not.toContainText(/routed: method|statements are used\.\./i);
    await link("World").click();
    await link("Methods").click();
    const methods = page.locator('[data-panel="world.methods"]');
    await expect(methods.locator(".point-list button")).toHaveCount(4);
    await expect(methods.locator(".method")).toContainText("Short review requests");
    await methods.getByLabel("Applies to").selectOption("kind:people/person");
    await methods.getByRole("button", { name: "Accept", exact: true }).click();
    await expect(methods).toContainText("Assumed belief");
    await methods.getByText("Source passage").click();
    await expect(methods.locator(".method-source")).toContainText(policy.split("\n")[0]);
    await capture(page, "policy", '[data-panel="world.methods"]');

    await link("Back to World").click();
    await walkTo(page, "person", "Maya");
    await page.getByRole("link", { name: /Open Maya/ }).click();
    const beliefs = page.locator('[data-panel="entity.beliefs"]');
    await expect(beliefs).not.toContainText("Short review requests");
    await expect(page.getByRole("region", { name: "At a glance" })).toContainText("one section at a time");
    await beliefs.getByRole("button", { name: "Edit" }).click();
    await beliefs.getByLabel("Then", { exact: true }).fill("Asked for one section at a time");
    await beliefs.getByRole("button", { name: "Save", exact: true }).click();
    await expect(beliefs).toContainText("Asked for one section at a time");
    await page.getByText("Measures and change history").click();
    await expect(page.locator('[data-panel="entity.changes"]')).toContainText("Replied that afternoon");
    await capture(page, "card", '[data-panel="entity.changes"]');
    await link("Compare choices").click();
    const take = page.locator('[data-panel="compare.take"]');
    await take.getByRole("radio", { name: /send them the message now/i }).check();
    await take.getByText("Guidance used").click();
    await take.getByRole("checkbox", { name: /Short review requests/ }).check();
    await expect(take.getByRole("button", { name: "I’m taking this" })).toBeEnabled({ timeout: 120000 });
    await expect(take.getByRole("checkbox", { name: /Short review requests/ })).toBeChecked();
    await capture(page, "guidance", '[data-panel="compare.take"]');
    const commit = page.waitForRequest((r) => r.method() === "POST" && r.url().endsWith("/take"));
    await take.getByRole("button", { name: "I’m taking this" }).click();
    expect((await commit).postDataJSON().methods).toHaveLength(1);
    await take.getByRole("link", { name: "Open Ledger" }).click();
    await expect(page.locator('[data-panel="ledger.forecasts"]')).toContainText(/Maya.*reply within two days/i);
    await capture(page, "policy-ledger", '[data-panel="ledger.forecasts"]');

    await link("Sources").click();
    const updates = page.getByRole("region", { name: "What changed" });
    const record = async (name: string, value: number) => {
      const route = await drop(name, `Packing time: ${value} minutes per crate`);
      await route.selectOption("record");
      await expect(route).toHaveCount(0);
      await link("Today").click();
      await expect(updates).toContainText("→ " + value);
    };
    await record("Tuesday.txt", 25);
    await updates.getByRole("link", { name: "Packing time", exact: true }).click();
    await page.getByText("Review estimate", { exact: true }).click();
    const estimate = page.getByLabel("Best estimate");
    await expect(estimate).toHaveValue("25");
    await capture(page, "number", ".insight");
    await estimate.fill("24");
    await page.getByRole("button", { name: "Save estimate" }).click();
    await expect(page.locator('[data-panel="entity.changes"]')).toContainText("20 → 24");
    await link("Sources").click();
    await record("Wednesday.txt", 39);
    await expect(updates).toContainText("Outside the range");
    await expect(updates).toContainText("24 → 39");
    await capture(page, "exception", ".updates");
    expect(errors).toEqual([]);
  } finally {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      if (e.isDirectory() && e.name.startsWith("rehearsal-demo.")) execFileSync(binary, ["--data", join(dir, e.name), "down"]);
    }
    removeFolder(dir);
  }
});
