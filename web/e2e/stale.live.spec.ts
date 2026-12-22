// Knowledge left untouched: World lists what has had nothing open and no record for 180
// days, and offers to forget each one. Forgetting is the Entity card's erase, so it asks
// twice and shows what will go; nothing goes on the first yes. The production binary on a
// fresh folder of invented people and records.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { everyJobRan, removeFolder } from "./folder";

const ROOT = join(import.meta.dirname, "..", "..");
const DAY = 86_400_000;

test("World lists what is untouched for 180 days and forgets one only on the second yes", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-stale-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  // The terminal's answer counts what it keeps on this machine without naming it.
  const matched = (days: number): number => JSON.parse(cli(["map", "quiet", "--days", String(days), "--json"])).matched;
  const at = (days: number) => new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z";
  // Ana's last record is 200 days old, Ben's 100 and Cy's 2: Ana is untouched, Ben is only
  // quiet, and Cy is active.
  const people = [["ana", "Ana Reyes", 200], ["ben", "Ben Okafor", 100], ["cy", "Cy Lindqvist", 2]] as const;
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.route("**/*", (route) => (new URL(route.request().url()).hostname === "127.0.0.1" ? route.continue() : route.abort()));
  try {
    mkdirSync(join(data, "kinds"));
    for (const [id, name] of people)
      writeFileSync(join(data, "kinds", id + ".yaml"),
        `name: ${name}\nentity:\n  id: ${id}\n  kind: people/person\n  keys:\n    email: ${id}@example.org\n  stated: {}\n`);
    cli(["scope", "add", "demo-mail"]);
    for (const [id] of people) cli(["scope", "allow", "demo-mail", "person", id + "@example.org"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: people.map(([id, , days]) => ({
        type: "message", native_id: id, source_ts: at(days), thread_id: id, sender_id: id + "@example.org",
        subject: "Note from " + id, body_text: "A short note.", recipients: { to: ["sam@example.com"], cc: [] }, is_from_self: false,
      })),
    }));

    const link = cli(["up"]).match(/Open the screens: (\S+)/)![1];
    await everyJobRan(() => cli(["status"]));
    await page.goto(link);
    await page.goto(new URL("/world", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    await expect(map).toContainText("2 quiet hidden");
    await map.getByRole("link", { name: "Untouched for 180 days" }).click();

    const answer = map.getByRole("group", { name: "Answer" });
    await expect(answer).toContainText("Nothing open and no record in 180 days");
    await expect(answer).toContainText("1 matched");
    await expect(answer.getByRole("link", { name: "Ana Reyes" })).toBeVisible();
    await expect(answer).not.toContainText("Ben Okafor");
    await expect(answer).not.toContainText("Cy Lindqvist");

    // The first yes shows what will go. Keep leaves her, and the safe answer has the focus.
    const forget = answer.getByRole("button", { name: "Forget Ana Reyes" });
    await forget.click();
    const ask = page.getByRole("alertdialog");
    await expect(ask).toContainText("This erases Ana Reyes from every copy, with no way back");
    await expect(ask.getByRole("listitem").first()).toHaveText(/^1 record: their text/);
    await expect(ask.getByRole("button", { name: "Keep everything" })).toBeFocused();
    await ask.getByRole("button", { name: "Keep everything" }).click();
    await expect(ask).toHaveCount(0);
    await expect(forget).toBeFocused();
    expect(matched(180)).toBe(1);

    // The second yes erases her, and she leaves the list.
    await forget.click();
    await ask.getByRole("button", { name: "Forget Ana Reyes for good" }).click();
    // The receipt says what went, then names your own rule, which stays, and how to remove it.
    const receipt = answer.getByRole("status");
    await expect(receipt).toContainText("Erased 1 record. Deleted kinds/ana.yaml. Checked: nothing else of it is left in the data folder.");
    await expect(receipt).toContainText("You still let demo-mail read ana@example.org. To stop that: rehearsal scope remove demo-mail allow person ana@example.org");
    await expect(receipt).not.toContainText("privacy_rules");
    await expect(answer).toContainText("0 matched");
    await expect(answer).not.toContainText("days 180");
    await expect(answer.getByRole("button", { name: /^Forget / })).toHaveCount(0);
    // Nothing matched, so the map opens on no one.
    await expect(map.locator(".km-open")).toHaveCount(0);
    // Ben, quiet for 100 days, stays.
    expect([matched(180), matched(60)]).toEqual([0, 1]);
    expect(errors).toEqual([]);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
