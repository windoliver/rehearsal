// Issue 184, on an isolated folder and the real CLI: an agent hands in a project, a team, a
// document and a status, and each waits in World for a yes. All records are invented.
import { expect as check, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";

const expect = check.configure({ timeout: 15_000 });
const repo = join(import.meta.dirname, "../..");

test("Harbor, its team and its status are added only after review", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-things-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(repo, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const at = (n: number) => new Date(Date.now() - n * 3600000).toISOString().slice(0, 19) + "Z";
  const said = [
    "Harbor billing migration moves every invoice to the new ledger.",
    "Harbor billing migration is blocked on the key rotation.",
    "Quay platform team owns the cutover. Plan: https://docs.example.org/cutover-plan",
    "Can the Quay platform team read the Cutover plan at https://docs.example.org/cutover-plan",
  ];
  try {
    cli(["pack", "add", join(repo, "packs/people")]);
    cli(["pack", "add", join(repo, "packs/work")]);
    cli(["scope", "add", "harbor-test"]);
    cli(["scope", "allow", "harbor-test", "person", "maya@example.org"]);
    const { stored } = JSON.parse(cli(["ingest", "--stdin"], JSON.stringify({
      source: "harbor-test", account_id: "sam@example.org",
      records: said.map((body_text, n) => ({
        type: "message", native_id: "msg-" + n, source_ts: at(n + 1), sender_id: "maya@example.org",
        recipients: { to: ["sam@example.org"], cc: [] }, is_from_self: false, channel_id: n < 2 ? "C-harbor" : "C-quay", body_text,
      })),
    })));
    const id = (n: number) => stored.find((r: { native_id: string }) => r.native_id === "msg-" + n).id;
    const cite = (n: number, excerpt: string) => ({ record: id(n), excerpt });
    const file = join(data, "drafts.json");
    const drafts = {
      things: [
        { kind: "project", name: "Harbor billing migration", summary: said[0], identifiers: [{ field: "channel_id", value: "C-harbor" }],
          records: [cite(0, "Harbor billing migration"), cite(1, "Harbor billing migration is blocked")] },
        { kind: "team", name: "Quay platform team", summary: "Quay platform team owns the cutover.",
          records: [cite(2, "Quay platform team"), cite(3, "Quay platform team")] },
        { kind: "document", name: "Cutover plan", summary: "Can the Quay platform team read the Cutover plan",
          identifiers: [{ field: "link_address", value: "https://docs.example.org/cutover-plan" }],
          records: [cite(2, "Plan"), cite(3, "Cutover plan")] },
      ],
      statuses: [{ about: "Harbor billing migration", status: "blocked", ...cite(1, said[1]) }],
    };
    writeFileSync(file, JSON.stringify(drafts));
    expect(JSON.parse(cli(["intake", "draft", file, "--json"]))).toEqual({
      ok: undefined, drafted: ["Harbor billing migration", "Quay platform team", "Cutover plan"],
      statuses: ["harbor-billing-migration · blocked"], skipped: [],
    });
    // The records stay on this machine, so a list for a terminal or an agent has none of their words.
    expect(cli(["intake", "list"])).not.toContain("invoice");

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world", page.url()).href);
    const found = page.locator('[data-panel="world.found"]');
    const fresh = found.getByRole("region", { name: "Not in World yet" });
    const statements = found.getByRole("region", { name: "Statements to confirm" });
    const row = (name: string) => fresh.locator(".prop > div").filter({ has: page.locator("b", { hasText: name }) });
    await expect(row("Harbor billing migration")).toContainText("“" + said[0] + "”");
    await expect(row("Harbor billing migration")).toContainText("2 records · Chat channel C-harbor");
    await expect(row("Quay platform team")).toContainText("team");
    await expect(statements).toHaveCount(0);
    await expect(page.locator('[data-panel="world.graph"]')).not.toContainText("Harbor billing migration");

    await row("Harbor billing migration").getByRole("button", { name: "Look" }).click();
    await expect(row("Harbor billing migration").getByRole("heading", { name: /^Records · / })).toHaveText("Records · 2");
    await row("Harbor billing migration").getByRole("button", { name: "Add" }).click();
    await expect(row("Harbor billing migration")).toHaveCount(0);
    await row("Quay platform team").getByRole("button", { name: "Ignore" }).click();
    await expect(row("Quay platform team")).toHaveCount(0);
    await row("Cutover plan").getByRole("button", { name: "Add" }).click();
    await expect(row("Cutover plan")).toHaveCount(0);

    // Its status shows once it is in World, and is on the card only after a second yes.
    const confirmed = page.getByRole("region", { name: "Confirmed statements" });
    const about = new URL("/world/project/harbor-billing-migration", page.url()).href;
    await expect(statements).toContainText("Harbor billing migration · blocked");
    await expect(statements).toContainText("“" + said[1] + "”");
    await page.goto(about);
    await expect(page.getByRole("region", { name: "Matched in records by" })).toContainText("C-harbor");
    await expect(confirmed).toHaveCount(0);
    await page.goto(new URL("/world", page.url()).href);
    await statements.getByRole("button", { name: "Confirm" }).click();
    await expect(statements).toHaveCount(0);
    await page.goto(about);
    await expect(confirmed).toContainText("Status · blocked");

    // A name like one in World is asked about in place of Add (issue 186).
    const short = { ...drafts.things[0], name: "Harbor billing", identifiers: [] };
    writeFileSync(join(data, "short.json"), JSON.stringify({ things: [short] }));
    cli(["intake", "draft", join(data, "short.json")]);
    await page.goto(new URL("/world", page.url()).href);
    const pair = found.locator(".prop > div").filter({ hasText: "Harbor billing and Harbor billing migration" });
    await expect(pair.getByRole("button")).toHaveText(["Same thing", "Part of", "Different"]);
    await expect(fresh.getByText("Harbor billing", { exact: true })).toHaveCount(0);
    await pair.getByRole("button", { name: "Same thing" }).click();
    await expect(found.getByRole("button", { name: "Undo merge" })).toBeVisible();
    await page.goto(about);
    await expect(confirmed).toContainText("Status · blocked");

    // Neither what was added nor what was ignored is drafted again.
    const again = JSON.parse(cli(["intake", "draft", file, "--json"]));
    expect([again.drafted, again.statuses, again.skipped.length]).toEqual([[], [], 4]);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
