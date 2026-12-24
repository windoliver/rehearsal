// Connect your sources: on a first run Today tells you how to connect Gmail, step by step,
// names the claude.ai account to use, and says when Gmail is connected. Nothing starts
// Claude until you ask how. The production binary on an empty folder, with the stand-in for
// `claude` (crates/server/tests/fixtures/fake-claude) and its connectors.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";

const ROOT = join(import.meta.dirname, "..", "..");
const FAKE = join(ROOT, "crates/server/tests/fixtures/fake-claude");
const CONNECTORS = "https://claude.ai/customize/connectors";

test("Today's first run tells you how to connect Gmail and says when it is connected", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-connect-"));
  const sources = join(mkdtempSync(join(tmpdir(), "rehearsal-connect-sources-")), "sources.json");
  const env = { ...process.env, REHEARSAL_CLAUDE: FAKE, FAKE_CLAUDE_SOURCES: sources };
  const cli = (args: string[]) => execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", env });
  const outlook = { name: "Work Outlook", status: "connected" };
  writeFileSync(sources, JSON.stringify([outlook]));
  const errors: string[] = [];
  const posts: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("request", (r) => {
    if (r.method() === "POST") posts.push(new URL(r.url()).pathname);
  });
  await page.context().route("**/*", (route) => (new URL(route.request().url()).hostname === "127.0.0.1" ? route.continue() : route.abort()));
  try {
    const link = cli(["up"]).match(/Open the screens: (\S+)/)![1];
    await page.goto(link);
    await page.goto(new URL("/today", page.url()).href);
    const step = page.locator(".first-steps li").first();
    await expect(step.locator("b")).toHaveText("Connect your sources");
    // Opening Today and coming back to it start nothing, and there is one thing to press.
    await expect(step.getByRole("link")).toHaveCount(0);
    const how = step.getByRole("button", { name: "Connect Gmail" });
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.waitForTimeout(500);
    expect(posts).toEqual([]);

    // It opens the steps here, with the account to use named before you leave.
    await how.click();
    await expect(how).toHaveAttribute("aria-expanded", "true");
    const steps = step.getByRole("list", { name: "How to connect Gmail" }).getByRole("listitem");
    await expect(steps).toHaveCount(4);
    await expect(steps.nth(0)).toContainText("Use the account Claude Code uses here: sam@example.com, Cedar Ridge.");
    const connect = steps.nth(0).getByRole("link", { name: "Open claude.ai connectors" });
    await expect(connect).toHaveAttribute("href", CONNECTORS);
    await expect(connect).toHaveAttribute("target", "_blank");
    await expect(steps.nth(1)).toContainText("Choose Gmail, then Connect. The button may say Connect to Claude or Add.");
    await expect(steps.nth(2)).toContainText("Sign in to Google and allow access.");
    await expect(steps.nth(3)).toContainText("Come back to this page. It checks by itself.");
    // A work account can have Gmail turned off, which only its owner can change.
    await expect(step).toContainText("If Gmail shows Request or is not listed, an owner of Cedar Ridge has to turn it on first.");
    // Outlook is connected already, so there is something to begin with before Gmail.
    const begin = "Claude can already read Outlook. To use it now, open Start with an agent and choose Ask Claude here.";
    await expect(step.getByRole("status")).toHaveText(begin);
    expect(posts).toEqual(["/agent/sources"]);
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth), `the steps at ${width}`).toBeLessThanOrEqual(width);
    }
    await page.setViewportSize({ width: 1280, height: 900 });

    // Back without Gmail, as when it was added to another account: Today says so.
    const leave = async () => {
      const opened = page.waitForEvent("popup");
      await connect.click();
      await (await opened).close();
    };
    await leave();
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(step.getByRole("status")).toHaveText("Checked. Gmail is not on sam@example.com, Cedar Ridge yet. " + begin);

    // Gmail added there: Check again finds it, and the page says what comes next.
    writeFileSync(sources, JSON.stringify([
      outlook,
      { name: "claude.ai Gmail", status: "needs-auth", type: "claudeai-proxy", scope: "claudeai", connects: true },
    ]));
    await step.getByRole("button", { name: "Check again" }).click();
    await expect(step.getByRole("status")).toHaveText("Gmail connected. Next, open Start with an agent and choose Ask Claude here.");
    await expect(step.getByRole("list")).toHaveCount(0);
    expect(posts).toEqual(["/agent/sources", "/agent/sources", "/agent/sources"]);
    // Checking sent Claude no message.
    const view = await (await page.request.get(new URL("/view/agent", page.url()).href)).json();
    expect(view.items).toEqual([]);
    expect(errors).toEqual([]);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});

test("the steps can use another Claude account, which signs in beside yours and stays chosen", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-account-"));
  const other = join(mkdtempSync(join(tmpdir(), "rehearsal-account-other-")), "settings");
  const sources = join(mkdtempSync(join(tmpdir(), "rehearsal-account-sources-")), "sources.json");
  const env = { ...process.env, REHEARSAL_CLAUDE: FAKE, REHEARSAL_CLAUDE_OTHER: other, FAKE_CLAUDE_SOURCES: sources };
  const cli = (args: string[]) => execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", env });
  const calendar = { name: "claude.ai Google Calendar", status: "connected", type: "claudeai-proxy", scope: "claudeai" };
  const gmail = { ...calendar, name: "claude.ai Gmail" };
  writeFileSync(sources, JSON.stringify([calendar]));
  // You sign in on the page Claude Code opened: the stand-in waits for this file.
  const signIn = (email: string, orgName: string, plan: string, there: unknown[]) => {
    writeFileSync(join(other, "fake-claude.sources"), JSON.stringify(there));
    writeFileSync(join(data, "agent/chosen"), JSON.stringify({ loggedIn: true, authMethod: "claude.ai", email, orgName, subscriptionType: plan }));
    renameSync(join(data, "agent/chosen"), join(data, "agent/fake-claude.browser"));
  };
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.context().route("**/*", (route) => (new URL(route.request().url()).hostname === "127.0.0.1" ? route.continue() : route.abort()));
  const openToday = async () => {
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/today", page.url()).href);
    await page.locator(".first-steps li").first().getByRole("button", { name: "Connect Gmail" }).click();
  };
  try {
    await openToday();
    const step = page.locator(".first-steps li").first();
    const steps = step.getByRole("list", { name: "How to connect Gmail" }).getByRole("listitem");
    const another = step.getByRole("button", { name: "Use another Claude account" });
    await expect(steps.nth(0)).toContainText("sam@example.com, Cedar Ridge");

    // You can change your mind, and the steps for your account come back.
    await another.click();
    await expect(step.getByRole("status")).toHaveText("Waiting for your sign-in.");
    await expect(step).toContainText("Sign in on the page that opened in your browser. Your browser may already be signed in to claude.ai with a different account: choose the one you want.");
    await step.getByText("No page opened?").click();
    await expect(step.locator("code")).toContainText("claude auth login");
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth), `the sign-in at ${width}`).toBeLessThanOrEqual(width);
    }
    await page.setViewportSize({ width: 1280, height: 900 });
    await step.getByRole("button", { name: "Cancel sign-in" }).click();
    await expect(steps.nth(0)).toContainText("sam@example.com, Cedar Ridge");

    // The browser was signed in to the same account: the page says why nothing changed.
    await another.click();
    await expect(step.getByRole("status")).toHaveText("Waiting for your sign-in.");
    signIn("sam@example.com", "Cedar Ridge", "enterprise", [calendar]);
    await expect(step).toContainText("That signed in to sam@example.com, Cedar Ridge, the account you already use.");

    // Signed in as Kim, the steps name Kim's account, which needs no owner.
    await another.click();
    await expect(step.getByRole("status")).toHaveText("Waiting for your sign-in.");
    signIn("kim@example.com", "kim@example.com's Organization", "max", [calendar]);
    await expect(steps.nth(0)).toContainText("Use the account Claude Code uses here: kim@example.com.");
    await expect(step).not.toContainText("has to turn it on first");
    // The sign-in starts a check of its own. Gmail is added only after it, or it finds Gmail
    // first and there is nothing left to press.
    const again = step.getByRole("button", { name: "Check again" });
    await expect(again).toBeEnabled({ timeout: 20_000 });
    writeFileSync(join(other, "fake-claude.sources"), JSON.stringify([calendar, gmail]));
    await again.click();
    await expect(step.getByRole("status")).toHaveText("Gmail connected. Next, open Start with an agent and choose Ask Claude here.");

    // The choice outlasts a restart.
    cli(["down"]);
    await openToday();
    await expect(step.getByRole("status")).toHaveText("Gmail connected. Next, open Start with an agent and choose Ask Claude here.");

    // The panel says which account it uses and goes back to yours, still signed in.
    await page.getByRole("button", { name: "Claude", exact: true }).click();
    const panel = page.getByRole("complementary", { name: "Claude" });
    await panel.getByText("About this session").click();
    await expect(panel.locator(".agent-more")).toContainText("Claude account: kim@example.com");
    await expect(panel.locator(".agent-more").getByRole("button", { name: "Sign in to a different account" })).toBeVisible();
    await panel.locator(".agent-more").getByRole("button", { name: "Use sam@example.com" }).click();
    await expect(panel.locator(".agent-more")).toContainText("Claude account: sam@example.com, Cedar Ridge");
    await expect(panel.locator(".agent-more").getByRole("button", { name: "Use kim@example.com" })).toBeVisible();

    // Signed out, the page says so instead of listing every source as not added.
    writeFileSync(join(data, "agent/fake-claude.account"), JSON.stringify({ loggedIn: false, authMethod: "none" }));
    await panel.getByRole("button", { name: "Check again" }).click();
    await expect(panel.locator(".agent-sources")).toContainText("Claude Code is signed out, so Claude cannot answer or read a source.", { timeout: 20_000 });
    await expect(panel.getByText("Not added")).toHaveCount(0);
    // Claude Code can name one account while its sign-in is another's: the page does not
    // pass the name off as the account in use.
    writeFileSync(join(data, "agent/fake-claude.account"), JSON.stringify({ loggedIn: true, authMethod: "claude.ai", email: "kim@example.com", orgName: "kim@example.com's Organization", subscriptionType: "enterprise", orgId: "org-kim", storedLoginOrganizationUuid: "org-cedar" }));
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    const unclear = "Claude Code shows the name kim@example.com, but it is signed in to a different account on the Enterprise plan.";
    await expect(panel.locator(".agent-more")).toContainText(unclear, { timeout: 20_000 });
    await panel.getByRole("button", { name: "Connect Gmail" }).click();
    const rows = panel.getByRole("list", { name: "How to connect Gmail" });
    await expect(rows).toContainText(unclear + " Gmail has to be on that account.");
    await expect(panel.locator(".agent-sources")).toContainText("an owner of the organization has to turn it on first");
    writeFileSync(join(data, "agent/fake-claude.account"), JSON.stringify({ loggedIn: false, authMethod: "none" }));
    await panel.getByRole("button", { name: "Check again" }).click();
    await panel.getByRole("button", { name: "Sign in to Claude" }).click();
    await expect(panel.locator(".agent-state")).toHaveText("Waiting for your sign-in");
    signIn("sam@example.com", "Cedar Ridge", "enterprise", [calendar]);
    await expect(panel.locator(".agent-connected")).toHaveText("Connected: Google Calendar", { timeout: 20_000 });
    expect(errors).toEqual([]);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});

test("a hand-off source keeps the Claude account you choose for it and says when that account is signed out", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-handoff-"));
  const other = join(mkdtempSync(join(tmpdir(), "rehearsal-handoff-other-")), "settings");
  const env = { ...process.env, REHEARSAL_CLAUDE: FAKE, REHEARSAL_CLAUDE_OTHER: other };
  const cli = (args: string[]) => execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", env });
  // Kim signed in to the other account earlier, from the panel.
  const signIn = () => writeFileSync(join(other, "account.json"), JSON.stringify({
    loggedIn: true, authMethod: "claude.ai", email: "kim@example.com", orgName: "kim@example.com's Organization", subscriptionType: "max",
  }));
  // Gmail connected on claude.ai with that account, and Rehearsal's plugin installed for it.
  const reaches = (gmail: string) => writeFileSync(join(other, "fake-claude.sources"), JSON.stringify([
    { name: "claude.ai Gmail", scope: "claudeai", status: gmail },
    { name: "plugin:rehearsal:rehearsal", status: "connected" },
  ]));
  mkdirSync(other);
  signIn();
  reaches("needs-auth");
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.context().route("**/*", (route) => (new URL(route.request().url()).hostname === "127.0.0.1" ? route.continue() : route.abort()));
  try {
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/sources", page.url()).href);
    await page.getByLabel("Source type").selectOption("handoff");
    await page.getByRole("button", { name: "Add a source" }).click();
    const account = page.getByLabel("Claude account");
    await expect(account.locator("option")).toHaveText(["sam@example.com, Cedar Ridge", "kim@example.com"]);
    await expect(account).toHaveValue("usual");
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 844 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth), `the form at ${width}`).toBeLessThanOrEqual(width);
    }
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.getByLabel("Source name").fill("letters");
    await page.getByLabel("Account", { exact: true }).fill("kim@example.com");
    await account.selectOption("other");
    await page.getByLabel("Agent read tool").selectOption("Gmail · connected on claude.ai");
    await page.getByRole("button", { name: "Save source" }).click();
    const row = page.getByRole("row").filter({ hasText: "letters" });
    await expect(row).toContainText("Agent sign-in · kim@example.com · local");

    // Set up again, it starts at its own account, not at the panel's.
    await page.getByRole("button", { name: "Add a source" }).click();
    await expect(account).toHaveValue("usual");
    await page.getByLabel("Source name").fill("letters");
    await expect(account).toHaveValue("other");
    await page.getByRole("button", { name: "Cancel" }).click();

    await row.getByRole("button", { name: "Turn on" }).click();
    await expect(row.getByRole("button", { name: "Turn off" })).toBeVisible();
    rmSync(join(other, "account.json"));
    const sync = page.getByRole("button", { name: "Sync now" });
    await sync.click();
    const out = "Claude Code is signed out of kim@example.com. Sign in to it in the Claude panel, then choose Sync now.";
    await expect(row).toContainText(out);
    signIn();
    await sync.click();
    await expect(row).toContainText("Gmail is not connected on claude.ai for kim@example.com. Connect it there, then choose Sync now.");
    reaches("connected");
    await sync.click();
    await expect(row).not.toContainText("Gmail is not connected");
    const read = readFileSync(join(data, "fake-claude.sync"), "utf8").trim().split("\n").map((l) => JSON.parse(l));
    expect(read.map((r) => [r.source, r.config, r.said])).toEqual([["letters", other, "/rehearsal:sync"]]);
    expect(errors).toEqual([]);
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
