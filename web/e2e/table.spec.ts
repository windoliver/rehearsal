// #66: check the real scrollport, including the part covered by the pinned column.
import type { Locator } from "@playwright/test";
import { expect, open, test } from "./support";

async function checkEdge(region: Locator, edge: "left" | "right") {
  await expect(region).toBeFocused();
  const result = await region.evaluate((el, edge) => {
    const box = el.getBoundingClientRect();
    const style = getComputedStyle(el);
    const rows = [...el.querySelectorAll("tr")];
    const visible = rows.every((row) => {
      const first = row.cells[0].getBoundingClientRect();
      const other = row.cells[edge === "left" ? 1 : row.cells.length - 1].getBoundingClientRect();
      return Math.abs(first.left - box.left) < 1 && other.left >= first.right - 1 && other.right <= box.right + 1;
    });
    return {
      visible,
      focus: el.matches(":focus-visible") && style.outlineStyle !== "none" && parseFloat(style.outlineWidth) >= 2,
      fits: box.left >= 4 && box.right <= innerWidth - 4 && document.documentElement.scrollWidth <= innerWidth && scrollX === 0,
    };
  }, edge);
  expect(result).toEqual({ visible: true, focus: true, fits: true });
}

for (const colorScheme of ["light", "dark"] as const) {
  test.describe(colorScheme, () => {
    test.use({ viewport: { width: 720, height: 900 }, colorScheme });
    for (const path of ["/ledger", "/sources"]) {
      test(`${path} shows the hidden directions, keeps identity and focus, and drops the cue when it fits`, async ({ page }) => {
        await open(page, path);
        const region = page.locator(".tbl-scroll");
        const cue = page.getByText(/^More columns/);
        await expect(cue).toBeVisible();
        await expect(region).toHaveAccessibleDescription(/More columns to the right.*arrow keys/);
        await page.getByRole("button", { name: "Scroll right" }).focus();
        await page.keyboard.press("Tab");
        await checkEdge(region, "left");
        await page.keyboard.press("ArrowRight");
        await expect(cue).toContainText("both sides");
        // Chromium can combine rapid key presses while the table is still scrolling.
        // Drive each direction with the keyboard until the real scrollport reaches its edge.
        const reach = async (key: "ArrowLeft" | "ArrowRight") => {
          await expect.poll(async () => {
            await page.keyboard.press(key);
            return region.evaluate((el, left) => left ? el.scrollLeft : el.scrollWidth - el.clientWidth - el.scrollLeft, key === "ArrowLeft");
          }, { intervals: [100] }).toBeLessThan(1);
        };
        await reach("ArrowRight");
        await expect(region).toHaveAccessibleDescription(/More columns to the left/);
        await checkEdge(region, "right");
        await reach("ArrowLeft");
        await expect(cue).toContainText("to the right");
        await checkEdge(region, "left");

        await page.setViewportSize({ width: 1440, height: 900 });
        await expect(cue).toHaveCount(0);
        await expect(region).toHaveAccessibleDescription("");
        await expect(page.getByRole("button", { name: "Scroll right" })).toHaveCount(0);
        // A wider response can arrive without a window resize.
        await region.locator("table").evaluate((table) => (table.style.minWidth = "1500px"));
        await expect(cue).toBeVisible();
      });
    }
  });
}

test("Compare keeps a tabbed interval clear of the pinned outcome and the right edge", async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 900 });
  await open(page, "/s/atlas-slip");
  const region = page.locator(".tbl-scroll");
  await region.evaluate((el) => (el.scrollLeft = el.scrollWidth));
  await region.focus();
  for (const interval of await region.getByRole("img").all()) {
    await page.keyboard.press("Tab");
    await expect(interval).toBeFocused();
    const clear = await interval.evaluate((el) => {
      const bar = el.getBoundingClientRect();
      const first = el.closest("tr")!.cells[0].getBoundingClientRect();
      const box = el.closest(".tbl-scroll")!.getBoundingClientRect();
      return Math.abs(first.left - box.left) < 1 && bar.left >= first.right + 4 && bar.right <= box.right - 4;
    });
    expect(clear).toBe(true);
  }
});

test.describe("phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  for (const path of ["/ledger", "/sources", "/world/person/maya", "/s/atlas-slip", "/s/lease-renewal"]) {
    test(`${path} pans by touch and the buttons reach every column`, async ({ page }) => {
      await open(page, path);
      const region = page.locator(".tbl-scroll");
      await region.evaluate((el) => el.scrollIntoView({ block: "start" }));
      const position = () => region.evaluate((el) => el.scrollLeft);
      const left = page.getByRole("button", { name: "Scroll left" });
      const right = page.getByRole("button", { name: "Scroll right" });
      await expect(left).toBeDisabled();

      const seen = new Set<number>();
      const headers = region.getByRole("columnheader");
      for (let i = 0; i < 7; i++) {
        const visible = await headers.evaluateAll((cells) => {
          const pinned = cells[0].getBoundingClientRect();
          const view = cells[0].closest(".tbl-scroll")!.getBoundingClientRect();
          if (Math.abs(pinned.left - view.left) > 1) return [];
          return cells.flatMap((cell, index) => {
            const box = cell.getBoundingClientRect();
            return (!index || box.left >= pinned.right - 1) && box.right <= view.right + 1 ? [index] : [];
          });
        });
        visible.forEach((index) => seen.add(index));
        if (await region.evaluate((el) => el.scrollLeft + el.clientWidth >= el.scrollWidth)) break;
        const before = await position();
        await right.tap();
        await expect.poll(position).toBeGreaterThan(before);
      }
      await expect(right).toBeDisabled();
      expect(seen.size).toBe(await headers.count());
      if (path === "/ledger") {
        const score = region.getByRole("columnheader", { name: "Score" });
        expect(await score.evaluate((el) => el.getBoundingClientRect().left >= el.closest("tr")!.cells[0].getBoundingClientRect().right)).toBe(true);
      }
      const end = await position();
      await left.tap();
      await expect.poll(position).toBeLessThan(end);

      // Swipe last so momentum cannot race a subsequent button tap.
      await region.evaluate((el) => (el.scrollLeft = 0));
      await expect(left).toBeDisabled();
      // Tapping an arrow can scroll the page. Start the swipe inside the
      // visible table, clear of the sticky header and bottom navigation.
      await region.evaluate(el => el.scrollIntoView({block:"center", behavior:"instant"}));
      const box = (await region.boundingBox())!;
      const y = box.y + box.height / 2;
      expect(await region.evaluate((el, p) => el.contains(document.elementFromPoint(p.x, p.y)),
        {x:box.x + box.width - 20, y})).toBe(true);
      const cdp = await page.context().newCDPSession(page);
      for (let i = 0; i <= 6; i++) {
        await cdp.send("Input.dispatchTouchEvent", {
          type: i ? "touchMove" : "touchStart",
          touchPoints: [{ x: box.x + box.width - 20 - i * 20, y }],
        });
      }
      await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await expect.poll(position).toBeGreaterThan(0);
      await expect(left).toBeEnabled();
    });
  }
});
