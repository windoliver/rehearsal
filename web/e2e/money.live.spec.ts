// Package 5.2 (issue 30), end to end on the app's own server: a money situation opens
// Compare in the money view, and its number question settles from a later statement.
// The server is crates/server/tests/money_browser.rs, on an invented account.
import { test as base, expect as check, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { join } from "node:path";

const expect = check.configure({ timeout: 15000 });
const test = base.extend<{ served: { situation: string; step: (line: string) => Promise<void> } }>({
  served: async ({ page }, use) => {
    const server = spawn("cargo", ["test", "--locked", "-p", "server", "--test", "money_browser", "--", "--ignored", "--nocapture"], {
      cwd: join(import.meta.dirname, "../.."),
      stdio: ["pipe", "pipe", "inherit"],
    });
    const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    async function ready() {
      for (;;) {
        const { value, done } = await lines.next();
        if (done) throw new Error("money server exited");
        if (value.startsWith("ready ")) return value.split(" ").slice(1);
      }
    }
    try {
      const [url, token, situation] = await ready();
      await page.goto(new URL("/?token=" + token, url).href);
      await use({
        situation,
        step: async (line) => {
          server.stdin.write(line + "\n");
          await ready();
        },
      });
      expect(errors).toEqual([]);
    } finally {
      server.stdin.end();
    }
  },
});
test.describe.configure({ timeout: 480_000 });

async function capture(page: Page, name: string) {
  if (process.env.REHEARSAL_GUIDED_REPLAY || process.env.REHEARSAL_RECORD_DEMOS) return;
  const desktop = page.viewportSize()!;
  async function theme(value: "light" | "dark") {
    if (await page.locator("html").getAttribute("data-theme") === value) return;
    // This fixture serves only part of the app, without the command palette.
    // Reload through the same saved preference as the /theme command.
    await page.evaluate(t => localStorage.setItem("rehearsal.theme", t), value);
    await page.reload();
    if (name === "compare") {
      await expect(page.locator('[data-panel="compare.paths"] svg.viz')).toHaveCount(3);
    } else {
      await expect(page.locator("main")).toContainText("$6,535.15");
    }
  }
  async function shot(label: string) {
    await expect(page.locator("html")).toHaveAttribute("data-theme", label === "dark" ? "dark" : "light", { timeout: 1500 });
    if (!process.env.MONEY_SHOTS) return;
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({ path: join(import.meta.dirname, "../shots/live/money-" + name + "-" + label + ".png"), fullPage: true, animations: "disabled" });
  }
  await theme("light");
  await shot("light");
  await theme("dark");
  await shot("dark");
  await theme("light");
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth), name + " at " + width).toBeLessThanOrEqual(width);
    if (width === 390) await shot("phone");
  }
  await page.setViewportSize(desktop);
}

// #203. Every amount a balance row shows is in the currency's format, to the cent at most,
// and the row names the account, not its number.
async function ledgerWritesMoney(page: Page) {
  const money = /^-?\$\d{1,3}(,\d{3})*(\.\d\d)?$/;
  const forecasts = page.locator('[data-panel="ledger.forecasts"]');
  const rows = forecasts.locator("tbody tr").filter({ hasText: "What will the balance be in 35 days?" });
  const settled = rows.filter({ hasText: "$6,535.15" });
  await expect(settled).toHaveCount(1);
  for (const row of await rows.all()) {
    const [text, said, , result, score] = await row.locator("td").allInnerTexts();
    expect(text).toMatch(/^Everyday account: /);
    const ends = said.split(" to ");
    for (const end of ends) expect(end).toMatch(money);
    expect(new Set(ends).size, said).toBe(ends.length);
    if (result === "Open") continue;
    expect(result).toMatch(money);
    const [loss, ...notes] = score.split("\n").filter(Boolean);
    expect(loss).toMatch(/^\$[\d,]+\.\d\d$/);
    expect(notes[0]).toBe("weighted miss, lower is better");
    for (const [amount] of notes.join(" ").matchAll(/\S*\d\S*/g)) expect(amount).toMatch(money);
  }
  await expect(forecasts).not.toContainText("00004217");
  await expect(forecasts).not.toContainText("USD");
}

test("a money situation opens Compare in the money view, and its balance question settles from a later statement", async ({ page, served }) => {
  await page.goto(new URL("/s/" + encodeURIComponent(served.situation), page.url()).href);
  const main = page.locator("main");
  await expect(main).toContainText("The bank flagged a low balance");
  const paths = page.locator('[data-panel="compare.paths"]');
  await expect(paths).toContainText("Balance over the next 12 months, 500 paths per choice");
  // The bank gives a day with no time: it is the same day in every zone.
  const jan31 = "31 Jan";
  await expect(paths).toContainText(new RegExp("from the balance on " + jan31));
  await expect(paths).toContainText("your floor, $6,000");
  const fans = paths.locator("svg.viz");
  await expect(fans).toHaveCount(3);
  for (const name of ["Spend $250 less per month", "Ask", "Do nothing for now"]) {
    await expect(paths.getByRole("heading", { name })).toBeVisible();
  }
  await expect(fans.first().locator("line.floor")).toHaveCount(1);
  const table = page.locator('[data-panel="compare.table"]');
  await expect(table.getByRole("row", { name: /Median balance/ })).toBeVisible();
  await expect(table.getByRole("row", { name: /Chance it goes under your floor/ })).toContainText("%");
  const inputs = page.locator('[data-panel="compare.inputs"]');
  await expect(inputs).toContainText(new RegExp("\\$6,845 on " + jan31));
  await expect(inputs).toContainText("$250 a month");
  const moves = page.locator('[data-panel="compare.moves"]');
  await expect(moves).toContainText("than doing nothing");
  await expect.soft(moves).not.toContainText("lower by $190");
  await expect(moves).toContainText(/no modeled effect/i);
  await expect(page.locator('[data-panel="compare.about"]')).toContainText("No language model produces these numbers");
  // The money view stands in for the outcomes; the choices are still there to take.
  await expect(page.locator('[data-panel="compare.outcomes"]')).toHaveCount(0);
  await expect(page.locator('[data-panel="compare.take"]')).toBeVisible();
  // The figures are the server's: its month-12 median for the first choice, to the dollar.
  const view = await (await page.request.get(new URL("/view/compare/" + encodeURIComponent(served.situation) + "/money", page.url()).href)).json();
  const median = Math.round(Number(view.choices[0].median[12])).toLocaleString("en-US");
  await expect(table.getByRole("row", { name: /Median balance/ })).toContainText("$" + median);
  // Keep the choice selector in the offline cash story tied to this same seeded replay.
  expect(view.choices.map((c: { median: string[]; under_floor: number }) =>
    [Math.round(Number(c.median[12])), Math.round(c.under_floor * 1000) / 10],
  )).toEqual([[7041, 55.2], [4014, 88.6], [4014, 88.6]]);
  const explanation = page.getByRole("region",{name:"Behind this comparison"});
  await expect(explanation).toContainText("500");
  await expect(explanation).toContainText("sample data");
  await expect(explanation).toContainText("$6,845");
  await expect(paths).not.toContainText("out of date");
  await served.step("stale");
  await page.reload();
  await expect(paths).toContainText(/balance (is|may be) out of date/i, {timeout:4500});
  await capture(page, "compare");

  await served.step("statement");
  await page.goto(new URL("/ledger", page.url()).href);
  const forecasts = page.locator('[data-panel="ledger.forecasts"]');
  await expect(forecasts).toContainText("Everyday account: What will the balance be in 35 days?");
  await expect(forecasts).not.toContainText("00004217");
  await ledgerWritesMoney(page);
  await expect(forecasts).toContainText("$5,088 to $6,823");
  const settled = forecasts.getByRole("row").filter({ hasText: "$6,535.15" });
  await expect(settled.getByRole("cell", { name: "$5,618 to $7,204", exact: true })).toBeVisible();
  await expect(settled.getByRole("button", { name: /Watch outcome/ })).toHaveText("$108.94");
  await expect(page.locator('[data-panel="ledger.judge"]')).toContainText("No replies need a review.");
  await capture(page, "ledger");
});

test("Today can start a question from an account or a contract", async ({ page, served }) => {
  void served;
  await page.getByRole("button", { name: "Describe what happened" }).click();
  const subject = page.getByLabel("About whom");
  await subject.selectOption({ label: "Everyday account · account" });
  const cut = page.getByRole("button", { name: /Should I spend \$250/ });
  await expect(cut).toBeVisible();
  await subject.selectOption({ label: "Power tariff · contract" });
  await expect(cut).toHaveCount(0);
  await page.getByRole("button", { name: /Should I let it renew/ }).click();
  await expect(page.getByLabel(/in your words/)).toHaveValue("Should I let it renew on its terms?");
});

// #229. Details read "5618.145 to 7203.662 USD", on the card and in the panel beside the map.
test("an account's details write its open balance forecast as its Ledger row does", async ({ page, served }) => {
  void served;
  const question = "What will the balance be in 35 days?";
  await page.goto(new URL("/ledger", page.url()).href);
  const ledger = page.locator('[data-panel="ledger.forecasts"] tbody tr').filter({ hasText: "Everyday account: " + question });
  await expect(ledger).toHaveCount(1);
  const [, said, , result] = await ledger.locator("td").allInnerTexts();
  expect([said, result]).toEqual(["$5,618 to $7,204", "Open"]);

  await page.goto(new URL("/world?focus=00004217", page.url()).href);
  const map = page.getByRole("region", { name: "Knowledge map" });
  const account = map.getByRole("button", { name: "account · Everyday account" });
  await expect(account).toBeVisible();
  await account.click();
  const forecasts = map.getByRole("group", { name: "Attached to Everyday account" }).getByRole("region", { name: "Open forecasts", exact: true });
  const row = forecasts.getByRole("button", { name: question });
  await expect(row.locator("small")).toHaveText(said);
  await row.click();
  const panel = map.getByRole("region", { name: "Selected context" });
  await expect(panel.getByRole("heading", { name: question })).toBeVisible();
  await expect(panel.locator("b").first()).toHaveText(said);
  await expect(forecasts).not.toContainText("USD");
  await expect(panel).not.toContainText("USD");
});
