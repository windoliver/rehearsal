import { expect, open, test } from "./support";
import fixture from "../public/fixtures/ledger/filled.json" with { type: "json" };

test("the long fixture renders only one page and keeps correction pairs together", async ({ page }) => {
  const { forecasts } = fixture.panels;
  const sample = forecasts.data.rows;
  const rows = Array.from({ length: 10_000 }, (_, index) => {
    const r = sample[index % sample.length];
    return { ...r, text: `${index} ${r.text}` };
  });
  await page.route("**/fixtures/ledger/filled.json", (route) => route.fulfill({
    json: { ...fixture, panels: { ...fixture.panels, forecasts: { ...forecasts, data: { rows } } } },
  }));
  await open(page, "/ledger");
  const rendered = page.locator(".led tbody tr");
  expect(await rendered.count()).toBeLessThan(100);
  await expect(rendered.first()).toHaveText(/^0 /);
  await page.getByRole("button", { name: "Older", exact: true }).first().click();
  await expect(rendered.first()).not.toHaveClass("was");
  await page.getByRole("button", { name: "Oldest" }).first().click();
  await expect(rendered.last()).toHaveText(/^9999 /);
});

// #193. A point in Methods links to the row of a forecast, wherever later ones push it.
test("an address opens the Ledger at one forecast on an older page, and leaves the next page alone", async ({ page }) => {
  const { forecasts } = fixture.panels;
  const unsettled = forecasts.data.rows.find((r) => r.result === "open")!;
  const rows = Array.from({ length: 120 }, (_, i) => ({ ...unsettled, text: `Forecast ${119 - i}`, rowKey: `${119 - i}.0` }));
  await page.route("**/fixtures/ledger/filled.json", (route) => route.fulfill({
    json: { ...fixture, panels: { ...fixture.panels, forecasts: { ...forecasts, data: { rows } } } },
  }));
  await open(page, "/ledger?through=70&row=2");
  // 21 to 70, counted from the oldest, so the third forecast is on the page after it.
  await expect(page.locator(".led tbody tr").first()).toContainText("Forecast 69");
  await expect(page.locator(".led tr[aria-current]")).toHaveCount(0);
  await open(page, "/ledger?through=70&row=22");
  const row = page.locator(".led tr[aria-current]");
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("Forecast 22");
  await expect(row).toBeFocused();
  await expect(row).toBeInViewport();
  await page.getByRole("button", { name: "Newest", exact: true }).first().click();
  await expect(page.locator(".led tbody tr").first()).toContainText("Forecast 119");
  await expect(row).toHaveCount(0);
});
