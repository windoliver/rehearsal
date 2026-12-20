// The Claude panel: one Claude Code session on this computer whose chat window is the
// page. The server runs a stand-in for `claude` (crates/server/tests/fixtures/fake-claude)
// that answers in the CLI's stream-json with no model call.
import { test as base, expect as check, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { join } from "node:path";

const expect = check.configure({ timeout: 15000 });
const fake = join(import.meta.dirname, "../../crates/server/tests/fixtures/fake-claude");

const test = base.extend<{ served: void }>({
  served: async ({ page }, use) => {
    const server = spawn("cargo", ["test", "--locked", "-p", "server", "--test", "decision_browser", "--", "--ignored", "--nocapture"], {
      cwd: join(import.meta.dirname, "../.."),
      stdio: ["pipe", "pipe", "inherit"],
      env: { ...process.env, REHEARSAL_CLAUDE: fake },
    });
    const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    try {
      for (;;) {
        const { value, done } = await lines.next();
        if (done) throw new Error("decision server exited");
        if (!value.startsWith("ready ")) continue;
        const [, url, token] = value.split(" ");
        await page.goto(new URL("/?token=" + token, url).href);
        break;
      }
      await use();
      expect(errors).toEqual([]);
    } finally {
      server.stdin.end();
    }
  },
});
test.describe.configure({ timeout: 480_000 });

const at = (page: Page, path: string) => new URL(path, page.url()).href;
const panel = (page: Page) => page.getByRole("complementary", { name: "Claude" });

async function noOverflow(page: Page, name: string) {
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth), `${name} at ${width}`).toBeLessThanOrEqual(width);
    const box = (await panel(page).boundingBox())!;
    expect(Math.round(box.width), `${name} fills the phone at ${width}`).toBe(width);
  }
  await page.setViewportSize({ width: 1280, height: 900 });
}

test("the Claude panel runs one session beside the screens: say, answer, approve, and ask from a hand-off", async ({ page, served: _ }) => {
  await page.getByRole("button", { name: "Claude", exact: true }).click();
  const side = panel(page);
  await expect(side).toBeVisible();
  await expect(side.getByRole("status")).toHaveText("Not started");
  await expect(side).toContainText("one Claude Code session on this computer");

  // Beside the screen, not over it: the screen keeps its width and stays usable.
  const main = (await page.locator("main").boundingBox())!;
  const box = (await side.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(main.x + main.width - 1);
  expect(Math.round(box.x + box.width)).toBe(1280);

  const message = side.getByRole("textbox", { name: "Message to Claude" });
  await message.fill("hello there");
  await message.press("Enter");
  const log = side.getByRole("log", { name: "Conversation with Claude" });
  await expect(log.locator('[data-who="you"]')).toHaveText(/hello there/);
  await expect(log.locator('[data-who="claude"]')).toHaveText(/You said: hello there/);
  await expect(side.getByRole("status")).toHaveText("Ready");
  await expect(message).toHaveValue("");

  // A tool that needs your permission asks here, and your answer is shown.
  const asked = await page.request.post(at(page, "/agent/approvals"), { data: { tool_name: "Bash", input: { command: "ls ~/Documents" } } });
  expect(asked.ok()).toBe(true);
  const card = side.getByRole("group", { name: "Permission for Bash" });
  await expect(card).toContainText("ls ~/Documents");
  await card.getByRole("button", { name: "Allow" }).click();
  await expect(card).toHaveCount(0);
  await expect(log).toContainText("Allowed Bash: ls ~/Documents");
  const { id } = await asked.json();
  const answer = await (await page.request.get(at(page, `/agent/approvals/${id}?wait=0`))).json();
  expect(answer).toEqual({ decided: true, allow: true });

  // A yes a tool asks through Claude, such as reading a source, is answered here too,
  // and Claude carries on with the answer.
  await message.fill("please ask me");
  await message.press("Enter");
  const question = side.getByRole("group", { name: "Question from rehearsal" });
  await expect(question).toContainText("Question from Rehearsal");
  await expect(question).toContainText("May Rehearsal read your messages with Maya from the last 7 days?");
  await question.getByRole("button", { name: "Yes" }).click();
  await expect(question).toHaveCount(0);
  await expect(log.locator('[data-who="claude"]').last()).toHaveText(/You answered: .*"accept".*"yes": true/);
  await expect(log).toContainText("Answered yes: May Rehearsal read");

  // Another screen keeps the same conversation.
  await page.getByRole("link", { name: "Sources" }).first().click();
  await expect(page).toHaveURL(/\/sources/);
  await expect(log.locator('[data-who="claude"]').first()).toHaveText(/You said: hello there/);
  await noOverflow(page, "panel");

  // A hand-off to an agent now runs here first, in the same session.
  await page.getByRole("button", { name: "Commands" }).click();
  await page.getByRole("button", { name: /Start with Claude Code or Codex/ }).click();
  await page.getByRole("button", { name: "Ask Claude here" }).click();
  await expect(page.getByRole("dialog", { name: "Commands" })).toBeHidden();
  await expect(log.locator('[data-who="claude"]').last()).toContainText("You said: Help me set up Rehearsal.");
  const said = await (await page.request.get(at(page, "/view/agent"))).json();
  expect(said.items.filter((i: { who: string }) => i.who === "you")).toHaveLength(3);

  await side.getByRole("button", { name: "Close" }).click();
  await expect(side).toHaveCount(0);
  await page.getByRole("button", { name: "Claude", exact: true }).click();
  await expect(log.locator('[data-who="claude"]')).toHaveCount(3);
});
