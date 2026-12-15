// #218, end to end on the app's own server: a reply-time forecast opened by sent mail is
// written in words in the Ledger, in Maya's details and in `rehearsal ledger`, and the
// CSV export keeps its exact numbers. The server is crates/server/tests/reply_browser.rs,
// with the people pack's invented people; the terminal is the built binary.
import { test as base, expect as check, type Page } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { join } from "node:path";

const ROOT = join(import.meta.dirname, "..", "..");
const expect = check.configure({ timeout: 15000 });
const test = base.extend<{ served: { data: string; step: (line: string) => Promise<void> } }>({
  served: async ({ page }, use) => {
    const server = spawn("cargo", ["test", "--locked", "-p", "server", "--test", "reply_browser", "--", "--ignored", "--nocapture"], {
      cwd: ROOT,
      stdio: ["pipe", "pipe", "inherit"],
    });
    const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    async function ready() {
      for (;;) {
        const { value, done } = await lines.next();
        if (done) throw new Error("reply server exited");
        if (value.startsWith("ready ")) return value.split(" ").slice(1);
      }
    }
    try {
      const [url, token, data] = await ready();
      await page.goto(new URL("/?token=" + token, url).href);
      await use({
        data,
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

const QUESTION = "Maya: how long until they reply?";
const DECIMAL_TIME = /\d\.\d+ ?(hours|minutes|days)/;

/** The Ledger's row for the question: its Said and Result cells, and all of its text. */
async function ledgerRow(page: Page) {
  await page.goto(new URL("/ledger", page.url()).href);
  const row = page.locator('[data-panel="ledger.forecasts"] tbody tr').filter({ hasText: QUESTION });
  await expect(row).toHaveCount(1);
  const [, said, , result] = await row.locator("td").allInnerTexts();
  return { said, result, text: await row.innerText() };
}

/** The terminal's line for the question. */
function terminalLine(data: string) {
  const out = execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, "ledger"], { encoding: "utf8" });
  const line = out.split("\n").find((l) => l.startsWith(QUESTION));
  expect(line, out).toBeDefined();
  return line!;
}

test("a reply-time forecast from sent mail is written in words, and the CSV keeps its numbers", async ({ page, served }) => {
  // Open: the Ledger's range is in words, such as "37 minutes to 22 hours 40 minutes".
  const open = await ledgerRow(page);
  expect(open.said).toMatch(/^\d+ (hours?|minutes?)( \d+ minutes?)? to \d+ (hours?|minutes?)( \d+ minutes?)?$/);
  expect(open.result).toBe("Open");
  expect(open.text).not.toMatch(DECIMAL_TIME);

  // Maya's details on the map: the same words, in her open forecasts.
  await page.goto(new URL("/world?focus=maya", page.url()).href);
  const map = page.getByRole("region", { name: "Knowledge map" });
  await map.getByRole("button", { name: "person · Maya" }).click();
  const forecasts = map.getByRole("group", { name: "Attached to Maya" }).getByRole("region", { name: "Open forecasts", exact: true });
  const row = forecasts.getByRole("button", { name: /how long until they reply/i });
  await expect(row.locator("small")).toHaveText(open.said);
  await row.click();
  await expect(map.getByRole("region", { name: "Selected context" }).locator("b").first()).toHaveText(open.said);
  await expect(forecasts).not.toContainText(DECIMAL_TIME);

  // The terminal: the same words.
  const before = terminalLine(served.data);
  expect(before).toContain(" " + open.said + " ");
  expect(before).not.toMatch(DECIMAL_TIME);

  // Maya replies 65 minutes after the message.
  await served.step("reply");
  const settled = await ledgerRow(page);
  expect(settled.said).toBe(open.said);
  expect(settled.result).toBe("65 minutes");
  expect(settled.text).not.toMatch(DECIMAL_TIME);
  const after = terminalLine(served.data);
  expect(after).toContain(" " + open.said + " ");
  expect(after).toContain(" 65 minutes ");
  expect(after).not.toMatch(DECIMAL_TIME);

  // The export keeps the exact numbers the words round.
  const csv = await (await page.request.get(new URL("/export/ledger.csv", page.url()).href)).text();
  const head = csv.split("\n")[0].split(",");
  const line = csv.split("\n").find((l) => l.includes(",people/reply_after-v1,") && l.includes(",resolved,"));
  expect(line, csv).toBeDefined();
  // The question's text holds no comma or quote, so the line splits as it was joined.
  const cells = Object.fromEntries(line!.split(",").map((cell, i) => [head[i], cell]));
  expect(cells.outcome).toBe("1.0833333333333333 hours");
  expect(cells.said).toMatch(/^\d+\.\d+ to \d+\.\d+ hours$/);
});
