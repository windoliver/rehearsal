// #188. The CLI and an already open Today share one server and its real event stream.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";

test("one pass brings a burst of handed-in asks to items and Today within five seconds", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-asks-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], {
      encoding: "utf8", input,
      // The Claude panel opens at the end. It never starts the one installed here.
      env: { ...process.env, REHEARSAL_CLAUDE: join(import.meta.dirname, "../../crates/server/tests/fixtures/fake-claude") },
    });
  const who = "tomas@example.org";
  const message = (id: string, body_text: string, sender_id = who) => ({
    type: "message", native_id: id, thread_id: id, sender_id, body_text,
    source_ts: new Date(Date.now() - 60_000).toISOString().slice(0, 19) + "Z",
    recipients: { to: ["sam@example.com"] },
  });
  const ingest = (...records: object[]) =>
    JSON.parse(cli(["ingest", "--stdin"], JSON.stringify({ source: "chat", account_id: "sam@example.com", records })));
  const first = message("a", "Can you check the Harbor rollback plan before Thursday?");
  const second = message("b", "Could you send me the Cedar survey?");
  try {
    cli(["scope", "add", "chat"]);
    cli(["scope", "allow", "chat", "all"]);
    // A hosted endpoint, so the terminal lists the items, not only a count (issue 263).
    cli(["set", "endpoints.default", "hosted"]);
    cli(["intake"], ["Tomas reviews plans.", "person", "Tomas", "I asked for dates.", "When asked for dates",
      "Sent two options", who, "chat", "yes", ""].join("\n"));

    // Observe the screen's own EventSource, including passes that raise no situation.
    const network = await page.context().newCDPSession(page);
    await network.send("Network.enable");
    const changes: string[] = [];
    let connected = false;
    network.on("Network.eventSourceMessageReceived", ({ eventName, data }) => {
      if (eventName === "hello") connected = true;
      if (eventName === "situations") changes.push(data);
    });
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await expect.poll(() => connected).toBe(true);
    // Delivery also reads asks on the first scheduler tick. Let that tick finish.
    await expect.poll(() => cli(["status"]), { timeout: 30_000 }).toMatch(/deliver .*last run/);
    const main = page.locator("main");
    await expect(main).toContainText("0 open action items");
    ingest(first, message("other", "Can you collect the notes?", "unknown@example.org"));
    const deadline = Date.now() + 5_000;
    await expect(main).toContainText("1 record waiting to be read");
    await expect(main).not.toContainText(/Last (read|sync)/);
    expect(ingest(first, second).counts.unchanged).toBe(1);
    await expect(main).toContainText("2 records waiting to be read");
    await expect(main).toContainText("next scheduled run");
    await expect(page.locator("#my-actions")).toContainText(first.body_text);
    await expect(page.locator("#my-actions")).toContainText(second.body_text);
    await expect(main).not.toContainText("waiting to be read");
    await expect(main).toContainText("Last read from chat just now.");
    const items = JSON.parse(cli(["items", "--json"])).you_owe;
    expect(items.map((i: { sentence: string }) => i.sentence).sort()).toEqual([first.body_text, second.body_text]);
    expect(Date.now()).toBeLessThanOrEqual(deadline);
    // Let a mistakenly independent timer on the second hand-off fire, too.
    await page.waitForTimeout(Math.max(0, deadline - Date.now()));
    expect(changes).toHaveLength(1);
    expect(JSON.parse(changes[0])).toMatchObject({ records: 2, model_reads: "next_scheduled_run" });
    expect(changes[0]).not.toMatch(/Harbor|Cedar|example\.org/);

    // Only an agent reads this source, so Sync now writes the request for Claude and leaves
    // the sending to you.
    await page.getByRole("button", { name: "Sync now" }).click();
    const panel = page.locator("#agent");
    await expect(panel.locator("textarea")).toHaveValue(/^Read what is new in chat with my connectors/);
    await expect(panel).toContainText("It goes to Claude when you press Send.");
    await expect(panel.locator('[data-who="you"]')).toHaveCount(0);
    // Sources says the same, and does not ask twice.
    await page.getByRole("link", { name: "Sources" }).first().click();
    await page.locator("main").getByRole("button", { name: "Sync now" }).first().click();
    await expect(page.locator("main")).toContainText("Claude reads chat for the app. Press Send in its panel");
    await expect(panel.locator("textarea")).toHaveValue(/^(?!.*Read what .*Read what )Read what is new in chat/s);
  } finally {
    await page.close();
    cli(["down"]);
    removeFolder(data);
  }
});
