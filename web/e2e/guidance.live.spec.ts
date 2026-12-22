// Issue 337 on the production binary and a fresh folder of invented records: a saved guide
// of 3 MB goes in from the page, a chapter is accepted at once, and Compare, Rehearse and a
// person's card cite the points that apply and show what disagrees until it is settled.
import { expect as check, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { shotTheme } from "./shotTheme";

const expect = check.configure({ timeout: 15_000 });
const ROOT = join(import.meta.dirname, "..", "..");
const MAYA = "maya@example.org";
const drawing = `<svg viewBox="0 0 9 9"><path d="${"M0 0L9 9".repeat(130_000)}"/></svg>`;
const GUIDE = `<!doctype html><html><head><title>A field guide to asking</title></head><body>
<h1>Before you ask</h1>
<h2>The request</h2>${drawing}
<p>Move: Put the whole request in one message.<sup><a href="#s1">1</a></sup></p>
<h2>The hour</h2>${drawing}
<p>Move: Ask late in the day.</p>
<h1>After you ask</h1>
<h2>Waiting</h2>${drawing}
<p>Claim: A named date brings a faster answer.</p>
<h1>Sources</h1><ol><li id="s1"><a href="https://example.org/requests">A study of requests</a></li></ol>
</body></html>`;

/** Nothing scrolls the page sideways, and nothing moves by itself. */
async function still(page: Page, width: number) {
  await page.setViewportSize({ width, height: 812 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  expect(await page.evaluate(() => document.getAnimations().filter((a) => a.playState === "running").length)).toBe(0);
}

/** Pictures for a review, in the folder named by GUIDANCE_SHOTS. */
async function shoot(page: Page, name: string) {
  const folder = process.env.GUIDANCE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  for (const theme of ["dark", "light"] as const) {
    await shotTheme(page, theme);
    for (const width of [1280, 375]) {
      await page.setViewportSize({ width, height: 900 });
      await page.screenshot({ path: join(folder, `${name}-${theme}-${width}.png`), fullPage: true });
    }
  }
}

test("a saved guide is accepted by chapter, cited where it applies, and its conflicts are settled", async ({ page }) => {
  test.setTimeout(240_000);
  await page.emulateMedia({ reducedMotion: "reduce" });
  const data = mkdtempSync(join(tmpdir(), "rehearsal-guidance-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  try {
    // Maya writes in the morning, on this machine's clock.
    const morning = (ago: number) => {
      const at = new Date();
      at.setDate(at.getDate() - ago);
      at.setHours(9, 0, 0, 0);
      return at.toISOString().slice(0, 19) + "Z";
    };
    const records = [2, 3, 4, 5, 6, 7].map((ago) => ({
      type: "message", native_id: "m" + ago, thread_id: "gauges-" + ago, source_ts: morning(ago), subject: "Gauges",
      is_from_self: false, sender_id: MAYA, body_text: "An invented note about the river.",
      recipients: { to: ["sam@example.com"], cc: [] },
    }));
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "person", MAYA]);
    cli(["ingest", "--stdin"], JSON.stringify({ source: "demo-mail", account_id: "sam@example.com", records }));
    cli(["intake"], ["Maya works on the river survey.", "person", "Maya", "I asked Maya for a date.", "When a date was asked for",
      "Replied that afternoon", MAYA, "demo-mail", "yes", ""].join("\n"));
    const file = join(data, "Asking well.html");
    writeFileSync(file, GUIDE);
    check(GUIDE.length).toBeGreaterThan(3_000_000);
    const home = cli(["up"]).match(/Open the screens: (\S+)/)![1];
    await page.goto(home);

    // 1. The page as saved, from the page.
    await page.goto(new URL("/world?methods=1", page.url()).href);
    const methods = page.locator('[data-panel="world.methods"]');
    await methods.getByRole("button", { name: "Add a method" }).click();
    await methods.getByLabel(/Guide as saved/).setInputFiles(file);
    await expect(methods.getByLabel("Method name")).toHaveValue("Asking well");
    await expect(methods.getByLabel("Text or recalled guidance")).toHaveCount(0);
    await methods.getByRole("button", { name: "Draft statements" }).click();
    const guide = methods.getByRole("region", { name: "Asking well" });
    await expect(guide.getByRole("heading", { level: 5 })).toHaveText(["The request", "The hour", "Waiting"]);

    // 2. A chapter at once, after seeing its points.
    await guide.getByText("Accept all 2 drafts").click();
    const chapter = guide.getByRole("form", { name: "Accept Before you ask" });
    await expect(chapter.getByRole("listitem")).toHaveCount(2);
    await chapter.getByLabel("All of them apply to").selectOption("kind:people/person");
    await chapter.getByRole("button", { name: "Accept 2 drafts" }).click();
    await expect(guide.locator("header").first()).toContainText("1 draft · 2 accepted");
    await guide.locator(".point-list, button").getByText("Put the whole request in one message.").first().click();
    await expect(methods.locator(".method")).toContainText("For the whole request at once");
    await still(page, 375);
    await still(page, 320);
    await shoot(page, "methods");

    // Another guide says the opposite.
    const other = join(data, "Small steps.txt");
    writeFileSync(other, "# Asking\n## Steps\nMove: Ask in two steps.\n");
    cli(["methods", "draft", other]);
    const points = (JSON.parse(cli(["methods", "list", "--json"])) as { statements: { id: string; text: string }[] }).statements;
    const steps = points.find((p) => p.text.includes("two steps"))!.id;
    await page.evaluate(async (id) => {
      const body = JSON.stringify({ accept: true, tie: { type: "kind", id: "people/person" } });
      const reply = await fetch("/methods/" + id, { method: "POST", headers: { "content-type": "application/json" }, body });
      if (!reply.ok) throw new Error(await reply.text());
    }, steps);

    // 3. Compare shows both conflicts, each side with its citation or its records.
    await page.setViewportSize({ width: 1280, height: 900 });
    const decision = "Should I ask Maya for the gauge readings?";
    const situation = cli(["recommend", decision, "--about", "maya", "--wait", "60"]).match(/sit-\w+/)![0];
    await page.goto(new URL("/s/" + situation, page.url()).href);
    const behind = page.getByRole("region", { name: "Behind this comparison" });
    const size = behind.getByRole("region", { name: "These disagree: How much to ask at once" });
    await expect(size.locator(".guide-cite summary")).toHaveText([
      "Guide · Small steps › Asking › Steps",
      "Guide · Asking well › Before you ask › The request",
    ]);
    await expect(size).toContainText("The guides disagree");
    await size.getByText("Asking well › Before you ask › The request").click();
    await expect(size.locator("details[open] q")).toHaveText(["Move: Put the whole request in one message."]);
    await expect(size.getByRole("link", { name: "https://example.org/requests" })).toHaveAttribute("target", "_blank");
    const hour = behind.getByRole("region", { name: "These disagree: Time of day" });
    await expect(hour.locator("[data-followed]")).toContainText("Early in the day");
    await expect(hour.locator(".record-fact")).toContainText(/Their records · 6 records for, 0 against/);
    await expect(hour).toContainText("Maya's own records come before a guide.");
    await expect(behind).toContainText("does not change a simulated share");
    await shoot(page, "compare");
    await still(page, 375);
    await still(page, 320);
    await page.setViewportSize({ width: 1280, height: 900 });

    // 4. Settle one, here. It is remembered, and only the side you chose is cited as used.
    await size.getByText("Settle this").click();
    await size.getByRole("button", { name: "Prefer one step at a time for Maya" }).click();
    await expect(size.locator("[data-followed]")).toContainText("One step at a time");
    await expect(size).toContainText("Settled");
    const take = page.locator('[data-panel="compare.take"]');
    await take.getByRole("radio", { name: /send them the message now/i }).check();
    await take.getByText("Guidance used").click();
    await expect(take.getByRole("checkbox")).toHaveCount(1);
    await expect(take.locator(".guide-cite")).toContainText("Small steps › Asking › Steps");
    await expect(take).toContainText("does not change a simulated share");

    // 5. Rehearse checks the draft against the same point.
    await page.goto(new URL("/chat/maya?situation=" + situation + "&choice=" + encodeURIComponent("people/person_send_now"), page.url()).href);
    await page.getByLabel("Your draft").fill("Could you send the readings? Could you also send the map?");
    await page.getByRole("button", { name: "Practise draft" }).click();
    const notes = page.getByRole("region", { name: "Check your draft against your guides" });
    await expect(notes).toContainText("Ask in two steps.");
    await expect(notes).toContainText("Your draft asks for 2 things at once. That goes against this point.");
    await shoot(page, "rehearse");
    await still(page, 375);
    await still(page, 320);
    await page.setViewportSize({ width: 1280, height: 900 });

    // 6. The next step on Maya's card cites it too, and nothing is said where none applies.
    await page.goto(new URL("/world/person/maya", page.url()).href);
    const next = page.getByRole("region", { name: "What your guides say about the next step" });
    await expect(next.locator("p", { hasText: /^Ask in two steps\.$/ })).toHaveCount(1);
    await expect(next.locator(".guide-cite")).toHaveCount(3);
    await expect(next).toContainText("Small steps › Asking › Steps");
    await shoot(page, "card");
    await still(page, 375);
    await still(page, 320);
    expect(errors).toEqual([]);
  } finally {
    try {
      cli(["down"]);
    } finally {
      rmSync(data, { recursive: true, force: true });
    }
  }
});
