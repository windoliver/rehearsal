import { test as base, expect, type Page } from "@playwright/test";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { serve } from "./server";

export const DIST = join(import.meta.dirname, "..", "dist");

/** Every screen, and the panels it must draw, in order. Compare has two kinds of decision. */
export const PAGES = [
  { name: "today", path: "/today", heading: "Today", panels: ["situations", "more", "actions", "checkins", "health", "corrected"] },
  { name: "compare", path: "/s/atlas-slip", heading: "Compare choices", panels: ["outcomes", "split", "trust", "ranking", "take"] },
  { name: "compare-money", path: "/s/lease-renewal", heading: "Compare choices", panels: ["paths", "table", "inputs", "moves", "about"] },
  { name: "runs", path: "/s/atlas-slip/runs/0417", heading: "Runs · choice B", panels: ["tree", "run"] },
  { name: "rehearse", path: "/chat/maya", heading: "Rehearse · choice A with Maya", panels: ["chat", "replies", "notes", "variations"] },
  { name: "world", path: "/world", heading: "World", panels: ["graph", "kinds", "found", "packs", "intake", "methods"] },
  { name: "entity", path: "/world/person/maya", heading: "Maya Okafor", panels: ["beliefs", "goals", "changes", "communicates", "between", "fidelity"] },
  { name: "ledger", path: "/ledger", heading: "Ledger", panels: ["tiles", "forecasts", "reliability", "detection", "judge"] },
  { name: "sources", path: "/sources", heading: "Sources", panels: ["sources", "inbox", "automated", "home", "never"] },
] as const;

type Guard = { offsite: string[]; errors: string[] };

/**
 * Each test gets the built files on 127.0.0.1 and a page with the network off: any
 * request to another host is refused and fails the test (done-when 1 and 6). Any
 * error in the page fails the test too.
 */
export const test = base.extend<{ guard: Guard }, { site: string }>({
  site: [
    async ({}, use) => {
      if (!existsSync(join(DIST, "index.html"))) throw new Error("dist/ is missing: run npm run build first");
      const s = await serve(DIST);
      await use(s.url);
      await s.close();
    },
    { scope: "worker" },
  ],
  baseURL: async ({ site }, use) => use(site),
  guard: [
    async ({ page }, use) => {
      const g: Guard = { offsite: [], errors: [] };
      await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.hostname === "127.0.0.1") return route.continue();
        g.offsite.push(url.href);
        return route.abort("internetdisconnected");
      });
      page.on("pageerror", (e) => g.errors.push(String(e)));
      page.on("console", (m) => {
        if (m.type() === "error") g.errors.push(m.text());
      });
      await use(g);
      expect(g.offsite, "requests that left 127.0.0.1").toEqual([]);
      expect(g.errors, "errors in the page").toEqual([]);
    },
    { auto: true },
  ],
});
export { expect };

/** Open a screen and wait until every panel has left the loading state, unless loading is wanted. */
export async function open(page: Page, path: string, fixture?: string) {
  await page.goto(fixture ? `${path}?fixture=${fixture}` : path);
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
}
