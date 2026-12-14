import { test, expect } from "@playwright/test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

test("the offline demo player follows all 16 transcripts and keeps captions outside the video controls", async ({ page }) => {
  const folder = join(import.meta.dirname, "../../docs/media/demos");
  const errors: string[] = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route(/^https?:/, route => {
    errors.push(route.request().url());
    return route.abort();
  });
  await page.setViewportSize({width: 375, height: 812});
  await page.goto(pathToFileURL(join(folder, "index.html")).href + "#chat");
  const video = page.locator("video");
  await expect(video).toHaveAttribute("src", "chat.mp4");
  const links = page.getByRole("navigation").getByRole("link");
  await expect(links).toHaveCount(16);
  for (const link of await links.all()) {
    const name = (await link.getAttribute("href"))!.slice(1);
    const content = readFileSync(join(folder, name + ".md"), "utf8");
    const steps = [...content.matchAll(/^- `(0:\d\d)` \*\*(.*?)\*\* · (.+)$/gm)];
    expect(steps.length).toBeGreaterThan(2);
    expect(existsSync(join(folder, name + ".mp4"))).toBe(true);
    expect(existsSync(join(folder, name + ".webp"))).toBe(true);
    await link.click();
    await expect(video).toHaveAttribute("src", name + ".mp4");
    await expect(page.locator("#caption")).toHaveText(steps[0][3], {timeout: 2000});
    const buttons = page.getByRole("button");
    await expect(buttons).toHaveCount(steps.length);
    expect(await buttons.evaluateAll(nodes => nodes.map(n => n.querySelector("time")?.textContent))).toEqual(steps.map(s => s[1]));
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  }
  expect(errors).toEqual([]);
});

test("the Last Ark exercise distinguishes a unique plan, mixed records and a later departure", async ({page}) => {
  const file = pathToFileURL(join(import.meta.dirname, "../../docs/media/last-ark/play.html"));
  await page.setViewportSize({width:375,height:800});
  await page.emulateMedia({reducedMotion:"reduce"});
  await page.goto(file.href);
  await expect(page.locator("#board button")).toHaveCount(30);
  await expect(page.locator("#board .safe")).toHaveCount(1);
  await page.locator("#board .safe").click();
  await expect(page.locator("#outcome")).toContainText("5:59");
  await page.locator("#ready").selectOption("57");
  await expect(page.locator("#board .safe")).toHaveCount(0);
  await page.locator("#evidence").selectOption("conflict");
  await expect(page.locator("#outcome")).toContainText("No crossing");
  expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
});
