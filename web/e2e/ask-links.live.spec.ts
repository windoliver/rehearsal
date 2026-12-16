// Issue 270. An open ask on Today leads to the person's card at that ask, and an ask you owe
// leads to Rehearse with the ask quoted as what you are answering. Nothing is ticked by
// hand. The production binary on a fresh folder of invented records.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("an ask you owe opens Tomas's card at that ask, and Rehearse answering it", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-ask-links-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const who = "tomas@example.org";
  const asked = "Can you check the Harbor rollback plan before Thursday?";
  try {
    cli(["scope", "add", "chat"]);
    cli(["scope", "allow", "chat", "all"]);
    // A hosted endpoint, so the terminal lists the items, not only a count (issue 263).
    cli(["set", "endpoints.default", "hosted"]);
    cli(["intake"], ["Tomas reviews plans.", "person", "Tomas", "I asked for dates.", "When asked for dates",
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
    const [item] = JSON.parse(cli(["items", "--json"])).you_owe as { id: string; to: { entity: string } }[];
    const tomas = item.to.entity;
    // Sentence 3: still nothing to tick.
    await expect(row.getByRole("button")).toHaveCount(0);
    await expect(row.getByRole("checkbox")).toHaveCount(0);

    // Sentences 1 and 4: the row for Tomas opens his card at that ask.
    await row.getByRole("link", { name: "Tomas", exact: true }).click();
    await expect(page).toHaveURL((url) => url.pathname === "/world" && url.searchParams.get("focus") === tomas &&
      url.searchParams.get("item") === item.id);
    const detail = page.getByRole("region", { name: "Knowledge map" }).getByRole("region", { name: "Selected context" });
    await expect(detail).toContainText("You owe", { timeout: 60_000 });
    await expect(detail.locator("blockquote")).toHaveText(asked);

    // Sentences 2 and 4: one link opens Rehearse for Tomas, with the ask quoted.
    await page.goBack();
    await row.getByRole("link", { name: "Rehearse a reply" }).click();
    await expect(page).toHaveURL((url) => url.pathname === "/chat/" + tomas && url.searchParams.get("ask") === item.id);
    const answering = page.getByRole("figure", { name: /^Answering Tomas/ });
    await expect(answering.locator("blockquote")).toHaveText(asked);
    // It stays with the rehearsal once the first turn saves it.
    await page.getByLabel("Your draft").fill("I will check it on Wednesday morning.");
    await page.getByRole("button", { name: "Practise draft" }).click();
    await expect(page).toHaveURL((url) => url.searchParams.has("id"), { timeout: 30_000 });
    await page.reload();
    await expect(page.getByRole("figure", { name: /^Answering Tomas/ }).locator("blockquote")).toHaveText(asked);

    // The row is unchanged: an ask closes when a record answers it, not by a click.
    await page.goto(new URL("/", page.url()).href);
    await expect(row).toHaveCount(1);
  } finally {
    await page.close();
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 5 });
  }
});
