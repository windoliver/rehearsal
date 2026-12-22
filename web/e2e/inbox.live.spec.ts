// Package 6.2 (issue 33), end to end on the app's own server: whatever you drop or paste
// on the Sources inbox goes through the inbox, and each item lists its receipt and what
// it waits for from you. The server is the example `live_screens` on a fresh data folder;
// no model is set up, so text is held as unclassified until you say what it is.
import { test as base, expect, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { removeFolder } from "./folder";

const ROOT = join(import.meta.dirname, "..", "..");
const EXAMPLE = join(ROOT, "target", "debug", "examples", "live_screens");
const FIXTURES = join(ROOT, "crates", "server", "tests", "fixtures");

const test = base.extend<{ live: { url: string; token: string }; guard: void }>({
  live: async ({}, use) => {
    if (!existsSync(EXAMPLE)) throw new Error("build the live server first: cargo build -p server --example live_screens");
    const dir = mkdtempSync(join(tmpdir(), "rehearsal-inbox-"));
    const child = spawn(EXAMPLE, [join(dir, "data"), FIXTURES], { stdio: ["ignore", "pipe", "inherit"] });
    const exited = new Promise<void>((done) => child.once("exit", () => done()));
    const line = await new Promise<string>((ok, fail) => {
      createInterface({ input: child.stdout! }).once("line", ok);
      child.once("exit", (code) => fail(new Error(`live_screens stopped before it was ready: ${code}`)));
    });
    const [, url, token] = line.split(" ");
    await use({ url, token });
    // Our own child, by its process id.
    child.kill("SIGTERM");
    await exited;
    removeFolder(dir);
  },
  baseURL: async ({ live }, use) => use(live.url),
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

async function shots(page: Page, name: string) {
  if (!process.env.INBOX_SHOTS) return;
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.evaluate(() => document.fonts.ready);
    await page.locator('[data-panel="sources.inbox"]').screenshot({
      path: join(import.meta.dirname, "..", "shots", "live", `inbox-${name}-${scheme}.png`),
      animations: "disabled",
    });
  }
  await page.emulateMedia({ colorScheme: "light" });
}

test("a dropped file and pasted text land in the inbox, each with its receipt, until you place or discard them", async ({ page, live }) => {
  await page.goto(`/sources?token=${live.token}`);
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
  const inbox = page.locator('[data-panel="sources.inbox"]');

  // A file dropped on the inbox. No model names its route, so it is held, not guessed.
  const guide = await page.evaluateHandle(() => {
    const d = new DataTransfer();
    d.items.add(new File(["How we run retros. Start with what went well.\n\nEnd with one change to try."], "team guide.txt", { type: "text/plain" }));
    return d;
  });
  await inbox.dispatchEvent("drop", { dataTransfer: guide });
  // The Sources note, not the local model's state, which is a status of its own (issue 269).
  await expect(page.locator("[data-note]")).toHaveText("team guide.txt · text · unclassified · held: it fits no route, so it stays here until you say what it is.");
  const item = inbox.locator(".inbox-items > div").filter({ hasText: "team guide.txt" });
  await expect(item).toContainText("Held: it fits no route");
  await expect(item.locator(".pill")).toHaveText("Unclassified");

  // A file no importer recognises.
  const odd = await page.evaluateHandle(() => {
    const d = new DataTransfer();
    d.items.add(new File([new Uint8Array([0, 159, 146, 150, 7, 1, 2])], "export.bin"));
    return d;
  });
  await inbox.dispatchEvent("drop", { dataTransfer: odd });
  await expect(inbox.locator(".inbox-items > div").filter({ hasText: "export.bin" })).toContainText("unknown");

  // Text pasted on the screen, outside any field.
  await page.evaluate(() => {
    const d = new DataTransfer();
    d.setData("text/plain", "Dan said the launch moves to March.");
    document.body.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true }));
  });
  const pasted = inbox.locator(".inbox-items > div").filter({ hasText: "pasted text" });
  await expect(pasted.locator(".pill")).toHaveText("Unclassified");
  await shots(page, "held");

  // You place the guide on the method route: it becomes draft method statements.
  await item.getByLabel("Place team guide.txt as").selectOption("method");
  await expect(item).toContainText("Filed as a method · 3 draft method statements ready for review");
  await expect(item.locator(".pill")).toHaveText("Filed");
  await expect(item.getByRole("button", { name: "Discard" })).toHaveCount(0);

  // And discard the pasted text.
  await pasted.getByRole("button", { name: "Discard" }).click();
  await expect(pasted.locator(".pill")).toHaveText("Discarded");
  await expect(pasted).toContainText("Nothing: you discarded it");
  await shots(page, "answered");
});
