// Package 6.3 (issue 34), end to end on the production binary, `target/debug/rehearsal`:
// Sources · Where data lives exports, takes a snapshot and deletes everything from the
// screen, and the Entity card's "Forget this person" erases a person. Each erasure asks
// twice and shows what will go. Each test starts its own server with `up` on a fresh
// data folder, which it encrypts with a key kept as a file in a scratch folder
// (`$REHEARSAL_KEYCHAIN`, set in playwright.live.config.ts): nothing touches this
// computer's keychain. Every name and message is invented.
import { test as base, expect, type Page } from "@playwright/test";
import { execFile } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { everyJobRan, removeFolder } from "./folder";

const run = promisify(execFile);
const ROOT = join(import.meta.dirname, "..", "..");
const BINARY = join(ROOT, "target", "debug", "rehearsal");

type Up = { link: string; origin: string; data: string; status: () => Promise<string> };

const test = base.extend<{ up: Up; guard: void }>({
  up: async ({}, use) => {
    if (!existsSync(BINARY)) throw new Error("build the binary first: cargo build -p cli");
    const dir = mkdtempSync(join(tmpdir(), "rehearsal-privacy-"));
    const data = join(dir, "data");
    // Maya, as a person file the next sync reads: her email is how her messages reach her.
    mkdirSync(join(data, "kinds"), { recursive: true });
    writeFileSync(
      join(data, "kinds", "maya.yaml"),
      "name: Maya Ostrander\nentity:\n  id: maya\n  kind: people/person\n  keys:\n    email: maya@example.org\n  stated: {}\n",
    );
    const rehearsal = (...args: string[]) => run(BINARY, ["--data", data, ...args], { timeout: 90_000 });
    try {
      const { stdout } = await rehearsal("up");
      const link = stdout
        .split("\n")
        .find((l) => l.startsWith("Open the screens: "))
        ?.slice("Open the screens: ".length);
      if (!link) throw new Error(`rehearsal up printed no link: ${stdout}`);
      await use({ link, origin: new URL(link).origin, data, status: async () => (await rehearsal("status")).stdout });
    } finally {
      await rehearsal("down").catch(() => undefined);
      removeFolder(dir);
    }
  },
  baseURL: async ({ up }, use) => use(up.origin),
  // Nothing leaves 127.0.0.1, and nothing errs in the page.
  guard: [
    async ({ page }, use) => {
      const offsite: string[] = [];
      const errors: string[] = [];
      await page.route("**/*", (route) => {
        const at = new URL(route.request().url());
        if (at.hostname === "127.0.0.1") return route.continue();
        offsite.push(at.href);
        return route.abort("internetdisconnected");
      });
      page.on("pageerror", (e) => errors.push(String(e)));
      await use();
      expect(offsite, "requests that left 127.0.0.1").toEqual([]);
      expect(errors, "errors in the page").toEqual([]);
    },
    { auto: true },
  ],
});

async function shots(page: Page, panel: string, name: string) {
  if (!process.env.PRIVACY_SHOTS) return;
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.evaluate(() => document.fonts.ready);
    await page.locator(panel).screenshot({
      path: join(import.meta.dirname, "..", "shots", "live", `privacy-${name}-${scheme}.png`),
      animations: "disabled",
    });
  }
  await page.emulateMedia({ colorScheme: "light" });
}

/** Two messages from Maya and one from Pat, pushed as an agent pushes a page. */
async function seed(page: Page) {
  for (const change of [
    { action: "add", source: "chat" },
    { action: "allow", source: "chat", on: "all" },
  ]) {
    const res = await page.request.post("/scope", { data: change });
    expect(res.ok(), await res.text()).toBe(true);
  }
  const res = await page.request.post("/ingest", {
    data: {
      source: "chat",
      account_id: "sam@example.com",
      records: [
        ["1", "maya@example.org", "The greenhouse vents stick whenever the north wind picks up."],
        ["2", "maya@example.org", "Order the brass hinges before the winter catalogue closes."],
        ["3", "pat@example.net", "The ferry timetable changes on the first of the month."],
      ].map(([native_id, sender_id, body_text], i) => ({
        type: "message",
        native_id,
        source_ts: `2026-12-06T09:0${i}:00Z`,
        thread_id: "t",
        sender_id,
        recipients: { to: ["sam@example.com"], cc: [] },
        body_text,
      })),
    },
  });
  expect(res.ok(), await res.text()).toBe(true);
  // The sync reads kinds/maya.yaml.
  const synced = await page.request.post("/sync", { data: {} });
  expect(synced.ok(), await synced.text()).toBe(true);
}

test("Forget this person asks twice, shows what will go, and erases only on the second yes", async ({ page, up }) => {
  test.setTimeout(180_000);
  await page.goto(up.link);
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
  await seed(page);
  await everyJobRan(up.status);

  await page.goto("/world/person/maya");
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
  await page.getByText("Manage card", { exact: true }).click();
  const forget = page.getByRole("button", { name: "Forget this person" });
  await forget.click();
  const ask = page.getByRole("alertdialog");
  await expect(ask).toContainText("This erases Maya Ostrander");
  await expect(ask.getByRole("listitem").first()).toHaveText(/^2 records: their text/);
  await expect(ask.getByRole("button", { name: "Keep everything" })).toBeFocused();
  await shots(page, "main", "forget-asked");

  // Keep: nothing goes, and the first ask can be made again.
  await ask.getByRole("button", { name: "Keep everything" }).click();
  await expect(ask).toHaveCount(0);
  await expect(forget).toBeFocused();
  await forget.click();
  await expect(ask.getByRole("listitem").first()).toHaveText(/^2 records/);

  // For good: erased, and the server checked nothing of hers is left. An erase rewrites
  // each snapshot and reads the whole folder back, seconds of disk work on a busy Mac.
  await ask.getByRole("button", { name: /^Forget .* for good$/ }).click();
  await expect(page.getByRole("status")).toContainText("Erased 2 records", { timeout: 60_000 });
  await expect(page.getByRole("status")).toContainText("Checked: nothing of it is left");
  await expect(ask).toHaveCount(0);
  // Her card is gone, which is no error: the page says so and leads on.
  await expect(page.getByText("This card was erased.")).toBeVisible();
  await expect(page.locator("main")).not.toContainText("Could not load");
  await expect(page.getByRole("link", { name: "Open World" })).toBeVisible();

  // Asked again, she is no one the app knows.
  const again = await page.request.post("/privacy/forget/plan", { data: { person: "maya" } });
  expect(again.status()).toBe(400);
  expect((await again.json()).error).toContain("No one by that name or id");
});

test("a second yes with a stale plan erases nothing", async ({ page, up }) => {
  await page.goto(up.link);
  await seed(page);
  const plan = await (await page.request.post("/privacy/forget/plan", { data: { person: "maya" } })).json();
  const res = await page.request.post("/privacy/forget", { data: { person: "maya", token: plan.token.replace(/.$/, (c: string) => (c === "0" ? "1" : "0")) } });
  expect(res.status()).toBe(400);
  expect((await res.json()).error).toContain("Nothing was erased");
  const still = await (await page.request.post("/privacy/forget/plan", { data: { person: "maya" } })).json();
  expect(still.empty).toBe(false);
});

test("Where data lives exports, takes a snapshot, and deletes everything on the second yes", async ({ page, up }) => {
  await page.goto(up.link);
  await page.goto("/sources");
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
  await page.getByText("Automated senders, storage, privacy and local model").click();
  const home = page.locator('[data-panel="sources.home"]');
  await expect(home).toContainText("encrypted");
  await expect(home).not.toContainText("not encrypted");

  await home.getByRole("button", { name: "Export everything" }).click();
  await expect(home.getByRole("status")).toContainText("Exported to");
  // The export is listed, as yours to delete; the panel reads again by itself.
  await expect(home).toContainText("yours to delete");

  await home.getByRole("button", { name: "Take a snapshot" }).click();
  await expect(home.getByRole("status")).toContainText("Snapshot taken: snapshots/");
  await shots(page, '[data-panel="sources.home"]', "home");

  const del = home.getByRole("button", { name: "Delete everything" });
  await del.click();
  const ask = home.getByRole("alertdialog");
  await expect(ask).toContainText("This deletes, with no way back:");
  await expect(ask).toContainText("The key, from");
  await expect(ask).toContainText("Not deleted: the export");
  await expect(ask.getByRole("button", { name: "Keep everything" })).toBeFocused();
  await shots(page, '[data-panel="sources.home"]', "delete-asked");
  await ask.getByRole("button", { name: "Keep everything" }).click();
  await expect(ask).toHaveCount(0);
  expect(readdirSync(up.data)).toContain("rehearsal.db");

  const keychain = process.env.REHEARSAL_KEYCHAIN!;
  const key = `${readFileSync(join(up.data, "key.id"), "utf8").trim()}.key`;
  expect(readdirSync(keychain)).toContain(key);
  await del.click();
  await ask.getByRole("button", { name: "Delete everything for good" }).click();
  // Said in the screen's own note, which stays when the panels can no longer be read.
  const said = page.locator("p[data-note]");
  await expect(said).toContainText("The server is stopping");
  // The server stops, then deletes everything but its lock, and the key.
  await expect.poll(() => readdirSync(up.data), { timeout: 30_000 }).toEqual([".lock"]);
  expect(readdirSync(keychain)).not.toContain(key);
  await expect(said).toContainText("deletes everything once it has");
  await shots(page, "main", "delete-done");
});
