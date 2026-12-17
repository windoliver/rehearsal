import { test, expect } from "@playwright/test";
import { pathToFileURL } from "node:url";
import { join } from "node:path";
import { checkNewChatLinks } from "./agentLinks";

test("the offline tour offers a reviewable setup request for either agent", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 700 });
  const file = pathToFileURL(join(import.meta.dirname, "../../docs/tour.html")).href;
  await page.goto(file + "?token=never-forward-this");
  await page.getByRole("link", { name: "Start with an agent" }).click({ timeout: 2500 });
  await checkNewChatLinks(page, /Set up Rehearsal.*Ask before importing anything/);
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  await page.reload();
  await checkNewChatLinks(page, /connect my mail, chat and calendar.*then compare my first decision/);
  const card = page.getByRole("link", { name: "Enlarge Maya’s example card" }).locator("img");
  await expect.poll(() => card.evaluate((el: HTMLImageElement) => el.naturalWidth)).toBeGreaterThan(0);
});

test("the offline tour covers the whole loop, with readable examples and working screen links", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.route(/^https?:/, (route) => {
    errors.push(route.request().url());
    return route.abort();
  });
  await page.goto(pathToFileURL(join(import.meta.dirname, "../../docs/tour.html")).href);
  const stories = page.getByRole("navigation", { name: "Stories" }).getByRole("link");
  await expect(stories).toHaveCount(7);
  for (const width of [1280, 390, 320]) {
    await page.emulateMedia({ colorScheme: width === 390 ? "dark" : "light" });
    await page.setViewportSize({ width, height: 844 });
    for (const story of await stories.all()) {
      await story.click();
      await expect(story).toHaveAttribute("aria-current", "page");
      const slide = page.locator("main");
      await expect(slide.getByRole("heading", { level: 1 })).toBeVisible();
      const steps = slide.getByRole("navigation", { name: "Steps" }).getByRole("link");
      expect(await steps.count()).toBeGreaterThan(1);
      for (const step of await steps.all()) {
        await step.click();
        await expect(step).toHaveAttribute("aria-current", "step");
        const shot = slide.locator("img");
        await expect(shot).toBeVisible();
        await expect.poll(() => shot.evaluate((n: HTMLImageElement) => n.naturalWidth)).toBeGreaterThan(0);
        expect(await page.evaluate(() => document.documentElement.scrollWidth), page.url()).toBeLessThanOrEqual(width);
      }
    }
  }
  await page.getByRole("navigation",{name:"Stories"}).getByRole("link",{name:"The review"}).click();
  await page.getByRole("navigation",{name:"Steps"}).getByRole("link",{name:/For you/}).click({timeout:2000});
  await expect(page.locator("main")).toContainText("My priority");
  await page.getByRole("navigation",{name:"Steps"}).getByRole("link",{name:/My connections/}).click();
  await expect(page.locator("main")).toContainText("two sent and two received");
  await page.getByRole("link", { name: "Commands", exact: true }).click();
  await expect(page.locator("main")).toContainText("rehearsal simulate");
  await page.reload();
  await expect(page.locator("main")).toContainText("rehearsal context");
  await page.getByRole("link", { name: "How it works" }).click();
  await page.getByRole("button", { name: /Source/ }).press("Enter");
  await page.getByRole("link", { name: /See the example/ }).click();
  await expect(page.getByRole("heading", { name: /connector your agent/ })).toBeVisible();
  await page.getByRole("link", { name: /5 .*Past messages/ }).click();
  await expect(page.locator("main")).toContainText("one section at a time");
  await page.getByRole("link", { name: "How it works" }).click();
  await page.getByRole("button", { name: /Belief/ }).press("Enter");
  await expect(page.locator("output")).toContainText("one section at a time");
  await page.getByRole("button", { name: /Score/ }).click();
  await expect(page.locator("output")).toContainText("0.1444");
  await page.getByRole("link", { name: /See the example/ }).click();
  await expect(page.getByRole("heading", { name: /scoring twice/ })).toBeVisible();
  const earlier = page.getByRole("checkbox", { name: "Include the earlier reply" });
  await earlier.uncheck({ timeout: 3000 });
  await expect(page.locator("img")).toHaveAttribute("src", /ledger-settled/);
  await expect(page.getByRole("status")).toContainText("2 hours");
  await earlier.check();
  await expect(page.locator("img")).toHaveAttribute("src", /ledger-earlier-reply/);
  await expect(page.getByRole("status")).toContainText("15 minutes");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  await page.getByRole("link", { name: "How it works" }).click();
  await page.getByRole("button", { name: /Calibration/ }).click();
  await page.getByRole("link", { name: /See the example/ }).click();
  await expect(page).toHaveURL(/#calibration$/);
  await expect(page.locator("main")).toContainText("90%");
  await page.getByRole("link", { name: /2 .*October/ }).click();
  await expect(page.locator("main")).toContainText("59.4%");
  await page.getByRole("link", { name: /3 .*November/ }).click();
  await expect(page.locator("main")).toContainText("29.7");
  expect(errors).toEqual([]);
});

test("Monday lets you replay each choice offline and change your mind", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", e => errors.push(e.message));
  await page.route(/^https?:/, route => { errors.push(route.request().url()); return route.abort(); });
  await page.goto(pathToFileURL(join(import.meta.dirname, "../../docs/tour.html")).href);
  await page.getByRole("link", {name: "Play Monday"}).click({timeout: 2500});
  for (const [name, chance] of [["Ask Daniel first","22%"], ["Wait until Thursday","47%"], ["Tell Maya today","4%"]]) {
    await page.getByRole("button", {name}).click();
    await expect(page.locator(".monday-result")).toContainText(chance);
    await expect(page.getByRole("button", {name})).toHaveAttribute("aria-pressed", "true");
  }
  await page.getByRole("button", {name: "Practise a draft"}).click();
  await expect(page.locator(".monday-result")).toContainText("9 of 20");
  await page.getByRole("button", {name: "See what happened"}).click();
  await expect(page.locator(".monday-result")).toContainText("plan in writing first");
  await page.getByRole("button", {name: "Rewind"}).click();
  await expect(page.locator(".monday button[aria-pressed=true]")).toHaveCount(0);
  await page.emulateMedia({reducedMotion: "reduce",colorScheme: "dark"});
  await page.setViewportSize({width: 320, height: 740});
  await page.getByRole("button", {name: "Tell Maya today"}).press("Enter");
  await expect(page.locator(".monday-result")).toContainText("4%");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);
  expect(await page.locator(".monday").evaluate(el => el.getAnimations({subtree:true}).length)).toBe(0);
  expect(errors).toEqual([]);
});

test("each story gives one agent request and a result, with sample data only", async ({ page }) => {
  const file = pathToFileURL(join(import.meta.dirname, "../../docs/tour.html")).href;
  await page.goto(file + "?token=never-forward-this");
  for (const [id, goal, result] of [
    ["thinking", /Cedar Ridge/, /14 of 40/],
    ["review", /Maya/, /one section at a time/],
    ["world", /packing/i, /39 minutes/],
    ["evidence", /earlier reply/, /0\.109/],
    ["calibration", /calibration/, /29\.7/],
    ["policy", /policy/, /guidance/i],
    ["money", /cash buffer/, /6,535\.15/],
  ] as const) {
    await page.locator('nav[aria-label="Stories"] a[href="#' + id + '"]').click();
    await page.getByText("Try this story with an agent", { exact: true }).click({ timeout: 2000 });
    await checkNewChatLinks(page, goal);
    await expect(page.getByLabel("Copy this request to your agent")).toHaveValue(/invented data/);
    await page.getByRole("navigation", { name: "Steps" }).getByRole("link").last().click();
    await expect(page.getByRole("region", { name: "Result" })).toContainText(result);
  }
  await page.getByRole("link", { name: "Commands", exact: true }).click();
  const input = page.getByRole("searchbox", { name: "Find a command" });
  await input.fill("methods");
  await expect(page.locator(".commands code:visible")).toHaveCount(2);
  await input.fill("missing command");
  await expect(page.getByRole("status")).toContainText("No matches");
  await input.fill("");
  await expect(page.locator(".commands code").first()).toBeVisible();
});

test("the cash replay distinguishes a median ending balance from a dip during the year", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 760 });
  await page.goto(pathToFileURL(join(import.meta.dirname, "../../docs/tour.html")).href + "#money");
  const choose = page.getByLabel("Compare a sample choice");
  const result = page.getByRole("status");
  await expect(choose).toBeVisible({ timeout: 2000 });
  for (const [label, median, risk] of [
    ["Spend $250 less each month", "$7,041", "55.2%"],
    ["Ask first", "$4,014", "88.6%"],
    ["Do nothing", "$4,014", "88.6%"],
  ]) {
    await choose.selectOption({ label });
    await expect(result).toContainText(median);
    await expect(result).toContainText(risk);
    if (label === "Ask first") await expect(result).toContainText("no modeled effect");
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
});
