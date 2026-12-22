// The Claude panel: one Claude Code session on this computer whose chat window is the
// page. The server runs a stand-in for `claude` (crates/server/tests/fixtures/fake-claude)
// that answers in the CLI's stream-json with no model call.
import { test as base, expect as check, type Page } from "@playwright/test";
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { createInterface } from "node:readline";
import { join } from "node:path";

const expect = check.configure({ timeout: 15000 });
const fake = join(import.meta.dirname, "../../crates/server/tests/fixtures/fake-claude");
// The stand-in's connectors, read each time it starts, as the CLI reads claude.ai's. With
// no file it has none.
const SOURCES = join(mkdtempSync(join(tmpdir(), "rehearsal-agent-sources-")), "sources.json");
process.env.FAKE_CLAUDE_SOURCES = SOURCES;

/** One command to the test server, such as "a minute", which moves its clock. */
type Tell = (command: string) => Promise<void>;
const test = base.extend<{ served: Tell }>({
  served: async ({ page }, use) => {
    const server = spawn("cargo", ["test", "--locked", "-p", "server", "--test", "decision_browser", "--", "--ignored", "--nocapture"], {
      cwd: join(import.meta.dirname, "../.."),
      stdio: ["pipe", "pipe", "inherit"],
      env: { ...process.env, REHEARSAL_CLAUDE: fake },
    });
    const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    const ready = async () => {
      for (;;) {
        const { value, done } = await lines.next();
        if (done) throw new Error("decision server exited");
        if (value.startsWith("ready ")) return value.split(" ");
      }
    };
    try {
      const [, url, token] = await ready();
      await page.goto(new URL("/?token=" + token, url).href);
      await use(async (command) => {
        server.stdin.write(command + "\n");
        await ready();
      });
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

  // Claude's own questions show their choices, not the tool's input. Each question needs
  // an answer: picked choices, your own words, or both.
  const questions = [
    { question: "Which sources should I set up?", header: "Sources", multiSelect: true,
      options: [{ label: "Outlook mail", description: "Threads with people you name" }, { label: "Slack", description: "Channels you name" }] },
    { question: "How far back should I read?", header: "Days", multiSelect: false,
      options: [{ label: "7 days", description: "" }, { label: "30 days", description: "" }] },
  ];
  const posed = await page.request.post(at(page, "/agent/approvals"), { data: { tool_name: "AskUserQuestion", input: { questions } } });
  expect(posed.ok()).toBe(true);
  const ask = side.getByRole("group", { name: "Claude asks" });
  await expect(ask).not.toContainText("{");
  const sourcesQ = ask.getByRole("group", { name: "Which sources should I set up?" });
  const daysQ = ask.getByRole("group", { name: "How far back should I read?" });
  await expect(sourcesQ.getByRole("checkbox")).toHaveCount(2);
  await expect(daysQ.getByRole("radio")).toHaveCount(2);
  await expect(sourcesQ).toContainText("Threads with people you name");
  const send = ask.getByRole("button", { name: "Send answers" });
  await expect(send).toBeDisabled();
  await sourcesQ.getByRole("checkbox", { name: /Outlook mail/ }).check();
  await sourcesQ.getByRole("checkbox", { name: /Slack/ }).check();
  await expect(send).toBeDisabled();
  await daysQ.getByRole("radio", { name: /30 days/ }).check();
  await daysQ.getByRole("textbox", { name: "Your own answer" }).fill("Since Monday");
  await expect(daysQ.getByRole("radio", { name: /30 days/ })).not.toBeChecked();
  await noOverflow(page, "panel question");
  await send.click();
  await expect(ask).toHaveCount(0);
  await expect(log).toContainText("You answered: Which sources should I set up? Outlook mail, Slack. How far back should I read? Since Monday.");
  const told = await (await page.request.get(at(page, `/agent/approvals/${(await posed.json()).id}?wait=0`))).json();
  expect(told).toEqual({ decided: true, allow: true,
    answers: { "Which sources should I set up?": "Outlook mail, Slack", "How far back should I read?": "Since Monday" } });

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

test("the panel lists the sources Claude can read, says where to add one, and checks again", async ({ page, served: _ }) => {
  writeFileSync(SOURCES, JSON.stringify([
    { name: "claude.ai Google Calendar", status: "needs-auth", type: "claudeai-proxy", scope: "claudeai", connects: true },
    { name: "Work Outlook", status: "connected" },
    { name: "Harbor Teams", status: "needs-auth" },
  ]));
  await page.getByRole("button", { name: "Claude", exact: true }).click();
  const side = panel(page);
  await side.getByRole("textbox", { name: "Message to Claude" }).fill("which sources can you read?");
  await side.getByRole("button", { name: "Send" }).click();
  // The calendar was reconnected before the message reached Claude.
  await expect(side.locator(".agent-claude").last()).toHaveText("Claude: " + "Connected now: claude.ai Google Calendar, Work Outlook");

  // A row for each that needs you, with one status and one thing to do; the connected ones
  // on one line.
  const summary = side.locator(".agent-sources summary");
  await expect(summary).toHaveText("Sources Claude can read · 2 connected, 3 need you");
  const rows = side.getByRole("list", { name: "Sources Claude can read" }).locator("> li");
  await expect(rows.locator("> span > b")).toHaveText(["Gmail", "Slack", "Teams"]);
  await expect(rows.locator(".agent-tag")).toHaveText(["Not added", "Not added", "Needs sign-in"]);
  const connected = side.locator(".agent-connected");
  await expect(connected).toHaveText("Connected: Google Calendar, Outlook");
  // Connect opens the steps under the row: which account, where to go and what to press.
  await rows.nth(0).getByRole("button", { name: "Connect Gmail" }).click();
  const steps = side.getByRole("list", { name: "How to connect Gmail" });
  await expect(steps).toContainText("Use the account Claude Code uses here: sam@example.com, Cedar Ridge.");
  await expect(steps).toContainText("Choose Gmail, then Connect.");
  const add = steps.getByRole("link", { name: "Open claude.ai connectors" });
  await expect(add).toHaveAttribute("href", "https://claude.ai/customize/connectors");
  await expect(add).toHaveAttribute("target", "_blank");
  await expect(rows.nth(2)).toContainText("chat · Harbor Teams");
  await expect(rows.nth(2)).toContainText("Sign in with /mcp in Claude Code");
  await expect(rows.nth(2).getByRole("link")).toHaveCount(0);
  await noOverflow(page, "the sources");

  // Gmail added on claude.ai: Check again finds it, on the same conversation.
  writeFileSync(SOURCES, JSON.stringify([
    { name: "claude.ai Google Calendar", status: "needs-auth", type: "claudeai-proxy", scope: "claudeai", connects: true },
    { name: "Work Outlook", status: "connected" },
    { name: "Harbor Teams", status: "needs-auth" },
    { name: "claude.ai Gmail", status: "needs-auth", type: "claudeai-proxy", scope: "claudeai", connects: true },
  ]));
  await side.getByRole("button", { name: "Check again" }).last().click();
  await expect(summary).toHaveText("Sources Claude can read · 3 connected, 2 need you");
  await expect(rows.locator("> span > b")).toHaveText(["Slack", "Teams"]);
  await expect(connected).toHaveText("Connected: Gmail, Google Calendar, Outlook");
  await expect(side.locator(".agent-you, .agent-claude")).toHaveCount(2);

  // Slack added too: coming back to the window checks again by itself.
  writeFileSync(SOURCES, JSON.stringify([
    { name: "claude.ai Google Calendar", status: "needs-auth", type: "claudeai-proxy", scope: "claudeai", connects: true },
    { name: "Work Outlook", status: "connected" },
    { name: "Harbor Teams", status: "needs-auth" },
    { name: "claude.ai Gmail", status: "needs-auth", type: "claudeai-proxy", scope: "claudeai", connects: true },
    { name: "claude.ai Slack", status: "needs-auth", type: "claudeai-proxy", scope: "claudeai", connects: true },
  ]));
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(summary).toHaveText("Sources Claude can read · 4 connected, 1 needs you");
  await side.getByRole("textbox", { name: "Message to Claude" }).fill("which sources now?");
  await side.getByRole("button", { name: "Send" }).click();
  await expect(side.locator(".agent-claude").last()).toHaveText("Claude: " + "Connected now: claude.ai Google Calendar, Work Outlook, claude.ai Gmail, claude.ai Slack");
});

test("one yes covers a source's reads until the reply ends, and a card that runs out is asked again", async ({ page, served: tell }) => {
  writeFileSync(SOURCES, JSON.stringify([
    { name: "claude.ai Gmail", status: "connected", type: "claudeai-proxy", scope: "claudeai",
      tools: [{ name: "get_message", annotations: { readOnly: true } }, { name: "send_message", annotations: {} }] },
  ]));
  await page.getByRole("button", { name: "Claude", exact: true }).click();
  const side = panel(page);
  const log = side.getByRole("log", { name: "Conversation with Claude" });
  await side.getByRole("textbox", { name: "Message to Claude" }).fill("wait for stop");
  await side.getByRole("button", { name: "Send" }).click();
  await expect(side.getByRole("status")).toHaveText("Working");
  // As `rehearsal mcp` asks for each tool Claude uses.
  const ask = async (tool_name: string, input: object) => {
    const made = await page.request.post(at(page, "/agent/approvals"), { data: { tool_name, input } });
    return (await made.json()).id as number;
  };
  const said = async (id: number) => (await page.request.get(at(page, `/agent/approvals/${id}?wait=0`))).json();
  const allowed = { decided: true, allow: true };
  const READ = "mcp__claude_ai_Gmail__get_message";

  // Rehearsal's own read is answered at once. A tool that sends takes a yes for one use.
  expect(await said(await ask("mcp__rehearsal__get_scope", {}))).toEqual(allowed);
  const sending = await ask("mcp__claude_ai_Gmail__send_message", { text: "hi" });
  const send = side.getByRole("group", { name: "Permission for claude_ai_Gmail · send_message" });
  await expect(send.getByRole("button")).toHaveText(["Allow", "Decline"]);
  await send.getByRole("button", { name: "Decline" }).click();
  expect(await said(sending)).toEqual({ decided: true, allow: false });

  // A read offers a second yes, last and not the main button; it names the tool and source.
  const first = await ask(READ, { messageId: "m1" });
  const card = side.getByRole("group", { name: "Permission for claude_ai_Gmail · get_message" });
  await expect(card.getByRole("button")).toHaveText(["Allow", "Decline", "Allow get_message from Gmail until this reply ends"]);
  await expect(card.locator(".btn-p")).toHaveText(["Allow"]);
  await noOverflow(page, "the second yes");
  const until = card.getByRole("button", { name: /until this reply ends/ });
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    const [inner, outer] = [(await until.boundingBox())!, (await card.boundingBox())!];
    expect(inner.x + inner.width, `the second yes stays in its card at ${width}`).toBeLessThanOrEqual(outer.x + outer.width);
  }
  await page.setViewportSize({ width: 1280, height: 900 });
  await until.click();
  await expect(card).toHaveCount(0);
  await expect(log).toContainText("Allowed get_message from Gmail until this reply ends");
  expect(await said(first)).toEqual(allowed);
  expect(await said(await ask(READ, { messageId: "m2" }))).toEqual(allowed);
  await expect(card).toHaveCount(0);

  // Once the reply is over the next read asks again, and a card left alone runs out: the
  // panel says that nothing was imported, and offers to ask again.
  await side.getByRole("button", { name: "Stop" }).click();
  await ask(READ, { messageId: "m3" });
  await expect(card.getByRole("button")).toHaveText(["Allow", "Decline"]);
  for (let minute = 0; minute < 10; minute++) await tell("a minute");
  await expect(card).toHaveCount(0);
  await expect(log).toContainText("No answer in ten minutes, so claude_ai_Gmail · get_message did not run and nothing was imported from it.");
  await noOverflow(page, "a card that ran out");
  const again = side.getByRole("button", { name: "Ask again" });
  await again.click();
  await expect(log.locator('[data-who="you"]').last()).toHaveText(/Ask me again for what you still need/);
  await expect(log.locator('[data-who="claude"]').last()).toHaveText(/You said: .*Ask me again/);
  await expect(again).toHaveCount(0);
});
