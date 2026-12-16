// #261. Asks are read only from people you confirmed. While people your records name wait
// for review, Today's action items say how many, and that their asks are not listed yet.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("action items say how many people wait for review until each is confirmed or ignored", async ({ page }) => {
  test.setTimeout(120_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-unconfirmed-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const you = "sam@example.com", maya = "maya@example.org", tomas = "tomas@example.org", ann = "ann@example.org";
  const ask = "Can you check the Harbor rollback plan before Thursday?";
  const at = (n: number) => new Date(Date.now() - 3_600_000 + n * 60_000).toISOString().slice(0, 19) + "Z";
  const message = (n: number, sender_id: string, body_text: string) => ({
    type: "message", native_id: String(n), thread_id: "t" + n, source_ts: at(n), sender_id, body_text,
    recipients: { to: [you] },
  });
  try {
    cli(["scope", "add", "chat"]);
    cli(["scope", "allow", "chat", "all"]);
    cli(["ingest", "--stdin"], JSON.stringify({ source: "chat", account_id: you, records: [
      message(1, maya, "The venue is booked."), message(2, maya, "Menu attached."),
      message(3, tomas, ask), message(4, tomas, "Thanks for the notes."),
      message(5, ann, "The survey is out."), message(6, ann, "Results next week."),
    ] }));
    const drafts: { id: string; name: string }[] = JSON.parse(cli(["intake", "list", "--json"]));
    cli(["intake", "confirm", drafts.find((d) => d.name === maya)!.id]);

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    const actions = page.locator('[data-panel="today.actions"]');
    const line = actions.getByRole("note");
    await expect(line).toHaveText("2 people in your records are not confirmed. Asks from them are not listed yet. Review in World");
    await expect(actions).not.toContainText(ask);

    await line.getByRole("link", { name: "Review in World" }).click();
    await expect(page).toHaveURL(/\/world$/);
    const found = page.locator('[data-panel="world.found"]');
    await found.getByRole("button", { name: "Add all", exact: true }).click();
    await found.getByRole("button", { name: "Confirm add", exact: true }).click();
    await expect(found.getByRole("button", { name: "Add", exact: true })).toHaveCount(0);

    await page.goto(new URL("/today", page.url()).href);
    await expect(page.locator("#my-actions")).toContainText(ask, { timeout: 15_000 });
    await expect(actions).not.toContainText("not confirmed");
    await expect(line).toHaveCount(0);
  } finally {
    await page.close();
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 5 });
  }
});
