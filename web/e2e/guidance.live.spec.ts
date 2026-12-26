// Issue 337 on the production binary and a fresh folder of invented records: a saved guide
// of 3 MB goes in from the page, a chapter is accepted at once, and Compare, Rehearse and a
// person's card cite the points that apply and show what disagrees until it is settled. A
// whole guide is accepted at once too, and a reply opens with the few of its methods that
// fit the message and with what the records hold about the same thing.
import { expect as check, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
    await expect(guide.locator("summary").first()).toContainText("1 draft · 2 accepted");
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
    await expect(take.getByRole("checkbox")).toHaveCount(1);
    await expect(take.locator(".guide-cite")).toContainText("Small steps › Asking › Steps");
    await expect(take).toContainText("does not change a simulated share");

    // 5. Rehearse checks the draft against the same point. Until you practise one, the
    // points are there to read first, also once the page knows that no model suggests a draft.
    await page.goto(new URL("/chat/maya?situation=" + situation + "&choice=" + encodeURIComponent("people/person_send_now"), page.url()).href);
    const heading = page.locator('[data-panel="rehearse.notes"]').getByRole("heading").first();
    await page.getByLabel("Your draft").fill("Could you send the readings? Could you also send the map?");
    await expect(page.getByRole("button", { name: "Practise draft" })).toBeEnabled();
    await expect(heading).toHaveText("Before you write");
    await page.getByRole("button", { name: "Practise draft" }).click();
    await expect(heading).toHaveText("Notes on your wording");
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
    await page.setViewportSize({ width: 1280, height: 900 });

    // 7. A guide says when it was added, and one you no longer want goes with its points.
    await page.goto(new URL("/world?methods=1", page.url()).href);
    const old = methods.getByRole("region", { name: "Small steps", exact: true });
    await expect(old.locator("summary").first()).toHaveText(/^Small steps1 accepted · added \d+ \w+/);
    await old.getByText("Remove this guide").click();
    await expect(old).toContainText("This takes out all its points, also those you accepted.");
    await old.getByRole("button", { name: "Remove Small steps" }).click();
    await expect(old).toHaveCount(0);
    await expect(guide).toHaveCount(1);
    await page.goto(new URL("/world/person/maya", page.url()).href);
    await expect(next.locator(".guide-cite")).toHaveCount(2);
    await expect(next).not.toContainText("Small steps");
    expect(errors).toEqual([]);
  } finally {
    try {
      cli(["down"]);
    } finally {
      rmSync(data, { recursive: true, force: true });
    }
  }
});

test("a reply opens with the method that fits it and with what your records hold about it", async ({ page }) => {
  test.setTimeout(240_000);
  await page.emulateMedia({ reducedMotion: "reduce" });
  const data = mkdtempSync(join(tmpdir(), "rehearsal-reply-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], {
      encoding: "utf8", input,
      // The Claude panel opens here, with the stand-in: no test calls a model.
      env: { ...process.env, REHEARSAL_CLAUDE: join(ROOT, "crates/server/tests/fixtures/fake-claude") },
    });
  const ME = "sam@example.com";
  const at = (hours: number) => new Date(Date.now() - hours * 3_600_000).toISOString().slice(0, 19) + "Z";
  const mail = (id: string, hours: number, from: string, body_text: string) => ({
    type: "message", native_id: id, thread_id: id, source_ts: at(hours), sender_id: from, is_from_self: from === ME,
    recipients: { to: [from === ME ? MAYA : ME], cc: [] }, body_text,
  });
  const asked = "When will the gauge survey be ready?";
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  try {
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "all"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: ME,
      records: [
        ...Array.from({ length: 60 }, (_, n) => mail("shelf-" + n, 200 + n, MAYA, `Shelf ${n} is dusted.`)),
        mail("late", 72, "tomas@example.org", "The gauge survey starts a week late."),
        mail("map", 20, MAYA, "Could you send me the river map?"),
        mail("away", 10, MAYA, `I'm on leave ${at(-24).slice(0, 10)} to ${at(-96).slice(0, 10)}.`),
        mail("asked", 2, MAYA, asked),
        { type: "event", native_id: "walk", source_ts: at(48), organiser: ME, title: "Harbour walk",
          start: at(-26), end: at(-27), attendees: [MAYA, ME] },
      ],
    }));
    cli(["intake"], ["Maya works on the river survey.", "person", "Maya", "I asked Maya for a date.", "When a date was asked for",
      "Replied that afternoon", MAYA, "demo-mail", "yes", ""].join("\n"));
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);

    // 1. A guide from the page, and all of it accepted at once, after seeing its points.
    await page.goto(new URL("/world?methods=1", page.url()).href);
    const methods = page.locator('[data-panel="world.methods"]');
    await methods.getByRole("button", { name: "Add a method" }).click();
    await methods.getByLabel(/Guide as saved/).setInputFiles({
      name: "Reply field guide.html", mimeType: "text/html",
      buffer: readFileSync(join(ROOT, "crates/intake/tests/fixtures/reply-guide.html")),
    });
    await methods.getByRole("button", { name: "Draft statements" }).click();
    const guide = methods.getByRole("region", { name: "Reply field guide" });
    await guide.getByText(/^Accept all \d+ drafts of this guide$/).click();
    const whole = guide.getByRole("form", { name: "Accept Reply field guide" });
    await expect(whole.locator(".accept-list > b")).toHaveText([
      "Say when it will be done", "Say no and keep the door open", "Ask again without pressing",
    ]);
    await whole.getByLabel("All of them apply to").selectOption("kind:people/person");
    await shoot(page, "whole-guide");
    await whole.getByRole("button", { name: /^Accept \d+ drafts$/ }).click();
    await expect(guide.locator("summary").first()).toContainText(/^Reply field guide\d+ accepted/);
    const points = Number((await guide.locator("summary").first().innerText()).match(/(\d+) accepted/)![1]);
    await still(page, 375);
    await still(page, 320);
    await page.setViewportSize({ width: 1280, height: 900 });

    // 2. Maya's ask on Today opens the reply with the method for it, whole and cited.
    await page.goto(new URL("/", page.url()).href);
    const row = page.locator("#my-actions li").filter({ hasText: asked });
    await expect(row).toHaveCount(1, { timeout: 30_000 });
    // What comes stands there by itself, from the calendar and from what people wrote.
    const coming = page.locator('[data-panel="today.checkins"]');
    await expect(coming.getByRole("heading")).toHaveText(/^Coming up\s*Next 7 days$/);
    await expect(coming.getByRole("listitem").filter({ hasText: "Harbour walk" })).toHaveText(/^\w+ \d+ \w+ \d\d:\d\d\s*Harbour walk · Maya$/);
    await expect(coming.getByRole("listitem").filter({ hasText: "is away" })).toHaveText(/^\d+ \w+ to \d+ \w+\s*Maya is away$/);
    await row.getByRole("link", { name: "Rehearse a reply" }).click();
    const suggested = page.getByRole("region", { name: "What your guides suggest here" });
    await expect(page.locator('[data-panel="rehearse.notes"]').getByRole("heading").first()).toHaveText("Before you write");
    const first = suggested.locator(".guide-points > li").first();
    await expect(first.locator("> .src")).toHaveText("They ask when it will be done");
    await expect(first.locator("ol > li")).toHaveText([
      "Ask what waits for the date on their side.",
      "Give the range, and the day you will know more.",
      "Write to them on that day, also when nothing has changed.",
    ]);
    await expect(first).toContainText("You can say: I expect the gauges between the 10th and the 20th.");
    await expect(first).toContainText("Avoid: Naming the hopeful day to end the conversation.");
    await expect(first.locator(".guide-cite summary")).toContainText(
      "Guide · Reply field guide › Say when it will be done › Typical situations / The mill asks when its gauges will be ready",
    );
    await expect(suggested).toContainText(`The closest fits of ${points} points you accepted.`);
    expect(await suggested.locator(".guide-points > li").count()).toBeLessThanOrEqual(3);

    // 3. What the records hold, without asking: each fact with its source and its day.
    const facts = page.locator('[data-panel="rehearse.facts"]');
    await expect(facts.getByRole("heading")).toHaveText(/^Worth knowing\s*From your records$/);
    await expect(facts.getByRole("listitem")).toHaveText([
      /^Maya is away \d+ \w+.* to \d+ \w+.*\. Reply estimates do not allow for that\. I'm on leave .*demo-mail · /,
      /^The gauge survey starts a week late\.Tomas@?.*demo-mail · \d+ \w+ · also about gauge, survey$/i,
      /^You owe Maya: Could you send me the river map\?No date · Rehearse a reply$/,
      /^You meet Maya on \w+ \d+ \w+ \d\d:\d\d, but Maya is away \d+ \w+.* to \d+ \w+.*\.Calendar · Harbour walk$/,
    ]);
    await shoot(page, "reply");
    await still(page, 375);
    await still(page, 320);
    await page.setViewportSize({ width: 1280, height: 900 });

    // The same goes to Claude's message box, and no further until you press Send.
    await page.getByLabel("Your draft").fill("I will look into it.");
    await page.getByRole("button", { name: "Ask Claude" }).click();
    const side = page.getByRole("complementary", { name: "Claude" });
    const box = side.getByRole("textbox", { name: "Message to Claude" });
    await expect(box).toBeFocused();
    await expect(box).toHaveValue(/^Help me answer Maya\.\nThey wrote: “When will the gauge survey be ready\?”\n- Maya is away /);
    const put = await box.inputValue();
    expect(put).toContain("My draft: “I will look into it.”");
    await expect(side).toContainText("It goes to Claude when you press Send.");
    const panel = await (await page.request.get(new URL("/view/agent", page.url()).href)).json();
    expect(panel.items).toEqual([]);
    // Asked again, the same words are not put twice.
    await page.getByRole("button", { name: "Ask Claude" }).click();
    await expect(box).toHaveValue(put);
    await shoot(page, "reply-ask-claude");
    await side.getByRole("button", { name: "Close" }).click();

    // 4. A practised draft is checked against the point that fits what it does.
    await page.getByLabel("Your draft").fill("Sorry, I cannot take this on before June.");
    await page.getByRole("button", { name: "Practise draft" }).click();
    const checked = page.getByRole("region", { name: "Check your draft against your guides" });
    await expect(checked).toContainText("Say no in the first line, with the reason.", { timeout: 30_000 });
    await expect(checked.getByText("You say no", { exact: true })).toHaveCount(1);
    await expect(facts.getByRole("listitem")).toHaveCount(4);
    await shoot(page, "reply-checked");

    // 5. A fact leads to its record.
    await facts.getByRole("listitem").filter({ hasText: "starts a week late" }).getByRole("link").click();
    await expect(page).toHaveURL((url) => url.pathname === "/sources" && url.searchParams.has("record"));
    await expect(page.locator("main")).toContainText("The gauge survey starts a week late.");
    // 6. Her card says when you meet next.
    await page.goto(new URL("/world/person/maya", page.url()).href);
    await expect(page.locator("main")).toContainText(/You meet next on \w+ \d+ \w+ \d\d:\d\d · Harbour walk/);
    expect(errors).toEqual([]);
  } finally {
    try {
      cli(["down"]);
    } finally {
      rmSync(data, { recursive: true, force: true });
    }
  }
});
