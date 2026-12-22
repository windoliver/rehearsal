// Issue 329. Rehearse and the saved conversation name a person by the name on their card,
// not by its identifier. The production binary on a fresh folder of invented records.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("Rehearse and its saved conversation use the name on Noor Haddad's card", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-names-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const who = "noor@example.org";
  const asked = "Can you check the Harbor rollback plan before Thursday?";
  const title = page.getByRole("heading", { level: 1 });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const chat = page.locator('[data-panel="rehearse.chat"]');
  const named = async () => {
    await expect(title).toHaveText("Rehearse · Noor Haddad");
    await expect(button("Talk to Noor Haddad")).toBeVisible();
    await expect(page.getByRole("figure", { name: /^Answering Noor Haddad/ })).toBeVisible();
    await button("Ask about Noor Haddad").click();
    await expect(chat.getByRole("heading", { name: /^Ask about Noor Haddad/ })).toBeVisible();
    await button("Talk to Noor Haddad").click();
    await expect(page.locator("main")).not.toContainText(/noor-haddad/i);
  };
  try {
    cli(["scope", "add", "chat"]);
    cli(["scope", "allow", "chat", "all"]);
    cli(["intake"], ["Noor reviews plans.", "person", "Noor Haddad", "I asked for dates.", "When asked for dates",
      "Sent two options", who, "chat", "yes", ""].join("\n"));
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "chat", account_id: "sam@example.com",
      records: [{
        type: "message", native_id: "a", thread_id: "a", sender_id: who, body_text: asked,
        source_ts: new Date(Date.now() - 60_000).toISOString().slice(0, 19) + "Z",
        recipients: { to: ["sam@example.com"] },
      }],
    }));
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    const row = page.locator("#my-actions li").filter({ hasText: asked });
    await expect(row).toHaveCount(1, { timeout: 30_000 });

    // Until the card is read, the title names no one.
    let release = () => {};
    const held = new Promise<void>((resolve) => { release = resolve; });
    await page.route("**/view/rehearse/**", async (route) => { await held; await route.continue(); });
    await row.getByRole("link", { name: "Rehearse a reply" }).click();
    await expect(page).toHaveURL((url) => url.pathname === "/chat/noor-haddad");
    await expect(title).toHaveText("Rehearse");
    release();
    await named();

    // Saved, and opened again from its link.
    await page.getByLabel("Your draft").fill("I will check it on Wednesday morning.");
    await button("Practise draft").click();
    await expect(page).toHaveURL((url) => url.searchParams.has("id"), { timeout: 30_000 });
    await page.reload();
    await named();

    await page.getByRole("link", { name: "Open in Runs" }).click();
    const saved = page.locator('[data-panel="runs.run"]');
    await expect(saved.getByRole("heading", { name: "Saved rehearsal" })).toBeVisible();
    await expect(saved).toContainText("Noor Haddad");
    await expect(page.locator("main")).not.toContainText(/noor-haddad/i);
  } finally {
    await page.close();
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 5 });
  }
});
