import { expect, type Page } from "@playwright/test";

/** The request a new agent chat opens with, read from the deep link. */
export async function agentRequest(page: Page): Promise<string> {
  const href = await page.getByRole("link", { name: "Open in Claude Code" }).getAttribute("href");
  return decodeURIComponent(href!.split("&q=")[1]);
}

// Inspect the OS handoff without opening another application from a browser test.
// The offline tour is read before anything is installed, so a new chat in the checkout
// is its first step.
export async function checkNewChatLinks(page: Page, request: RegExp) {
  const prompt = page.getByLabel("Copy this request to your agent");
  await expect(prompt).toBeVisible();
  await expect(prompt).toHaveValue(request);
  await deepLinks(page, await prompt.inputValue());
}

// First run in one chat, sentence 6: in the app, the line to paste into the chat already
// open comes first. For a first decision it is the start command; otherwise it is the
// request itself. The deep links to a new chat stay below as a fallback, carrying the
// whole request.
export async function checkAgentLinks(page: Page, request: RegExp) {
  const paste = page.getByLabel("Paste this in the chat you already have open");
  await expect(paste).toBeVisible();
  const text = await agentRequest(page);
  expect(text).toMatch(request);
  if (/first decision/.test(text)) {
    await expect(paste).toHaveValue("/rehearsal:start");
    await expect(page.getByText("$rehearsal-start", { exact: true })).toBeVisible();
  } else {
    await expect(paste).toHaveValue(text);
  }
  const lines = await page.locator(".agent-request").evaluate((el) =>
    [...el.querySelectorAll("label, a.btn")].map((e) => e.textContent),
  );
  expect(lines, "the line to paste comes before a new chat").toEqual([
    "Paste this in the chat you already have open",
    "Open in Claude Code",
    "Open in Codex",
  ]);
  await deepLinks(page, text);
}

async function deepLinks(page: Page, text: string) {
  const encoded = encodeURIComponent(text);
  await expect(page.getByRole("link", { name: "Open in Claude Code" })).toHaveAttribute(
    "href",
    `claude-cli://open?repo=windoliver/rehearsal&q=${encoded}`,
  );
  await expect(page.getByRole("link", { name: "Open in Codex" })).toHaveAttribute(
    "href",
    `codex://new?originUrl=https%3A%2F%2Fgithub.com%2Fwindoliver%2Frehearsal.git&prompt=${encoded}`,
  );
  expect(text).not.toMatch(/token=|127\.0\.0\.1|demo-mail|@example\.|\/Users\/|\/tmp\//);
}
