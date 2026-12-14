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
    await page.getByRole("button", { name: "Describe a situation" }).click();
    await page.getByLabel(/in your words/).fill("Check on the Cedar milestone?");
    await page.getByRole("button", { name: "Sort it" }).click();
    await page.getByRole("button", { name: "Confirm and save" }).click();
    await page.getByRole("article").filter({ hasText: "Cedar milestone" }).getByRole("link", { name: "Compare choices" }).click();
    await page.getByRole("button", { name: "I’m taking this" }).first().click();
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

    // Your edit stays when the draft refreshes.
    const edited = (await draft.inputValue()) + "Next week: the design review, with a date.\n";
    await draft.fill(edited);
    const refreshed = page.waitForResponse((r) => new URL(r.url()).pathname === "/status-note");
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
