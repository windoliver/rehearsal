// Issues 299 and 300 · what a decision is missing, on Compare, and a hand-in for it. The field example's invented world,
// prepared as `./start field` prepares it and with its seed: the low end of "Hours per
// upload" puts another choice in the lead. No run calls a model.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";

const ROOT = join(import.meta.dirname, "../..");

/** A folder prepared as `./start field` prepares it, with Cedar Ridge's decision raised. */
function field() {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-missing-"));
  const env = { ...process.env, REHEARSAL_EXAMPLE_ROOT: data, REHEARSAL_EXAMPLE_SEED: "3363905197" };
  const run = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { cwd: ROOT, encoding: "utf8", env, input });
  const cli = (...args: string[]) => run(args);
  const open = cli("up").match(/Open the screens: (\S+)/)![1];
  cli("pack", "add", "integrations/examples/fieldsite");
  cli("intake", "import", "integrations/examples/fieldsite-world.json", "--apply", "--json");
  const { described } = JSON.parse(cli("recommend", "Cedar Ridge · Can the survey upload before the relay sleeps?",
    "--about", "cedar-ridge", "--wait", "0", "--json"));
  /** One tool call to `rehearsal mcp`, as an agent makes it. */
  const tool = (name: string, args: object) => {
    const lines = run(["mcp"], [
      { jsonrpc: "2.0", method: "initialize", params: { protocolVersion: "2025-06-18" }, id: 1 },
      { jsonrpc: "2.0", method: "tools/call", params: { name, arguments: args }, id: 2 },
    ].map(r => JSON.stringify(r)).join("\n") + "\n").trim().split("\n");
    return JSON.parse(lines[1]).result;
  };
  const done = () => {
    try { cli("down"); } catch { /* already stopped */ }
    removeFolder(data);
  };
  return { cli, tool, open, described, done };
}

test("Compare lists the estimate that would change the lead, about whom and with what, and keeps a skip", async ({ page }) => {
  test.setTimeout(300_000);
  const { open, described, done } = field();
  try {
    await page.goto(open);
    await page.goto(new URL("/s/" + described, page.url()).href);

    const ranking = page.locator('[data-panel="compare.ranking"]');
    const entry = ranking.locator(".missing-entry").first();
    await expect(entry).toBeVisible({ timeout: 240_000 });
    await expect(entry.locator("b")).toHaveText("Hours per upload · Cedar Ridge");
    await expect(entry.locator(".tag")).toHaveText("Can change the lead");
    await expect(entry).toContainText(/At \d+ hours? instead of 4 hours, “Ask for a signal check and start in one hour” would lead\./);
    await expect(entry).toContainText(/Would settle it: a dated measurement of Hours per upload, from \d+ \w+ to \d+ \w+\./);
    // The sentence's input clause moved into the list: it is not said twice.
    await expect(ranking).not.toContainText("if Hours per upload were");
    // The next step asks for what the first entry needs.
    const basis = page.locator(".explain-comparison");
    await expect(basis.getByRole("link", { name: "Check a measurement" })).toBeVisible();

    await entry.getByRole("button", { name: "Skip this" }).click();
    await expect(entry.locator(".tag")).toHaveText("Skipped");
    await expect(basis.getByRole("link", { name: "Check a measurement" })).toHaveCount(0);
    await page.reload();
    await expect(entry.locator(".tag")).toHaveText("Skipped", { timeout: 30_000 });
    await entry.getByRole("button", { name: "Look for it again" }).click();
    await expect(entry.locator(".tag")).toHaveText("Can change the lead");
    await expect(basis.getByRole("link", { name: "Check a measurement" })).toBeVisible();
  } finally {
    done();
  }
});

// Issue 300 · your agent hands a record in for an entry. The entry waits for your review;
// once you mark Today's update reviewed, the choices play again on the same seed and the
// entry says whether the lead moved.
test("A hand-in for an entry waits for your review on Compare, then says whether the lead moved", async ({ page }) => {
  test.setTimeout(420_000);
  const { cli, tool, open, described, done } = field();
  try {
    await page.goto(open);
    const compare = new URL("/s/" + described, page.url()).href;
    await page.goto(compare);
    const entry = page.locator('[data-panel="compare.ranking"] .missing-entry').first();
    await expect(entry.locator("b")).toHaveText("Hours per upload · Cedar Ridge", { timeout: 240_000 });
    // A fresh folder keeps everything on this machine, so the agent's read counts the entry
    // and holds it back. Sources may leave it here: a label only, no model is called.
    cli("set", "endpoints.default", "main");
    cli("set", "endpoints.work", "main");
    const read = JSON.parse(cli("missing", described, "--json"));
    const id: string = read.decisions[0].entries[0].id;

    cli("set", "handoff.unattended", "on");
    cli("scope", "add", "field-log");
    cli("scope", "allow", "field-log", "all");
    const handed = tool("ingest_records", { source: "field-log", entry: id, records: [{
      type: "document", native_id: "log-1", source_ts: "2026-11-30T10:00:00Z",
      title: "Upload log", body_text: "Cedar Ridge: 4 hours per upload" }] });
    expect(handed.isError, JSON.stringify(handed)).not.toBe(true);
    expect(handed.structuredContent.entry).toBe(id);
    const line = entry.locator(".missing-handed");
    await expect(line).toHaveText("1 record handed in from field-log. Waiting for your review.", { timeout: 30_000 });

    await page.goto(new URL("/", page.url()).href);
    const changes = page.getByRole("region", { name: "What changed" });
    await expect(changes).toContainText("Cedar Ridge", { timeout: 30_000 });
    const more = changes.getByText(/more update/);
    if (await more.isVisible()) await more.click();
    await changes.getByRole("button", { name: "Mark reviewed" }).click();

    await page.goto(compare);
    await expect(line).toHaveText(/^1 record handed in from field-log\. The lead is unchanged: “.+” still leads\.$/, { timeout: 240_000 });
  } finally {
    done();
  }
});
