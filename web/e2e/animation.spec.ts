import { expect, open, test } from "./support";

test("the Timekeeper and clock identify the app even when motion is reduced", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await open(page, "/today");
  const art = page.locator(".side .pixel-window");
  await expect(art).toBeVisible();
  const sheet = await art.evaluate(el => getComputedStyle(el, "::before").backgroundImage);
  expect(sheet).toContain("timekeeper");
  await expect(page.locator(".side .brand")).toHaveCSS("color", "rgb(250, 245, 248)");
  await expect(page.locator(".screen")).toHaveCSS("background-image", /clock/);
  expect(await art.evaluate(el => el.getAnimations({ subtree: true }).length)).toBe(0);
});

test("run artwork follows the job while the count stays tied to the server", async ({ page }) => {
  await open(page, "/s/atlas-slip", "running");
  const scene = page.locator(".side .pixel-window");
  await expect(scene).toBeVisible({ timeout: 2500 });
  const motion = () => scene.evaluate(el => getComputedStyle(el, "::before").animationIterationCount);
  await expect.poll(motion).toBe("infinite");
  await expect(page.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "70");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect.poll(() => scene.evaluate(el => getComputedStyle(el, "::before").animationName)).toBe("none");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await open(page, "/s/atlas-slip", "paused");
  await expect.poll(motion).not.toBe("infinite");
  await expect(page.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "52");
});

test("a recorded run plays, pauses, and steps without losing its timeline", async ({ page }) => {
  await open(page, "/s/atlas-slip/runs/0417");
  const steps = page.locator(".tl li");
  const count = await steps.count();
  expect(count).toBeGreaterThan(1);
  await page.getByRole("button", { name: "Play steps" }).click({timeout: 2500});
  await expect(steps.nth(1)).toHaveAttribute("aria-current", "step");
  await page.getByRole("button", { name: "Pause playback" }).click();
  await page.getByRole("button", { name: "Previous step" }).click();
  await expect(steps.first()).toHaveAttribute("aria-current", "step");
  await page.getByRole("button", { name: "Next step" }).click();
  await expect(steps.nth(1)).toHaveAttribute("aria-current", "step");
  await expect(steps).toHaveCount(count);
});

test("the Ark scenery frames the existing title without covering phone controls", async ({ page }) => {
  await open(page, "/today");
  await expect(page.locator(".app")).toHaveAttribute("data-screen","today",{timeout:1800});
  const scene = page.locator(".side .pixel-window");
  expect(await scene.evaluate(el => getComputedStyle(el, "::before").backgroundImage)).toContain("ark-timekeeper");
  const view = page.locator(".screen");
  await expect(view).toHaveCSS("background-image", /harbor/);
  for (const width of [320, 375, 740, 1280]) {
    await page.setViewportSize({width,height:780});
    const tab = page.locator(".side nav a").first();
    expect(await tab.evaluate(el => el.getBoundingClientRect().height)).toBeGreaterThanOrEqual(40);
    expect(await page.evaluate(()=>document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  }
});
