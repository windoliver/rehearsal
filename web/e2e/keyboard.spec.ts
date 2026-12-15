// Done-when 3: every control can be reached and used by keyboard, and shows where the focus is.
import { PAGES, expect, open, test } from "./support";

const CONTROLS = "a[href], button:not([disabled]), summary, [tabindex='0'], input, select, textarea";

for (const p of PAGES) {
  test(`${p.name}: Tab reaches every control, and each shows its focus`, async ({ page }) => {
    await open(page, p.path);
    // Open every list first, so the controls inside them count too.
    await page.locator("details:not([open]) > summary").evaluateAll((ss) => ss.forEach((s) => ((s.parentElement as HTMLDetailsElement).open = true)));
    const total = await page.locator(CONTROLS).evaluateAll((els) =>
      els.filter((e) => (e as HTMLElement).offsetParent !== null || getComputedStyle(e).position === "fixed").map((e, i) => ((e as HTMLElement).dataset.k = String(i))).length,
    );
    expect(total).toBeGreaterThan(5);
    const seen = new Set<string>();
    const unmarked: string[] = [];
    // The search of the map lists what it finds while it has the focus, so there can be
    // more stops than controls.
    for (let i = 0; i < 2 * total && seen.size < total; i++) {
      await page.keyboard.press("Tab");
      const f = await page.evaluate(() => {
        const el = document.activeElement as HTMLElement | null;
        if (!el || el === document.body) return null;
        const cs = getComputedStyle(el);
        const marked = (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) >= 2) || cs.boxShadow !== "none";
        return { k: el.dataset.k ?? "?", marked, visible: el.matches(":focus-visible"), name: (el.textContent || el.getAttribute("aria-label") || el.tagName).trim().slice(0, 40) };
      });
      if (!f) continue;
      if (f.k !== "?") seen.add(f.k);
      if (!f.marked || !f.visible) unmarked.push(f.name);
    }
    const missed = await page.locator(CONTROLS).evaluateAll(
      (els, s) => els.filter((e) => (e as HTMLElement).dataset.k !== undefined && !s.includes((e as HTMLElement).dataset.k!)).map((e) => (e.textContent || e.getAttribute("aria-label") || e.tagName).trim().slice(0, 40)),
      [...seen],
    );
    expect(missed, "controls Tab never reached").toEqual([]);
    expect(unmarked, "controls that showed no focus mark").toEqual([]);
  });
}

test("a screen is opened from the sidebar by keyboard", async ({ page }) => {
  await open(page, "/today");
  await page.getByRole("link", { name: /^Ledger/ }).focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/ledger$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Ledger");
  await expect(page.getByRole("link", { name: /^Ledger/ })).toHaveAttribute("aria-current", "page");
});

test("a counted list opens and closes by keyboard", async ({ page }) => {
  await open(page, "/today");
  const later = page.locator("details", { has: page.locator("summary", { hasText: "Later" }) });
  await expect(later).not.toHaveAttribute("open", "");
  await later.locator("summary").focus();
  await page.keyboard.press("Enter");
  await expect(later).toHaveAttribute("open", "");
  await page.keyboard.press("Space");
  await expect(later).not.toHaveAttribute("open", "");
});

test("an interval bar states its figures when focused", async ({ page }) => {
  await open(page, "/s/atlas-slip");
  await page.getByRole("img", { name: /A · Tell Maya today\. Cut approved: 64%/ }).focus();
  await expect(page.getByRole("tooltip")).toHaveText(/Cut approved: 64%\s*80% interval: 52 to 74%/);
});

test("a choice of mode is made by keyboard", async ({ page }) => {
  await open(page, "/chat/maya");
  const ask = page.getByRole("button", { name: "Ask about Maya" });
  await ask.focus();
  await page.keyboard.press("Space");
  await expect(ask).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("button", { name: "Talk to Maya" })).toHaveAttribute("aria-pressed", "false");
});

test("delete asks twice by keyboard as well", async ({ page }) => {
  await open(page, "/sources");
  await page.getByRole("button", { name: "Delete everything" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Keep everything" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Delete everything" })).toBeFocused();
});
