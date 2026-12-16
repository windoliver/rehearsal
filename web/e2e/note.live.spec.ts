// Issue 137 on the app's own server: Today drafts the week's status note for someone
// else, grouped by project, each line citing its record, with the rule that orders the
// lines beside it. You edit the draft and copy it; a refresh of the draft keeps your
// edit, and nothing is posted anywhere. The project and the situation are invented, and
// no model is set up.
import { test, expect as check, type Request } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const expect = check.configure({ timeout: 15000 });
test.describe.configure({ timeout: 240_000 });

test("Today drafts the week's status note by project, and you edit and copy it with nothing sent", async ({ page, context }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-note-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(String(error)));
  try {
    cli(["intake"], "A design review.\nthing\nCedar\nwork/project\nA milestone slips\nDesign team\nWill it land on time?\nCalendar\nyes\n");
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);

    // A choice you take on the project this week.
    await page.getByRole("button", { name: "Describe what happened" }).click();
    await page.getByLabel(/in your words/).fill("Check on the Cedar milestone?");
    await page.getByRole("button", { name: "Find people and decisions" }).click();
    await page.getByRole("button", { name: "Confirm and save" }).click();
    await page.getByRole("article").filter({ hasText: "Cedar milestone" }).getByRole("link", { name: "Compare choices" }).click();
    await page.getByRole("button", { name: "I’m taking this" }).first().click();
    await page.locator('[data-panel="compare.take"]').getByRole("link", { name: "Open Ledger" }).click();
    await expect(page.getByRole("heading", { name: "Ledger", level: 1 })).toBeVisible();
    await page.getByRole("link", { name: "Today", exact: true }).first().click();

    // The draft: grouped by project, each line citing its record, the rule beside it.
    const panel = page.locator('[data-panel="today.note"]');
    await expect(panel.getByRole("heading", { name: "Status note" })).toBeVisible();
    await expect(panel).toContainText("the project with the latest record first");
    await expect(panel).toContainText("Nothing is sent.");
    const draft = panel.getByLabel("Draft for someone else");
    await expect(draft).toHaveValue(/^Status, .*\n\nCedar\n- Decided: .*“Check on the Cedar milestone\?”.*\[Source 1\]\n$/s);
    await expect(panel.getByRole("link", { name: /Source 1.*You.*Decision/ })).toHaveAttribute("href", /^\/s\//);
    await expect(draft).not.toHaveValue(/%/);
    await expect(draft).toHaveValue(/\[Source 1\]/, { timeout: 1500 });
    await expect.soft(draft).not.toHaveValue(/[a-f0-9]{64}/i,{timeout:1000});
    const rule = panel.getByText(/the project with the latest record first/);
    await expect.soft(rule).toBeHidden({timeout:1000});
    await panel.getByText("Order and sources",{exact:true}).click({timeout:2000});
    await expect(rule).toBeVisible();
    // #265. The decision is named by its words and day, not by the id of its record.
    const behind = panel.locator("details.src");
    await expect(behind).toContainText(/Source 1 · You · Decision · “Check on the Cedar milestone\?” · \d+ [A-Z][a-z]{2}/);
    await expect(behind).not.toContainText("sit-");

    // Your edit stays when the draft refreshes.
    const edited = (await draft.inputValue()) + "Next week: the design review, with a date.\n";
    await draft.fill(edited);
    const refreshed = page.waitForResponse((r) => new URL(r.url()).pathname === "/view/today/status-note");
    await page.getByRole("button", { name: "Sync now" }).click();
    await refreshed;
    await expect(draft).toHaveValue(edited);

    // Copy: the edited text, and no request that changes anything.
    const sent: Request[] = [];
    page.on("request", (r) => {
      if (r.method() !== "GET") sent.push(r);
    });
    await panel.getByRole("button", { name: "Copy" }).click();
    await expect(panel.getByRole("status")).toHaveText("Copied");
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(edited);
    await panel.getByRole("button", { name: "Back to the draft" }).click();
    await expect(draft).not.toHaveValue(edited);
    expect(sent.map((r) => r.method() + " " + r.url())).toEqual([]);
    expect(errors).toEqual([]);
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true });
  }
});

test("a status note keeps record keys out of the editable draft but retains local citations", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-citations-"));
  const cli = (command: string, input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, command], {
      input, encoding: "utf8",
    });
  try {
    cli("intake", "A design review.\nthing\nCedar\nwork/project\nA milestone slips\nDesign team\nWill it land on time?\nCalendar\nyes\n");
    const key = "ab".repeat(32);
    // The server numbers the citations; the keys behind them stay with the note.
    const note = (text: string, keys: string[]) => ({
      order: "Newest project first",
      limit: 10,
      left_out: 0,
      text,
      sources: keys.map(() => ({ from: "You", source: "Decision", at: "2026-12-14T10:00:00Z" })),
      keys,
    });
    const statusNote = (url: URL) => url.pathname === "/view/today/status-note";
    await page.route(statusNote, (r) => r.fulfill({ json: note("Done [Source 1]\nAgain [Source 1]\n", [key]) }));
    await page.goto(cli("up").match(/Open the screens: (\S+)/)![1]);
    const draft = page.getByLabel("Draft for someone else");
    await expect(draft).toHaveValue("Done [Source 1]\nAgain [Source 1]\n", { timeout: 2600 });
    await page.getByText("Order and sources", { exact: true }).click();
    await expect(page.getByText(key, { exact: true })).toBeVisible();
    await draft.fill("Edited [Source 1]");
    const changed = page.waitForResponse((r) => new URL(r.url()).pathname === "/view/today/status-note");
    await page.route(statusNote, (r) => r.fulfill({ json: note("New [Source 1]\n", ["cd".repeat(32)]) }));
    await page.getByRole("button", { name: "Sync now" }).click();
    await changed;
    await expect(draft).toHaveValue("Edited [Source 1]");
    await expect(page.getByText(key, { exact: true })).toBeVisible({ timeout: 1500 });
  } finally {
    cli("down");
    rmSync(data, { recursive: true, force: true });
  }
});
