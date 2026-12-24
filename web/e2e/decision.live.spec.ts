import { removeFolder } from "./folder";
import { unfold } from "./walk";
import { shotTheme } from "./shotTheme";
import { test as base, expect as check, type Page } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { createInterface } from "node:readline";
import { join } from "node:path";

const expect = check.configure({ timeout: 15000 });
const test = base.extend<{ change: (step: string) => Promise<number> }>({
  change: async ({ page }, use) => {
    const server = spawn("cargo", ["test", "--locked", "-p", "server", "--test", "decision_browser", "--", "--ignored", "--nocapture"], {
      cwd: join(import.meta.dirname, "../.."),
      stdio: ["pipe", "pipe", "inherit"],
    });
    const lines = createInterface({ input: server.stdout })[Symbol.asyncIterator]();
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    async function change(step: string) {
      if (step) server.stdin.write(step + "\n");
      for (;;) {
        const { value, done } = await lines.next();
        if (done) throw new Error("decision server exited");
        if (!value.startsWith("ready ")) continue;
        const [, url, token, calls] = value.split(" ");
        if (!step || step === "restart") await page.goto(new URL("/?token=" + token, url).href);
        return Number(calls);
      }
    }
    try {
      await change("");
      await use(change);
      expect(errors).toEqual([]);
    } finally {
      server.stdin.end();
    }
  },
});
test.describe.configure({ timeout: 480_000 });

test("a project without a common outcome can be reviewed without waiting for a nonexistent simulation", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-project-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  try {
    cli(["intake"], "A design review.\nthing\nCedar\nwork/project\nA milestone slips\nDesign team\nWill it land on time?\nCalendar\nyes\n");
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.getByRole("button", { name: "Describe what happened" }).click();
    await page.getByLabel(/in your words/).fill("Check on the Cedar milestone?");
    await page.getByRole("button", { name: "Find people and decisions" }).click();
    await page.getByRole("button", { name: "Confirm and save" }).click();
    const card = page.getByRole("article").filter({ hasText: "Cedar milestone" });
    await expect(card).toContainText("no shared outcome");
    await expect(card).not.toContainText(/Waiting for simulation|name the lead/);
    await card.getByRole("link", { name: "Compare choices" }).click();
    const outcomes = page.locator('[data-panel="compare.outcomes"]');
    await expect(outcomes).toContainText("no shared outcome");
    await expect(page.locator("main")).not.toContainText(/Waiting for|name the lead/);
    await expect(page.locator('[data-panel="compare.take"]')).toContainText("without a forecast");
    await expect(page.getByRole("button", { name: "I’m taking this" }).first()).toBeEnabled();
    await expect.soft(page.getByRole("link", { name: "Rehearse" })).toHaveCount(0, { timeout: 500 });
    await page.getByRole("link", { name: "Today", exact: true }).first().click();
    await expect(page.getByRole("article")).toContainText("no shared outcome");
    await expect(page.getByRole("article")).not.toContainText("name the lead");
    await expect.soft(page.getByRole("link", { name: "Rehearse" })).toHaveCount(0, { timeout: 500 });
    const chat = await page.request.get(new URL("/view/rehearse/cedar", page.url()).href);
    expect.soft(chat.status()).toBe(400);
    const start = await page.request.post(new URL("/rehearse", page.url()).href, { data: { person: "cedar" } });
    expect(start.status()).toBe(400);
  } finally {
    await page.close();
    cli(["down"]);
    // The server can still be closing its database when down returns.
    removeFolder(data);
  }
});
const replyTiming = /how long until they reply/i;
async function capture(page: Page, name: string) {
  const desktop = page.viewportSize()!;
  async function shot(label: string) {
    if (!process.env.DECISION_SHOTS) return;
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({
      path: join(import.meta.dirname, "../shots/live/decision-" + name + "-" + label + ".png"),
      fullPage: true,
      animations: "disabled",
    });
  }
  if (process.env.DECISION_SHOTS) {
    await shotTheme(page, "light");
    await shot("light");
    await shotTheme(page, "dark");
    await shot("dark");
    await shotTheme(page, "light");
  }
  for (const width of [390, 320]) {
    await page.setViewportSize({ width, height: 844 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth), name).toBeLessThanOrEqual(width);
    if (name === "compare") {
      const bars = page.locator(".cmp .ivl");
      await expect(bars).toHaveCount(3);
      // The last click left the page somewhere below. All of these fit from the first on.
      await page.locator(".cmp").evaluate((all) => all.scrollIntoView());
      for (const bar of await bars.all()) await expect(bar).toBeInViewport({ ratio: 1 });
      await expect(page.getByText(/no past results to check this forecast against yet/)).toBeInViewport();
      const timing = page.locator(".cmp").getByText(replyTiming);
      await button(page, "Show other outcomes").click();
      await expect(timing).toBeVisible();
      await button(page, "Hide other outcomes").click();
      await expect(timing).toBeHidden();
    }
    if (name === "runs") {
      await expect(page.locator(".tl .glyph").last()).toBeVisible();
      await expect(page.locator('[data-panel="runs.tree"]')).not.toContainText("people/replied");
    }
    if (width === 390 && ["today", "compare", "taken", "runs", "rehearse", "describe", "evidence", "draft-reference", "confirmed-draft", "guess", "guesses", "future-named", "future-played", "future-sign", "rounds"].includes(name)) await shot("phone");
  }
  await page.setViewportSize(desktop);
}
const button = (p: Page, name: string) => p.getByRole("button", { name, exact: true });
const link = (p: Page, name: string) => p.getByRole("link", { name, exact: true });
const draft = "Can we move the launch by two weeks?";
const forbidden = /Friday|Stored reply|Simulated · sample|Replies by stance|Possible replies|"predictions"|"spread"|"stance"|"samples"|Re-run 20 samples/;
async function practise(page: Page, person: string) {
  await page.goto(new URL("/chat/" + person, page.url()).href);
  await page.getByLabel("Your draft").fill(draft);
  await button(page, "Practise draft").click();
  // A controlled textarea can already match the draft before creation finishes.
  await expect(page).toHaveURL(/\/chat\/[^?]+\?id=reh-[a-f0-9]+$/);
  await expect(page.locator(".msg.me").getByText(draft, { exact: true })).toBeVisible();
}
async function closed(page: Page) {
  await expect(page.locator(".msg.me").getByText(draft, { exact: true })).toBeVisible();
  await expect(page.locator("main")).not.toContainText(forbidden);
  await expect(page.locator("main")).toContainText(/practice/i);
}
test("299 replies, failure, pass and rollback on saved turns, Runs, history and forks", async ({ page, change }) => {
  for (const who of ["dee", "cal"]) {
    await practise(page, who);
    await closed(page);
    if (who === "dee") {
      await expect(page.getByText(/299 of 300 replies/)).toHaveCount(1);
      await capture(page, "practice");
    }
    const savedId = new URL(page.url()).searchParams.get("id");
    for (const path of ["/view/rehearse/" + who + "/" + savedId, "/view/runs/" + savedId + "/1"]) {
      const response = await page.request.get(new URL(path, page.url()).href);
      const raw = await response.text();
      expect(response.status(), path + " · " + raw).toBe(200);
      expect(raw).toContain(draft);
      expect(raw).not.toMatch(forbidden);
    }
    await link(page, "Open in Runs").click();
    await closed(page);
    await button(page, "Fork from a step").click();
    await expect(page).toHaveURL(/\/chat\//);
    await closed(page);
  }
  await practise(page, "ann");
  await expect(page.locator("main")).toContainText("Friday");
  const mine = await page.locator(".msg.me").boundingBox();
  const reply = await page.locator(".msg:not(.me)").boundingBox();
  expect(mine!.x).toBeGreaterThan(reply!.x);
  await capture(page, "rehearse");
  await button(page, "Ask about Ann").click();
  await page.getByLabel("Question about past records").fill("Which week?");
  await button(page, "Ask").click();
  await expect(page.locator("main")).toContainText("Which week, at the latest?");
  await expect(page.locator("main")).not.toContainText("ann-1");
  await button(page, "Talk to Ann").click();
  await button(page, "Edit draft").click();
  await expect(page.getByLabel("Your draft")).toHaveValue(draft);
  await expect(page.getByLabel("Your draft")).toBeFocused();
  await button(page, "Re-run 20 samples").click();
  await expect(page.locator("main")).toContainText("Draw 2");
  const saved = new URL(page.url());
  const id = saved.searchParams.get("id")!;
  await link(page, "Open in Runs").click();
  const run = new URL(page.url());
  await expect(page.locator("main")).toContainText("Friday");
  for (const path of ["/view/rehearse/ann/" + id, "/view/runs/" + id + "/1"]) {
    const response = await page.request.get(new URL(path, page.url()).href);
    const { turns } = await response.json();
    const predictions = turns[0].reply.predictions;
    expect(predictions.samples).toBe(20);
    await expect(page.locator("main")).toContainText(predictions.shown.says);
  }
  await button(page, "Fork from a step").click();
  await expect(page).toHaveURL(/\/chat\/ann/);
  await expect(page.locator("main")).toContainText("Friday");
  await expect(page).not.toHaveURL(saved.href);
  for (const step of ["B", "C", "A", "restart", "before"]) {
    expect(await change(step)).toBe(40);
    if (step === "B") await closed(page);
    for (const url of [saved, run]) {
      await page.goto(new URL(url.pathname + url.search, page.url()).href);
      await closed(page);
    }
    await button(page, "Fork from a step").click();
    await expect(page).toHaveURL(/\/chat\//);
    await closed(page);
    await page.goBack();
    await expect(page).toHaveURL(/\/runs\/1/);
    await closed(page);
    for (const path of ["/rehearse/" + id, "/rehearse/" + id + "/turns/1", "/view/runs/" + id + "/1", "/view/rehearse/ann/" + id]) {
      const res = await page.request.get(new URL(path, page.url()).href);
      expect(res.ok(), path).toBeTruthy();
      const text = await res.text();
      expect(text).toContain(draft);
      expect(text).not.toMatch(forbidden);
    }
    const res = await page.request.post(new URL("/rehearse/" + id + "/resample", page.url()).href, { data: {} });
    expect(res.status()).toBe(409);
  }
  expect(await change("pass")).toBe(40);
  await page.reload();
  await expect(page.locator(".msg.me").getByText(draft, { exact: true })).toBeVisible();
  await expect(page.locator("main")).not.toContainText("Friday");
  await page.goto(new URL(saved.pathname + saved.search, page.url()).href);
  await expect(page.locator(".msg.me")).toContainText(draft);
  await expect(page.locator("main")).not.toContainText("Friday");
  await expect(page.locator(".dist")).toHaveCount(0);
  await expect(button(page, "Re-run 20 samples")).toBeEnabled();
  await button(page, "Re-run 20 samples").click();
  await expect(page.locator(".msg:not(.me)")).toContainText("Friday");
  await practise(page, "ann");
  await expect(page.locator("main")).toContainText("Friday");
});
test("Today to Compare, a simulation, a taken choice and its Ledger entry", async ({ page, change }) => {
  await button(page, "Describe what happened").click();
  await page.getByLabel(/in your words/).fill("Ann needs a new launch date");
  await button(page, "Find people and decisions").click();
  await button(page, "Confirm and save").click();
  // For you repeats the question of the decision it suggests, so count on the card.
  const added = page.getByRole("article").filter({ has: page.getByRole("heading", { name: "Ann needs a new launch date" }) });
  await expect(added).toBeVisible();
  await expect(added.getByText("Ann needs a new launch date", { exact: true })).toHaveCount(1);
  await capture(page, "today");
  await link(page, "Compare choices").first().click();
  await expect(page.locator("main")).toContainText("80% interval", { timeout: 180000 });
  // Issue 257: with "Score my own guesses too" off, the default, Compare asks nothing first.
  await expect(page.getByRole("group", { name: /how likely do you think/i })).toHaveCount(0);
  const gap = page.locator(".comparison-gap").first();
  await expect(gap.locator(".tag")).toHaveText("Untested", { timeout: 180000 });
  // Before a click scrolls the page: the action is on the first screen.
  await expect(button(page, "I’m taking this").last()).toBeInViewport({ ratio: 1 });
  await unfold(page, "compare.trust");
  await gap.locator("summary").click();
  await expect(gap).toContainText("no settled record yet for choices of type");
  await expect(
    page
      .locator(".cmp tr")
      .filter({ hasText: replyTiming })
      .locator("small")
      .filter({ hasText: "80% interval ·" })
      .first(),
  ).toHaveCSS("display", "block");
  await expect(page.locator(".cmp")).toContainText(/reply within two days/i);
  const guide = page.getByText("How to read these numbers", { exact: true });
  await guide.click({ timeout: 5000 });
  await expect(page.getByText(/The dot shows how often/)).toBeVisible();
  await capture(page, "compare");
  await guide.click();
  // Issue 254: each choice that missed says how often, beside its squares. The reply
  // model has no input that tells a silent run from one with a reply.
  await unfold(page, "compare.split");
  const split = page.locator('[data-panel="compare.split"] .learn > li');
  await expect(split.first()).toBeVisible();
  await expect(split).toHaveCount(3);
  for (const row of await split.all()) {
    const n = await row.locator(".run-matrix [data-result]").count();
    const hits = await row.locator('.run-matrix [data-result="hit"]').count();
    const missed = row.locator(".missed");
    if (hits === n) {
      await expect(missed).toHaveCount(0);
      continue;
    }
    await expect(missed).toContainText("When it missed · in the simulation");
    await expect(missed).toContainText(
      hits === 0
        ? `No reply in time in all ${n} runs. No run met the goal, so the runs cannot say why.`
        : `No reply in time in ${n - hits} of ${n} runs. This model has no input that says why.`,
    );
  }
  // Add a cached line to the pack's timing run. Both are replayed. Neither
  // opening Runs nor forking it is allowed to draw another sample.
  expect(await change("line")).toBe(0);
  await link(page, "Open the runs").first().click();
  await expect(page.locator("main")).toContainText("Where the runs went");
  expect(new URL(page.url()).searchParams.get("job")).toBeTruthy();
  const run = new URL(page.url());
  await expect(page.locator("[data-grounded]")).toContainText("Ann · mail");
  await expect(page.locator("[data-grounded]")).not.toContainText("ann-1");
  await expect(page.locator("main")).toContainText("The later date works.");
  await expect(page.locator("main")).toContainText("Ann · simulated");
  const scene = page.locator('[data-panel="runs.run"] .story-scene');
  await page.getByLabel("Through step").selectOption("2");
  await button(page, "Replay run").click({ timeout: 4000 });
  await expect(scene).toHaveAttribute("data-phase", "outbound");
  await expect(scene.locator("[data-acting=true]")).toHaveAttribute("data-actor", "you", {timeout: 1500});
  expect(await page.getByLabel("Through step").inputValue()).toBe("2");
  await button(page, "Skip to result").click({ timeout: 2500 });
  await expect(scene).toHaveAttribute("data-phase", "reply");
  await expect(scene.locator("[data-acting=true]")).toHaveAttribute("data-actor", "model");
  await button(page, "Previous step").click();
  await expect(scene).toHaveAttribute("data-phase", "outbound");
  await button(page, "Next step").click();
  await expect(scene).toHaveAttribute("data-phase", "reply");
  await expect(page.locator("main")).toContainText("The later date works.");
  expect(await change("count")).toBe(0);
  await page.getByLabel("Through step").selectOption("1");
  await expect(page.locator("[data-grounded]")).toHaveCount(0);
  await expect(page.locator("[data-state-line]")).toHaveCount(1);
  await expect(page.locator('[data-panel="runs.run"] .story-scene')).toHaveAttribute("data-phase", "outbound");
  await page.getByLabel("Through step").selectOption("2");
  await expect(page.locator("[data-grounded]")).toContainText("Ann · mail");
  await expect(page.locator('[data-panel="runs.run"] .story-scene')).toHaveAttribute("data-phase", "reply");
  await expect(page.locator('[data-panel="runs.tree"]')).toContainText(/send them the message now/i);
  await capture(page, "runs");
  await button(page, "Fork from a step").click();
  await expect(page).toHaveURL(/chat\/ann/);
  const fork = page.url();
  await expect(page.locator("[data-state-line]")).toHaveCount(1);
  await expect(page.locator("[data-grounded]")).toContainText("Ann · mail");
  await expect(page.locator("main")).toContainText("The later date works.");
  await page.goBack();
  await page.goBack();
  // #268: the same screen confirms the choice, and offers Undo for ten minutes.
  const take = page.locator('[data-panel="compare.take"]');
  await change("a minute");
  await button(page, "I’m taking this").first().click();
  const taken = take.getByRole("status");
  await expect(taken).toContainText(/Recorded · Send them the message now\. \d+ forecasts? in the Ledger\./);
  await expect(taken).toContainText("Nothing was sent. Rehearsal checks back on ");
  await expect(taken).toBeFocused();
  await expect(page).not.toHaveURL(/\/ledger$/);
  await capture(page, "taken");
  await button(page, "Undo").click();
  await expect(take.getByRole("status")).toHaveText(/^Undone\. The choice and its forecasts are removed/);
  await expect(take.getByRole("status")).toBeFocused();
  await expect(button(page, "Undo")).toHaveCount(0);
  await button(page, "I’m taking this").first().click();
  await expect(taken).toContainText("Recorded · Send them the message now.");
  await take.getByRole("link", { name: "Open Ledger" }).click();
  await expect(page).toHaveURL(/\/ledger$/);
  const forecasts = page.locator('[data-panel="ledger.forecasts"]');
  await expect(forecasts.getByRole("region", { name: "Forecasts", exact: true }).locator("tbody")).toContainText(/ann/i);
  // #272: whether you will act is listed apart, about you, and closed once you take the choice.
  const yours = forecasts.getByRole("region", { name: "Forecasts about you" });
  await expect(yours.getByRole("row", { name: /Will you act on this suggestion/ }).filter({ hasText: "Yes" }).first()).toBeVisible();
  await expect(page.locator('[data-panel="ledger.detection"]')).toContainText("in the app");
  await expect(page.locator('[data-panel="ledger.detection"]')).toContainText(/send them the message now/i);
  const judge = page.locator('[data-panel="ledger.judge"]');
  await expect(judge).toContainText("Yes, I will take it this week.");
  await capture(page, "ledger");
  await expect(judge.getByRole("button", { name: /^5.*agrees/ })).toBeVisible();
  await judge.getByRole("button", { name: /^5/ }).click();
  await expect(judge).toContainText("No replies need a review");
  await expect(judge).toContainText("Review a reply");
  // Issue 329: a simulated line, and why a run is held back, use the name on the card.
  expect(await change("names")).toBe(0);
  for (const url of [run.href, fork]) {
    await page.goto(url);
    await expect(page.locator("main")).toContainText("Ann Okafor · simulated");
  }
  // Ann still passes, but a second speaker in the job does not.
  expect(await change("second speaker")).toBe(0);
  for (const url of [run.href, fork]) {
    await page.goto(url);
    await expect(page.locator("main")).toContainText("Dee Marsh · ");
    await expect(page.locator("main")).not.toContainText("The later date works.");
  }
  const [, , situation, , seed] = run.pathname.split("/");
  const raw = await page.request.get(new URL("/view/runs/" + situation + "/" + seed + run.search, run).href);
  expect(raw.ok()).toBeTruthy();
  expect(await raw.text()).not.toMatch(/The later date works|"(steps|paths)"/);
  const denied = await page.request.post(new URL("/runs/" + situation + "/" + seed + "/fork", run).href, {
    data: { step: 2, job: run.searchParams.get("job") },
  });
  expect(denied.status()).toBe(400);
});
test("with the Ledger's switch on, Compare asks your guess before it shows any share", async ({ page, change }) => {
  void change;
  await page.goto(new URL("/ledger", page.url()).href);
  // It opens by itself when a reply waits for a check, so a click could close it.
  await page.locator("#ledger-more").evaluate((el) => { (el as HTMLDetailsElement).open = true; });
  const on = page.getByRole("switch", { name: "Score my own guesses too" });
  await expect(on).not.toBeChecked();
  await on.check();
  await expect(on).toBeChecked();
  await capture(page, "guesses");
  await link(page, "Today").first().click();
  await button(page, "Describe what happened").click();
  await page.getByLabel(/in your words/).fill("Ann needs a new launch date");
  await button(page, "Find people and decisions").click();
  await button(page, "Confirm and save").click();
  await link(page, "Compare choices").first().click();
  const outcomes = page.locator('[data-panel="compare.outcomes"]');
  const asked = page.getByRole("group", { name: /how likely do you think/i });
  await expect(asked).toContainText(/reply within two days/i, { timeout: 180000 });
  await expect(page.locator('[data-job="done"]')).toBeVisible({ timeout: 180000 });
  // Nothing that carries a share is on the page until you answer.
  await expect(page.locator("main")).not.toContainText(/80% interval|\d+%|starting reply chance/);
  await expect(button(page, "Skip")).toBeVisible();
  await capture(page, "guess");
  await button(page, "Likely").click();
  await expect(outcomes).toContainText("80% interval");
  await expect(asked).toHaveCount(0);
  await expect(outcomes).toContainText("Your guess before the runs");
  await expect(outcomes).toContainText("Likely · 70%");
  // Saved before the shares appeared, and it cannot be changed.
  const [, , situation] = new URL(page.url()).pathname.split("/");
  const again = await page.request.post(new URL("/situations/" + situation + "/guess", page.url()).href, {
    data: { answer: "very_likely" },
  });
  expect(again.status()).toBe(409);
  await page.reload();
  await expect(outcomes).toContainText("Likely · 70%");
});

// Issue 258: a future you name in Compare is played only when you ask, gets one row
// that says whether the lead holds, and its early sign shows on Today.
test("a future named in Compare is played when asked and its early sign shows on Today", async ({ page, change }) => {
  await button(page, "Describe what happened").click();
  await page.getByLabel(/in your words/).fill("Ann needs a new launch date");
  await button(page, "Find people and decisions").click();
  await button(page, "Confirm and save").click();
  await link(page, "Compare choices").first().click();
  await expect(page.locator('[data-job="done"]')).toBeVisible({ timeout: 180000 });
  const futures = page.locator('[data-panel="compare.futures"]');
  await unfold(page, "compare.futures");
  await expect(futures).toContainText("No future is named for this kind yet.");
  await expect(futures).toContainText("Played only when you ask");
  await futures.getByText("Name a future", { exact: true }).click();
  const form = page.getByRole("form", { name: "Name a future" });
  await form.getByLabel("What is different?").fill("Ann is away all week");
  const pick = form.getByLabel("Change 1");
  const chance = await pick.locator("option", { hasText: "answered with the chance you state" }).getAttribute("value");
  await pick.selectOption(chance!);
  await expect(form.getByLabel("To", { exact: true })).toHaveAttribute("placeholder", "Now 0.5");
  await form.getByLabel("To", { exact: true }).fill("0");
  await form.getByLabel(/Early sign/).selectOption({ label: "A request is waiting for your reply." });
  await capture(page, "future-named");
  await button(page, "Save future").click();
  const line = futures.locator(".future-line");
  await expect(line).toHaveCount(1);
  await expect(line).toContainText("Ann is away all week");
  await expect(line).toContainText("Yours");
  await expect(line).toContainText("Sets chance to 0");
  await expect(line).toContainText("Early sign · A request is waiting for your reply.");
  // Saved, not played: nothing runs until you ask.
  await expect(line.getByRole("status")).toHaveText("Not played yet");
  await button(page, "Play under this future").click();
  await expect(line.getByRole("status")).toHaveText(/^(The lead holds|The lead changes to|No single choice leads)/, {
    timeout: 180000,
  });
  await expect(line).toContainText("each a share of 40 runs");
  await expect(button(page, "Play under this future")).toHaveCount(0);
  await capture(page, "future-played");
  // Ann's ask by mail fires the unanswered-ask trigger, which this future names.
  await change("ask");
  await link(page, "Today").first().click();
  const raised = page.getByRole("article").filter({ hasText: "An early sign of" });
  await expect(raised).toHaveCount(1, { timeout: 30000 });
  await expect(raised).toContainText("An early sign of “Ann is away all week”");
  await capture(page, "future-sign");
});
// A few rounds: who did what in the runs, what came back after each move by the next
// round, and each next move played from there on the same runs. Information only.
test("a person who holds a comparison back is named by their card, and the rounds are held back too", async ({ page, change }) => {
  await button(page, "Describe what happened").click();
  await page.getByLabel(/in your words/).fill("Ann needs a new launch date");
  await button(page, "Find people and decisions").click();
  await button(page, "Confirm and save").click();
  const today = page.url();
  await link(page, "Compare choices").first().click();
  await expect(page.locator('[data-job="done"]')).toBeVisible({ timeout: 180000 });
  const compare = page.url();
  // Issue 329: Dee, one of the people asked, has not passed. The identifier is "dee".
  await change("names");
  await change("candidate");
  for (const url of [today, compare]) {
    await page.goto(url);
    await expect(page.locator("main")).toContainText("Dee Marsh · not tested yet");
    await expect(page.locator("main")).not.toContainText("dee: ");
  }
  // What the runs found is held back everywhere on Compare, so the rounds do not show it.
  const rounds = page.locator('[data-panel="compare.rounds"]');
  await unfold(page, "compare.rounds");
  await expect(rounds).toContainText("Dee Marsh · not tested yet");
  await expect(rounds).not.toContainText("Who is involved");
});
test("Compare plays a few rounds: who is involved, what came back and each next move", async ({ page, change: _ }) => {
  await button(page, "Describe what happened").click();
  await page.getByLabel(/in your words/).fill("Ann needs a new launch date");
  await button(page, "Find people and decisions").click();
  await button(page, "Confirm and save").click();
  await link(page, "Compare choices").first().click();
  await expect(page.locator('[data-job="done"]')).toBeVisible({ timeout: 180000 });
  const rounds = page.locator('[data-panel="compare.rounds"]');
  await unfold(page, "compare.rounds");
  await expect(rounds).toContainText("Who is involved");
  // Ann is named as Compare names her elsewhere: this world gives her no display name.
  await expect(rounds).toContainText(/ann · replied in \d+ of \d+ runs/i);
  await expect(rounds).toContainText("changes no share above and no recommendation");
  const moves = rounds.locator("[data-move]");
  await expect(moves).toHaveCount(3);
  // Each move's responses count every one of its runs.
  for (const move of await moves.all()) {
    const counts = await move.locator(":scope > ul > li[data-response]").allTextContents();
    const pairs = counts.map((t) => t.match(/(\d+) of (\d+) runs/)!.slice(1).map(Number));
    expect(pairs.length).toBeGreaterThan(0);
    expect(pairs.reduce((n, [k]) => n + k, 0)).toBe(pairs[0][1]);
  }
  // A reply in time is the goal: nothing follows it.
  const replied = rounds.locator('[data-response="ann people/replied"]').first();
  await expect(replied).toContainText(/ann replied/i);
  await expect(replied).toContainText("100% reach the goal");
  await expect(replied.locator("[data-next]")).toHaveCount(0);
  // Silence: waiting, and each choice that sends something, played from the next round.
  const silent = rounds.locator('[data-response="nothing"]').first();
  await expect(silent).toContainText("Nothing back yet");
  await expect(silent.locator('[data-next="wait"]')).toContainText(/^Wait · [\d.]+% reach the goal/);
  await expect(silent.locator("[data-next]")).toHaveCount(3);
  await capture(page, "rounds");
});

test("World reviews recalled statements as drafts before use", async ({ page, change }) => {
  void change;
  await link(page, "World").click();
  await page.getByRole("button", { name: /Model settings/ }).click();
  await button(page, "Add a method").click();
  await page.getByLabel("Method name").fill("An invented guide");
  await page.getByLabel("Source of guidance").selectOption("named");
  await page.getByLabel("Text or recalled guidance").fill("Claim: Date ranges help.\nMove: Offer two dates.");
  await button(page, "Draft statements").click();
  const methods = page.locator('[data-panel="world.methods"]');
  await expect(methods).toContainText(/recalled/);
  await methods.getByRole("button", { name: "Accept", exact: true }).first().click();
  await expect(methods).toContainText("Assumed belief");
  await page.reload();
  await link(page, "Methods").click();
  await expect(methods).toBeVisible();
  await expect(methods).toContainText("Assumed belief");
  await expect(methods).toContainText("Methods only");
  await expect(methods).toContainText("Helped 0");
  await expect(button(page, "Draft pack")).toHaveCount(0);
  await capture(page, "claim-note");
  await methods.locator(".point-list").getByText("Offer two dates.").click();
  await methods.getByText("Edit mapping").click();
  await methods.getByLabel("Pack template").selectOption("people/person_send_now");
  await methods.getByRole("button", { name: "Accept", exact: true }).click();
  await expect(methods).toContainText("Choice · Send now · People");
  await page.goto(new URL("/world/person/ann", page.url()).href);
  // No forecast about Ann went untested, so her beliefs say nothing about it.
  await expect(page.locator('[data-panel="entity.beliefs"]')).toHaveAttribute("data-state", /filled|empty/);
  await expect(page.locator("main")).not.toContainText("untested.");
  await expect(page.locator("main")).not.toContainText("A choice you passed over cited these rows");
  await page.getByText("How this is modeled", { exact: true }).click();
  await expect(page.getByLabel("Review with")).toContainText("Offer two dates.");
  await expect(page.getByLabel("Review with")).not.toContainText("Date ranges help.");
  await capture(page, "entity");
});

test("older claims stay visible until reviewed and each choice starts with three matches", async ({ page, change }) => {
  await change("legacy claim");
  await button(page, "Describe what happened").click();
  await page.getByLabel(/in your words/).fill("Ann needs a new launch date");
  await button(page, "Find people and decisions").click();
  await button(page, "Confirm and save").click();
  await link(page, "Compare choices").first().click();
  const take = page.locator('[data-panel="compare.take"]');
  const compare = page.url();
  await expect(take.getByRole("checkbox", { name: /Brief reminders/ })).toBeVisible();
  const choose = take.getByRole("link", { name: "Choose where this claim applies" });
  await expect(choose).toBeVisible();
  await choose.click();
  const methods = page.locator('[data-panel="world.methods"]');
  await expect(methods).toContainText("all decisions");
  await capture(page, "claim-tie");
  await methods.getByLabel("Applies to").selectOption("person:cal");
  await button(page, "Save tie").click();
  await expect(methods).not.toContainText("all decisions");
  await page.reload();
  await expect(methods.getByLabel("Applies to")).toHaveValue("person:cal");
  await button(page, "Add a method").click();
  await page.getByLabel("Method name").fill("Review guide");
  const claims = ["Dates help.", "A short ask helps.", "Examples help.", "Context helps.", "A spare day helps."];
  await page.getByLabel("Text or recalled guidance").fill(claims.map((s) => "Claim: " + s).join("\n"));
  await button(page, "Draft statements").click();
  for (const [i, text] of claims.entries()) {
    await methods.locator(".point-list").getByText(text, { exact: true }).click();
    if (i < 3) await methods.getByLabel("Applies to").selectOption(
      ["person:ann", "kind:people/person", "question:people/reply_after-v1"][i],
    );
    await button(page, "Accept").click();
    await expect(methods.locator(".method")).toContainText("Helped 0");
    if (i === 3) {
      await methods.getByLabel("Applies to").selectOption("person:ann");
      await button(page, "Save tie").click();
      await expect(methods.locator(".method-head")).not.toContainText("Methods only");
    }
  }
  await page.goto(compare);
  await take.getByRole("radio", { name: /send them the message now/i }).check();
  await expect(take.getByRole("checkbox")).toHaveCount(3);
  await expect(page.locator(".cmp")).toContainText(replyTiming, { timeout: 180000 });
  await capture(page, "claim-limit");
  await take.getByRole("button", { name: "Show all" }).click();
  await expect(take.getByRole("checkbox")).toHaveCount(4);
  await expect(take).not.toContainText(/Brief reminders|spare day/);
  await take.getByRole("checkbox", { name: /Context helps/ }).check();
  await expect(take.getByRole("checkbox", { name: /Context helps/ })).toBeChecked();
  await take.getByRole("radio", { name: /do nothing/i }).check();
  await expect(take.getByRole("checkbox")).toHaveCount(3);
  await expect(take.getByRole("button", { name: "Show all" })).toHaveCount(0);
  await expect(take).not.toContainText("Examples help.");
  await expect(take.locator('input[name="method"]:checked')).toHaveCount(0);
});

test("past evidence stays separate from a rehearsal and available while drafting", async ({ page, change }) => {
  void change;
  await page.goto(new URL("/chat/ann", page.url()).href);
  const editor = page.getByLabel("Your draft");
  const question = page.getByLabel("Question about past records");
  await editor.fill(draft);
  await page.getByLabel("Channel").selectOption("email");
  await button(page, "Ask about Ann").click();
  const query = "What did Ann say about dates and review times?";
  await question.fill(query);
  await question.press("Enter");
  const history = page.getByRole("region", { name: "Past evidence" });
  await expect(history).toContainText("Inferred from records");
  await expect(history).toContainText("asks for a range of dates");
  await expect(history).toContainText("Stated by you");
  await expect(history).toContainText("wants the new time in writing");
  await expect(history).toContainText("Other messages");
  await expect(history).toContainText("Put the review time in writing, please.");
  await expect(history).not.toContainText(/ann-\d/);
  // One day in the reader's zone, in the row and on the quote behind it.
  const quoted = history.locator("li").filter({ hasText: "Which week, at the latest?" });
  const on = (await quoted.locator(".src").innerText()).match(/Ann · mail · (\d+ Nov(?: 2026)?)/)![1];
  await expect(history).toContainText("from " + on + " to ");
  await expect(history).not.toContainText("escalates to her manager");
  await capture(page, "evidence");

  await button(page, "Back to draft").click();
  await expect(editor).toBeFocused();
  await expect(editor).toHaveValue(draft);
  await expect(page.getByLabel("Channel")).toHaveValue("email");
  await expect(history).toBeHidden();
  const reference = page.locator("summary").filter({ hasText: query });
  await reference.press("Enter");
  await expect(history).toContainText("Send me the range of dates before we talk.");
  await expect(history).not.toContainText(/ann-\d/);
  await expect(page.locator(".conversation-turn")).toHaveCount(0);
  await expect(editor).toHaveValue(draft);
  await capture(page, "draft-reference");

  await button(page, "Ask about Ann").click();
  await expect(question).toHaveValue(query);
  await question.fill("What about the budget?");
  await button(page, "Ask").click();
  await expect(page.locator("main")).toContainText(/nothing on ann.s card/i);
  await expect(page.locator("main")).not.toContainText("Which week, at the latest?");
  await button(page, "Talk to Ann").click();
  await expect(reference).toHaveCount(0);
  await expect(editor).toHaveValue(draft);
});

// #132: opened from a situation's send-now choice, Rehearse puts a first draft in the
// draft box that exists, lists what it assumed, and lets you copy it. The drafts are the
// stored ones of crates/advisor/tests/rehearse_support.
test("a send-now choice fills the draft box with a first draft to copy", async ({ page, change, context }) => {
  void change;
  const sendDraft = "Here are the launch dates you asked for: [dates]. I will confirm them in writing by [day].";
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await button(page, "Describe what happened").click();
  await page.getByLabel(/in your words/).fill("Ann asked for the launch dates in writing");
  await button(page, "Find people and decisions").click();
  // What Ann did is something for her card. Here it is only the thing to decide about.
  await page.getByRole("dialog").getByRole("button", { name: "Leave out Ann" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Continue" }).click();
  await button(page, "Add a decision").click();
  await button(page, "Confirm and save").click();
  await link(page, "Compare choices").first().click();
  await page.getByRole("form", { name: /send them the message now/i }).getByRole("link", { name: "Rehearse" }).click();
  const editor = page.getByLabel("Your draft");
  await expect(editor).toHaveValue(sendDraft);
  const notes = page.locator('[data-panel="rehearse.notes"]');
  await expect(notes).toContainText("The suggested draft assumes:");
  await expect(notes).toContainText("The launch dates are settled on your side.");
  // #133: the folder holds one message you sent, too few for your voice, and the draft says so.
  await expect(notes).toContainText("Not written in your voice: only 1 of your sent messages is stored, and 5 are needed.");
  await expect(page.locator("main")).not.toContainText(forbidden);
  await capture(page, "first-draft");
  await button(page, "Copy my draft").click();
  await expect(page.getByRole("status").filter({ hasText: "Copied" })).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(sendDraft);
  // Still no rehearsal: a draft is only a suggestion until you practise or copy it.
  expect(new URL(page.url()).searchParams.get("id")).toBeNull();
});

// #232: on a decision raised by a message, you confirm the exact words in the draft box
// for your own agent to send. Editing them withdraws them, and they are still in the box
// when you come back.
test("a draft is confirmed for your agent to send, and editing it withdraws it", async ({ page, change }) => {
  await change("ask");
  await page.goto(new URL("/", page.url()).href);
  await link(page, "Compare choices").first().click();
  await page.getByRole("form", { name: /send them the message now/i }).getByRole("link", { name: "Rehearse" }).click();
  const here = page.url();
  const editor = page.getByLabel("Your draft");
  const block = page.getByRole("region", { name: "Send with your agent" });
  await expect(block).toContainText("for ann, as a reply in “Launch dates”");
  await expect(block).toContainText("Rehearsal sends nothing.");

  // A draft that still holds a placeholder.
  await editor.fill("The launch dates are [dates].");
  await button(page, "Confirm draft").click();
  await expect(block.getByRole("alert")).toContainText("Fill in or remove [dates] first.");
  await expect(block).not.toContainText("Confirmed for");

  const words = "The launch dates are 4 and 11 May.";
  await editor.fill(words);
  await expect(block.getByRole("alert")).toHaveCount(0);
  await button(page, "Confirm draft").click();
  await expect(block.getByRole("status")).toContainText("Confirmed for ann");
  await expect(button(page, "Confirm draft")).toHaveCount(0);
  await capture(page, "confirmed-draft");
  await page.goto(here);
  await expect(editor).toHaveValue(words);
  await expect(block.getByRole("status")).toContainText("Confirmed for ann");

  // Practising empties the box and keeps what you confirmed, in full.
  await button(page, "Practise draft").click();
  await expect(page.locator(".msg.me").getByText(words, { exact: true })).toBeVisible();
  await expect(block).toContainText(words);

  await page.goto(here);
  await expect(editor).toHaveValue(words);
  await editor.press("End");
  await editor.pressSequentially(" Sam");
  await expect(block.getByRole("status")).toHaveCount(0);
  await expect(button(page, "Confirm draft")).toBeEnabled();
  await expect(editor).toHaveValue(words + " Sam");
  await page.goto(here);
  await expect(editor).not.toHaveValue(words);
  await expect(block.getByRole("status")).toHaveCount(0);
});

test("Today offers editable examples for the selected subject without replacing my words", async ({ page, change }) => {
  void change;
  await button(page, "Describe what happened").click();
  const subject = page.getByLabel("About whom");
  const text = page.getByLabel(/in your words/);
  await subject.selectOption("ann");
  const example = button(page, "Should I send them the message now?");
  await expect(example).toBeVisible();
  await capture(page, "describe");
  await subject.selectOption("storage");
  await expect(example).toHaveCount(0);
  await button(page, "Should I put the proposal to the team now?").click();
  await expect(text).toBeFocused();
  await expect(text).toHaveValue("Should I put the proposal to the team now?");
  await text.fill("Can we change the launch date?");
  await expect(subject).toHaveCount(0);
  await expect(example).toHaveCount(0);
  await expect(text).toHaveValue("Can we change the launch date?");
  await text.clear();
  await subject.selectOption("ann");
  await example.click();
  await button(page, "Find people and decisions").click();
  // By identifier: these people have no name, and a pass that saves their cards writes "ann".
  await expect(page.getByLabel("Who or what is it about?")).toHaveValue("ann");
  await button(page, "Confirm and save").click();
  await expect(page.getByRole("heading", { name: /Should I send them the message now/ })).toBeVisible();
});

test("live chat shows one checked response before all samples finish and carries it into the next turn", async ({ page, change }) => {
  await page.goto(new URL("/chat/ann", page.url()).href);
  const editor = page.getByLabel("Your draft");
  const pause = async () => {
    if (process.env.REHEARSAL_RECORD_DEMOS === "1") await page.waitForTimeout(2600);
  };
  await editor.fill("Could we move the review? I’d like two more weeks.");
  await pause();
  await change("pause");
  let first = "";
  try {
    await button(page, "Practise draft").click();
    await expect(page.locator(".msg.me")).toContainText("Could we move the review?");
    await expect(page.locator(".msg:not(.me)")).toContainText("Friday");
    first = await page.locator(".msg:not(.me) p").innerText();
    await expect(page.locator(".story-scene")).toHaveAttribute("data-phase", "reply");
    await expect(page.locator(".story-scene [data-acting=true]")).toHaveAttribute("data-actor", "model", {timeout: 3000});
    const actors = page.locator(".story-scene [data-actor] img");
    await expect(actors).toHaveCount(2);
    for (const sheet of await actors.all()) {
      await expect(sheet).toHaveJSProperty("naturalWidth", 256);
      await expect(sheet).toHaveJSProperty("naturalHeight", 128);
      await expect(sheet).toHaveCSS("image-rendering", "pixelated");
    }
    await expect(page.locator(".story-scene [data-sample]")).toHaveCount(0);
    await expect(page.getByRole("status").filter({ hasText: /checking.*samples/i })).toBeVisible();
    await expect(page.locator(".dist")).toHaveCount(0);
    expect(await change("count")).toBe(1);
    await expect(page.getByRole("button", { name: "Practise draft" })).toBeDisabled();
    await expect(editor).toBeEditable();
    if (process.env.CHAT_SHOT) await page.screenshot({ path: process.env.CHAT_SHOT });
    await pause();
    await editor.fill("I can do Monday.");
    await pause();
  } finally {
    await change("resume");
  }
  await expect(page.locator(".dist > .src")).toContainText("20 samples");
  await expect(page.locator(".msg:not(.me)")).toHaveCount(1);
  await expect(page.locator(".msg:not(.me) p")).toHaveText(first);
  await expect(page.locator(".story-scene [data-sample]")).toHaveCount(20);
  await expect(page.locator(".story-scene [data-acting=true]")).toHaveCount(0);
  for (const [i, bar] of (await page.locator(".dist .share").all()).entries()) {
    const count = Number((await bar.getAttribute("aria-label"))!.match(/(\d+) of 20 samples/)![1]);
    await expect(page.locator(`.story-scene [data-sample="${i}"]`)).toHaveCount(count);
  }
  await expect(page.locator(".conversation-turn")).toContainText(/14 Dec|15 Dec/);
  await expect(page.locator(".conversation-turn")).not.toContainText(/2027|\d+\.\d+ hours/);
  const url = page.url();
  await expect(editor).toHaveValue("I can do Monday.");
  await expect(editor).toBeFocused();
  await pause();
  await editor.press("Shift+Enter");
  await expect(editor).toHaveValue("I can do Monday.\n");
  await editor.press("Enter");
  await expect(page.locator(".msg:not(.me)")).toHaveCount(2);
  await expect(page.locator(".dist > .src")).toContainText("20 samples");
  await expect(page.locator(".msg:not(.me)").last()).toContainText("Monday");
  await expect(editor).toBeEditable();
  expect(page.url()).toBe(url);
  expect(await change("check-history")).toBe(40);
  await pause();
  await page.reload();
  await expect(page.locator(".msg:not(.me)")).toHaveCount(2);
  await expect(page.locator("main")).toContainText("Nothing is sent");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(page.locator(".story-scene")).toBeVisible();
  expect(await page.locator(".story-scene").evaluate(el => el.getAnimations({ subtree: true }).length)).toBe(0);
  await page.setViewportSize({ width: 375, height: 812 });
  await expect(editor).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
});

test("a live preview disappears when the active model changes mid-turn", async ({ page, change }) => {
  await page.goto(new URL("/chat/ann", page.url()).href);
  await page.getByLabel("Your draft").fill(draft);
  await change("pause");
  try {
    await button(page, "Practise draft").click();
    await expect(page.locator(".msg:not(.me)")).toContainText("Friday");
    expect(await change("B")).toBe(1);
    await closed(page);
    await expect(page.locator(".story-scene")).toHaveAttribute("data-phase", "practice");
    await expect(page.locator(".story-scene [data-actor]")).toHaveCount(1);
    await expect(page.locator(".story-scene [data-actor]")).toHaveAttribute("data-actor", "you");
    await expect(page.locator(".story-scene [data-sample]")).toHaveCount(0);
  } finally {
    await change("resume");
  }
  await expect(page).toHaveURL(/\?id=reh-/);
  await closed(page);
});

test("chat shortcut opens private practice when the person has no pass", async ({ page, change }) => {
  const live: string[] = [];
  page.on("request", req => { if (req.url().endsWith("/live")) live.push(req.method()); });
  await page.getByRole("button", { name: "Commands", exact: true }).click();
  const input = page.getByRole("textbox", { name: "Command" });
  await input.fill("/chat dee");
  await input.press("Enter");
  await expect(page).toHaveURL(/\/chat\/dee$/);
  await expect(page.locator("main")).toContainText("299 of 300 replies");
  const editor = page.getByLabel("Your draft");
  await editor.fill("Could you check the survey soon?");
  await editor.press("Enter");
  await expect(page.locator(".msg.me")).toContainText("survey soon");
  await expect(page.locator(".msg:not(.me)")).toHaveCount(0);
  await expect(page.locator('[data-panel="rehearse.notes"]')).toContainText("soon");
  await page.getByLabel("Channel").selectOption("email");
  await editor.fill("Hello");
  await editor.press("Enter");
  await expect(editor).toHaveValue("Hello\n");
  expect(live).toEqual([]);
  const id = new URL(page.url()).searchParams.get("id");
  const url = new URL("/rehearse/" + id + "/live", page.url()).href;
  const response = await page.request.post(url, { data: { draft: "What about Monday?" } });
  expect(response.headers()["cache-control"]).toContain("no-store");
  expect(await response.json()).toEqual({ done: true });
  const terminal = await page.request.post(url, { data: { draft: "Try it", door: "terminal" } });
  expect(terminal.status()).toBe(400);
  expect(await change("count")).toBe(0);
});

test("an accepted move becomes a choice only after installing the Methods draft", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-method-pack-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const move = "Ask the reviewer what is still unclear before you escalate";
  try {
    cli(["intake"], "Maya reviews the draft.\nperson\nMaya\nI asked for a review.\nWhen it was ready\nAsked a question\nmaya@example.org\nMail\nyes\n");
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world?methods=1", page.url()).href);
    await button(page, "Add a method").click();
    await page.getByLabel("Method name").fill("Review guide");
    await page.getByLabel("Text or recalled guidance").fill(move);
    await button(page, "Draft statements").click();
    await expect(button(page, "Accept")).toBeVisible();
    await expect(button(page, "Draft pack")).toHaveCount(0);
    await button(page, "Accept").click();
    await expect(page.getByLabel("Kind for this pack")).toHaveValue("people/person");
    await button(page, "Draft pack").click();
    const methods = page.locator('[data-panel="world.methods"]');
    await expect(button(page, "Install or update the pack")).toBeVisible();
    await expect(methods).toContainText("Note only");
    await expect(methods).toContainText("Not forecast");
    await capture(page, "method-pack");
    await button(page, "Install or update the pack").click();
    await expect(methods).toContainText("Choice · ");
    // The note is a choice now, and the page still says which pack made it one.
    await expect(methods).toContainText(/The pack “.+” is in use\./);
    await expect(methods).toContainText("Helped 0 · harmed 0");
    cli(["recommend", "Should I check with Maya?", "--about", "maya", "--wait", "0"]);
    await page.goto(new URL("/today", page.url()).href);
    await page.getByRole("article").filter({ hasText: "Should I check with Maya?" }).getByRole("link", { name: "Compare choices" }).click();
    const option = page.getByRole("radio", { name: new RegExp(move) });
    await expect(option).toHaveAccessibleName(/Not forecast/);
    await expect(page.locator(".choice-picker .sw")).toHaveCount(3);
    await expect(button(page, "I’m taking this")).toBeEnabled({ timeout: 120_000 });
    await expect(page.locator(".comparison-summary")).toContainText(/Recommendation held back|No recommendation/);
    await option.check();
    await expect(page.getByRole("checkbox", { name: move, exact: true })).toBeVisible();
    await expect(page.locator(".guide-tick")).toContainText("Guide · Review guide");
    await expect(page.locator(".cmp .ivl")).toHaveCount(3);
    await capture(page, "method-choice");
  } finally {
    await page.close();
    cli(["down"]);
    removeFolder(data);
  }
});
