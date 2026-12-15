// Issue 183, on an isolated folder and the real CLI. All records are invented.
import { expect as check, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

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
          organiser: sender, title: title + " sync", attendees: ["sam@example.org"],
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
    await expect(detail).toContainText("0 records");
    expect(map("quiet")).toBe(1);
    expect(note()[0]).toMatchObject({ name: "Other", lines: [{ part: "next" }] });
    const found = page.locator('[data-panel="world.found"] .prop > div');
    for (const [words, count] of [[/5 messages.*C-harbor/, 5], [/3 meetings.*Harbor billing migration sync/, 3]] as const) {
      const row = found.filter({ hasText: words });
      await expect(row).toContainText(title);
      await row.getByRole("button", { name: "Look" }).click();
      await expect(row.getByRole("heading", { name: /^Records · / })).toHaveText("Records · " + count);
      await row.getByRole("button", { name: "Add" }).click();
      await expect(row).toHaveCount(0);
    }
    await expect(detail).toContainText("8 records");
    await expect(detail).toContainText("8 records in 30 days");
    expect(map("quiet")).toBe(0);
    expect(map("top", "--state", "active")).toBe(1);
    expect(note()[0]).toMatchObject({ name: title, lines: [{ part: "next" }] });
    await detail.getByRole("link", { name: /Open .*card/ }).click();
    const identifiers = page.getByRole("region", { name: "Record identifiers" });
    await expect(identifiers).toContainText("harbor-test");
    await expect(identifiers).toContainText("sam@example.org");
    await identifiers.getByRole("button", { name: "Remove C-harbor" }).click();
    await expect(identifiers).not.toContainText("C-harbor");
    await page.goto(world);
    await expect(detail).toContainText("3 records");
    expect(note()[0].name).toBe("Other");

    // A manually stated thread works even when it has a single message.
    await page.getByRole("button", { name: "Add something" }).click();
    const interview = page.locator('[data-panel="world.intake"]');
    await interview.getByLabel("What are you adding?").selectOption("identifier");
    await interview.getByLabel("Which entity?").selectOption("harbor-billing-migration");
    await interview.getByLabel("Which record field?").selectOption("thread_id");
    await interview.getByLabel("What is its exact value?").fill("task-0");
    await interview.getByLabel("What is the source of this identifier?").fill("Invoice register");
    await interview.getByRole("button", { name: "Save draft" }).click();
    await expect(interview).toContainText("Invoice register");
    await expect(detail).toContainText("3 records");
    await interview.getByRole("button", { name: "Confirm" }).click();
    await expect(detail).toContainText("4 records");
    expect(note()[0].name).toBe(title);
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true });
  }
});
