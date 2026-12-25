// Issue 183, on an isolated folder and the real CLI. All records are invented.
import { expect as check, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";

const expect = check.configure({ timeout: 15_000 });

test("Harbor gets its messages, meetings and note lines only after review", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-identifiers-"));
  const cli = (args: string[], input?: string) => execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"),
    ["--data", data, ...args], { encoding: "utf8", input });
  const map = (...args: string[]) => JSON.parse(cli(["map", ...args, "--kind", "project", "--json"])).matched;
  const note = () => JSON.parse(cli(["note", "--json"])).groups;
  const title = "Harbor billing migration";
  const sender = "maya@example.org";
  const at = (n: number) => new Date(Date.now() - n * 3600000).toISOString().slice(0, 19) + "Z";
  try {
    cli(["scope", "add", "harbor-test"]);
    cli(["scope", "allow", "harbor-test", "person", sender]);
    // A hosted endpoint, so the terminal's note shows its lines, not only a count (issue 263).
    cli(["set", "endpoints.default", "hosted"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "harbor-test", account_id: "sam@example.org",
      records: [
        ...Array.from({ length: 5 }, (_, n) => ({
          type: "message", native_id: "msg-" + n, source_ts: at(n + 1), thread_id: "task-" + n,
          sender_id: sender, recipients: { to: ["sam@example.org"], cc: [] }, is_from_self: false,
          channel_id: "C-harbor", body_text: n ? "Migration update " + n : "Could you send me the billing report?",
        })),
        ...Array.from({ length: 3 }, (_, n) => ({
          type: "event", native_id: "meeting-" + n, source_ts: at(24 * (n + 1)), start: at(24 * (n + 1)),
          organiser: sender, title: "Harbor crew sync", attendees: ["sam@example.org", "dan@example.org", "lee@example.org"],
        })),
      ],
    }));
    cli(["intake"], ["Maya checks the bill.", "person", "Maya", "I sent Maya a bill.", "When a bill arrived",
      "Replied that afternoon", sender, "harbor-test", "yes", ""].join("\n"));
    cli(["intake"], ["A billing change.", "thing", title, "work/project", "A release", "Review", "Will it ship?", "Plan", "yes", ""].join("\n"));
    cli(["recommend", "Should I ask Maya to review the invoice?", "--about", "maya", "--wait", "0"]);
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    const world = new URL("/world?focus=harbor-billing-migration", page.url()).href;
    await page.goto(world);
    const detail = page.getByRole("region", { name: "Selected context" });
    // It has no record yet, and it was added just now (#169).
    await expect(detail).toContainText("No record yet");
    expect(map("quiet")).toBe(0);
    expect(note()[0]).toMatchObject({ name: "Other", lines: [{ part: "next" }] });
    const found = page.locator('[data-panel="world.found"] .identifier-review');
    for (const [label, count] of [["Chat channel · C-harbor", 5], ["Meeting series · Harbor crew sync", 3]] as const) {
      const row = found.filter({ hasText: label });
      await expect(row).toContainText(count + " records");
      await row.getByRole("button", { name: "Look" }).click({ timeout: 15_000 });
      await expect(row.getByRole("heading", { name: /^Records · / })).toHaveText("Records · " + count);
      await expect(detail).toContainText(count === 5 ? "No record yet" : "5 records");
      await row.getByRole("combobox").selectOption("harbor-billing-migration");
      await row.getByRole("button", { name: /^Confirm (chat channel|meeting series)$/ }).click();
      await expect(row).toHaveCount(0);
    }
    await expect(detail).toContainText("8 records");
    await expect(detail).toContainText("8 records in 30 days");
    expect(map("quiet")).toBe(0);
    expect(map("top", "--state", "active")).toBe(1);
    expect(note()[0]).toMatchObject({ name: title, lines: [{ part: "next" }] });
    await detail.getByRole("link", { name: /Open .*card/ }).click();
    const identifiers = page.getByRole("region", { name: "Matched in records by" });
    await expect(identifiers).toContainText("harbor-test");
    await expect(identifiers).toContainText("sam@example.org");
    await identifiers.getByRole("button", { name: "Remove C-harbor" }).click();
    await expect(identifiers).not.toContainText("C-harbor");
    await page.goto(world);
    await expect(detail).toContainText("3 records");
    expect(note()[0].name).toBe("Other");

    // A manually stated thread works even when it has a single message.
    await detail.getByRole("link", { name: /Open .*card/ }).click();
    await identifiers.getByRole("button", { name: "Add a thread, channel or file name" }).click();
    await identifiers.getByLabel("Matched by").selectOption("thread_id");
    await identifiers.getByLabel("Exact value").fill("task-0");
    await identifiers.getByLabel("Seen in").fill("harbor-test");
    await identifiers.getByLabel("Source account").fill("sam@example.org");
    await identifiers.getByRole("button", { name: "Confirm", exact: true }).click();
    await expect(identifiers).toContainText("task-0");
    await page.goto(world);
    await expect(detail).toContainText("4 records");
    expect(note()[0].name).toBe(title);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
