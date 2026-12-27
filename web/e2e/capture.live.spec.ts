// Issue 156 on the app's own server: "What happened today?" takes a day in your own
// words, sorts it, asks only for what is missing, and saves through the same routes World
// and Compare use. Nothing is written before you choose how to save. Names are invented,
// and no model is set up.
import { test as base, expect as check, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";

const expect = check.configure({ timeout: 15000 });
base.describe.configure({ timeout: 240_000 });

type App = {
  cli: (args: string[], input?: string) => string;
  open: () => Promise<void>;
  /** The paths and actions posted since the page opened. */
  writes: string[];
};
const test = base.extend<{ app: App }>({
  app: async ({ page }, use) => {
    const data = mkdtempSync(join(tmpdir(), "rehearsal-capture-"));
    const cli = (args: string[], input?: string) =>
      execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
    const errors: string[] = [];
    const writes: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    page.on("request", (r) => {
      if (r.method() === "POST") writes.push(new URL(r.url()).pathname + " " + (r.postDataJSON()?.action ?? ""));
    });
    try {
      await use({ cli, writes, open: async () => void (await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1])) });
      expect(errors).toEqual([]);
    } finally {
      await page.close();
      cli(["down"]);
      // The server can still be closing its database when down returns.
      removeFolder(data);
    }
  },
});

const box = (page: Page) => page.locator('[data-panel="today.capture"]');
const words = (page: Page) => page.getByLabel(/in your words/);
const column = (page: Page, name: string) => box(page).getByRole("region", { name });
const button = (page: Page, name: string) => box(page).getByRole("button", { name, exact: true });
const DAN = "Dan plans the survey.\nperson\nDan\nI asked for dates.\nWhen I asked for dates\nSent two options\ndan@example.org\nMail\nyes\n";
const MAYA = "Maya reviews the survey.\nperson\nMaya\nI asked for a review.\nWhen the draft was ready\nReplied that afternoon\nmaya@example.org\nMail\nyes\n";
const shot = async (page: Page, name: string) => {
  if (process.env.CAPTURE_SHOTS) await page.screenshot({ path: join(import.meta.dirname, "../shots/live/capture-" + name + ".png"), fullPage: true });
};

test("a first day in your own words becomes a person, a project, a link and a comparison", async ({ page, app }) => {
  await app.open();
  // Above the three steps, and the one primary action of the screen.
  await expect(box(page)).toBeVisible();
  await expect(page.locator('[data-panel="today.situations"]')).toContainText("Compare choices");
  await expect(page.locator("main .btn-p")).toHaveText(["Find people and decisions"]);
  await shot(page, "first-run");

  await words(page).fill(
    "I met Maya about the survey, she promised the notes by Friday. Maya leads the Orchid project. Should I ask Maya to look at section two today?",
  );
  await button(page, "Find people and decisions").click();
  const ask = page.getByRole("dialog", { name: "A few things it does not say" });
  await expect(ask).toBeVisible();
  await shot(page, "ask");
  // What she did and when is in the text, so it is not asked.
  await expect(ask.getByLabel("What did they do or say?")).toHaveCount(0);
  await expect(ask.getByLabel("What was going on when this happened?")).toHaveCount(0);
  await ask.getByLabel("Which email address or chat name do their messages come from?").fill("maya@example.org");
  await ask.getByLabel("What do you want to predict?").fill("Will it land in June?");
  await ask.getByLabel("Does Maya help or slow Orchid?").selectOption("up");
  await ask.getByLabel("How strongly?").selectOption("medium");
  await ask.getByRole("button", { name: "Continue" }).click();
  await expect(ask).toHaveCount(0);
  await expect(page.getByRole("form", { name: "Review before saving" })).toBeFocused();

  await expect(column(page, "People").getByLabel("What did they do or say?")).toHaveValue("promised the notes by Friday");
  await expect(column(page, "People").getByLabel("What was going on when this happened?")).toHaveValue("I met Maya about the survey");
  await expect(column(page, "Projects and organizations").getByRole("group", { name: "Orchid" })).toBeVisible();
  await expect(column(page, "Links").getByRole("group", { name: "Maya → Orchid" })).toBeVisible();
  await expect(column(page, "Decisions").getByLabel("What are you deciding?")).toHaveValue("Should I ask Maya to look at section two today?");
  await shot(page, "review");
  // Enter in a field is not a yes.
  await column(page, "People").getByLabel("What was going on when this happened?").press("Enter");
  expect(app.writes, "nothing is written before you choose").toEqual([]);

  await button(page, "Confirm and save").click();
  const saved = box(page).getByRole("status");
  await expect(saved.getByRole("link")).toHaveText(["Maya", "Orchid", "Maya → Orchid", "Compare choices about Maya"]);
  await expect(saved).toBeFocused();
  await expect(button(page, "Confirm and save")).toHaveCount(0);
  expect(app.writes).toEqual([
    "/intake draft", "/intake confirm", "/intake draft", "/intake confirm", "/intake draft", "/intake confirm", "/recommend ",
  ]);
  // The first run is over, and the result stayed in view.
  await expect(page.getByRole("link", { name: "Add a person" })).toHaveCount(0);
  await expect(page.getByRole("article").filter({ hasText: "section two" })).toBeVisible();
  await shot(page, "saved");

  await saved.getByRole("link", { name: "Compare choices about Maya" }).click();
  await expect(page.locator("main")).toContainText("Should I ask Maya to look at section two today?");
  await page.goto(new URL("/world/person/maya", page.url()).href);
  await expect(page.locator("main")).toContainText("promised the notes by Friday");
  await page.getByRole("link", { name: "World", exact: true }).click();
  await expect(page.locator('[data-panel="world.graph"]')).toContainText("Orchid");

  // From now on the box waits behind the button.
  await page.getByRole("link", { name: "Today", exact: true }).first().click();
  await expect(page.getByRole("button", { name: "Describe what happened" })).toBeVisible();
  await expect(box(page)).toHaveCount(0);
  await page.getByRole("button", { name: "Describe what happened" }).click();
  await expect(words(page)).toBeFocused();
});

// Issue 266. Compare showed the pack's three choices and its own question, not the two
// options and the question written here.
test("Compare shows the options and the question you wrote, in your words", async ({ page, app }) => {
  await app.open();
  await words(page).fill("I met Dan about the Kestrel launch. He promised the test report by Friday. Should I ask him for it today or wait?");
  await button(page, "Find people and decisions").click();
  const ask = page.getByRole("dialog", { name: "A few things it does not say" });
  await ask.getByLabel("Which email address or chat name do their messages come from?").fill("dan@example.org");
  await ask.getByLabel("What do you want to predict?").fill("Will the test report arrive by Friday?");
  await ask.getByRole("button", { name: "Continue" }).click();
  await button(page, "Confirm and save").click();
  // Today lists the same two options. It listed the pack's.
  const card = page.getByRole("article").filter({ hasText: "Should I ask him for it today or wait?" });
  await expect(card.locator(".choice-h")).toHaveText(["Ask today", "Wait", "Ask them what they think before deciding"]);
  await box(page).getByRole("status").getByRole("link", { name: "Compare choices about Dan" }).click();

  // 3. The header is the decision as you wrote it.
  await expect(page.locator("main .head")).toContainText("Should I ask him for it today or wait?");
  // 1. Your two options, each beside the pack choice it is played as. Asking what they
  // think is always listed, in the pack's words.
  const picker = page.getByRole("radiogroup", { name: "Explore a choice" });
  await expect(picker.getByRole("radio")).toHaveCount(3);
  await expect(picker.getByRole("radio", { name: /^Ask today · Played as send them the message now/ })).toBeVisible();
  await expect(picker.getByRole("radio", { name: /^Wait · Played as do nothing/ })).toBeVisible();
  await expect(picker.getByRole("radio", { name: /^Ask them what they think before deciding/ })).toBeVisible();
  // 2. Your question first: no rule can answer it, and the nearest that one can.
  await expect(page.locator('[data-panel="compare.outcomes"] p').first()).toHaveText(
    "No rule can answer “Will the test report arrive by Friday?” The nearest question it can answer is “Do they reply within two days?”",
  );
  await shot(page, "compare-your-words");
  // Rehearse names the choice by the same words. It said "Send now".
  await picker.getByRole("radio", { name: /^Ask today/ }).check();
  await page.getByRole("link", { name: "Rehearse", exact: true }).click();
  await expect(page.locator('[data-panel="rehearse.chat"]')).toContainText("Ask today");
  await page.goBack();
  // So does a run. It said "Send them the message now".
  await picker.getByRole("radio", { name: /^Ask today/ }).check();
  await page.getByRole("link", { name: "Open the runs" }).click({ timeout: 120_000 });
  const tree = page.locator('[data-panel="runs.tree"]');
  await expect(tree).toContainText("Ask today");
  // A bar's tooltip goes when its screen does. It stayed over the next screen.
  await tree.locator(".share").first().hover();
  await expect(page.locator("#tip")).toContainText("reached the lead outcome");
  await page.goBack();
  await expect(page.getByRole("heading", { level: 1 })).toContainText("Should I ask him for it today or wait?");
  await expect(page.locator("#tip")).not.toContainText("reached the lead outcome");
  // Once taken, the Ledger, Today and Dan's map call it that too, not "send them the message now".
  const take = page.locator('[data-panel="compare.take"]');
  await take.getByRole("radio", { name: /^Ask today/ }).check();
  await take.getByText("What would make you stop or change course?").click();
  await take.getByLabel("The sign to watch for").fill("He is on leave.");
  await take.getByLabel("Ask me on").fill(new Date(Date.now() + 2 * 86_400_000).toLocaleDateString("en-CA"));
  await take.getByRole("button", { name: "I’m taking this" }).click();
  await expect(take.getByRole("status")).toContainText("Recorded · Ask today.");
  // A stop line that ends its own sentence gets no second full stop.
  await expect(take.getByRole("status")).toContainText(/: “He is on leave\.”(?!\.)/);
  await page.getByRole("link", { name: "Ledger", exact: true }).click();
  await expect(page.locator('[data-panel="ledger.detection"]')).toContainText("Ask today. You confirmed this choice in the app.");
  await page.getByRole("link", { name: /^Today/ }).first().click();
  const forYou = page.getByRole("region", { name: "For you" });
  await forYou.getByText("What shaped this suggestion?").click();
  await forYou.getByLabel("My priority").selectOption("review");
  await expect(forYou).toContainText("You chose “Ask today”");
  await page.goto(new URL("/world?focus=dan", page.url()).href);
  const graph = page.locator('[data-panel="world.graph"]');
  await graph.getByRole("button", { name: /Recorded choice/ }).click();
  await expect(graph.getByRole("region", { name: "Selected context" })).toContainText("Ask today");
});

test("drafts wait in World, and confirming them later adds the decision that needed them", async ({ page, app }) => {
  await app.open();
  await words(page).fill("I met Maya, she promised the notes by Friday. Should I ask her to look at section two?");
  await button(page, "Find people and decisions").click();
  await page.getByRole("dialog").getByLabel("Which email address or chat name do their messages come from?").fill("maya@example.org");
  await page.getByRole("dialog").getByRole("button", { name: "Continue" }).click();
  await button(page, "Save as drafts").click();
  await expect(box(page).getByRole("status")).toContainText("Maya, as a draft to review");
  await expect(column(page, "Decisions").getByRole("alert")).toHaveText("Waits until Maya is confirmed.");
  expect(app.writes).toEqual(["/intake draft"]);
  expect(JSON.parse(app.cli(["intake", "list", "--json"]))).toHaveLength(1);

  // Nothing about her is in use yet. The same draft is then confirmed, not a second one.
  await button(page, "Confirm and save").click();
  await expect(box(page).getByRole("status")).toContainText("Compare choices about Maya");
  expect(JSON.parse(app.cli(["intake", "list", "--json"]))).toHaveLength(0);
});

test("somebody already in World gets the new observation, and a refused one stays to correct", async ({ page, app }) => {
  app.cli(["intake"], DAN);
  await app.open();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "Describe what happened" }).click();
  await words(page).fill("When I asked for the plan, Dan sent it the same day. Later Dan said the survey might slip.");
  await button(page, "Find people and decisions").click();
  const ask = page.getByRole("dialog");
  // A card keeps only what a later record could contradict.
  await expect(ask).toContainText("A later record cannot check “might”");
  await ask.getByRole("button", { name: "Continue" }).click();
  await expect(ask, "a refused value does not pass").toBeVisible();
  await ask.getByRole("button", { name: /^Leave this out/ }).click();
  await ask.getByRole("button", { name: "Continue" }).click();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await button(page, "Confirm and save").click();
  await expect(box(page).getByRole("status")).toContainText("Dan: sent it the same day");
  expect(app.writes).toEqual(["/intake observe"]);

  // What the card says of it already is shown beside the item, and nothing is lost or saved.
  await words(page).fill("When I asked for the plan, Dan sent it a week late.");
  await button(page, "Find people and decisions").click();
  await button(page, "Confirm and save").click();
  await expect(column(page, "People").getByRole("alert")).toContainText("The card already says: When I asked for the plan → sent it the same day.");
  await expect(column(page, "People").getByLabel("What did they do or say?")).toHaveValue("sent it a week late");
  await expect(box(page).getByText("Saved", { exact: true })).toHaveCount(0);
  await button(page, "Confirm and save").click();
  await expect(box(page).getByRole("status")).toContainText("Dan: sent it a week late");
  await page.goto(new URL("/world/person/dan", page.url()).href);
  await expect(page.locator("main")).toContainText("sent it the same day");
  await expect(page.locator("main")).toContainText("sent it a week late");
});

// Issue 273, sentence 2. A link between two people is asked with their names, as help or
// slow, never as a push.
test("a link between two people asks whether one helps or slows the other's work", async ({ page, app }) => {
  app.cli(["intake"], DAN);
  app.cli(["intake"], MAYA);
  await app.open();
  await page.getByRole("button", { name: "Describe what happened" }).click();
  await words(page).fill("Dan manages Maya.");
  await button(page, "Find people and decisions").click();
  const ask = page.getByRole("dialog");
  const how = ask.getByLabel("Does Dan help or slow Maya’s work?");
  await expect(how.locator("option:not([disabled])")).toHaveText(["Helps", "Slows"]);
  await how.selectOption({ label: "Slows" });
  await ask.getByLabel("How strongly?").selectOption({ label: "Medium" });
  await ask.getByRole("button", { name: "Continue" }).click();
  const link = column(page, "Links").getByRole("group", { name: "Dan → Maya" });
  await expect(link.getByLabel("Does Dan help or slow Maya’s work?").locator("option:checked")).toHaveText("Slows");
  await button(page, "Confirm and save").click();
  await expect(box(page).getByRole("status")).toContainText("Dan → Maya");
  const world = await page.evaluate(() => fetch("/view/world").then((r) => r.json()));
  expect(world.panels.graph.data.links).toContainEqual(expect.objectContaining({ from: "dan", to: "maya", direction: "down" }));
});

test("a name that could be a person or a project is asked about, and can be left out", async ({ page, app }) => {
  await app.open();
  await words(page).fill("We talked about Juniper and the Orchid project.");
  await button(page, "Find people and decisions").click();
  const ask = page.getByRole("dialog");
  const juniper = ask.getByRole("group", { name: "Juniper" });
  await juniper.getByLabel("What is Juniper?").selectOption("people/person");
  await expect(juniper.getByLabel("Which email address or chat name do their messages come from?")).toBeVisible();
  await juniper.getByRole("button", { name: "Leave out Juniper" }).click();
  await expect(juniper).toHaveCount(0);
  await ask.getByRole("button", { name: "Back to my words" }).click();
  await expect(words(page)).toHaveValue("We talked about Juniper and the Orchid project.");
  await expect(words(page)).toBeFocused();
  await words(page).fill("a slow day, nothing new");
  await button(page, "Find people and decisions").click();
  await expect(box(page)).toContainText("No name found.");
  expect(app.writes).toEqual([]);
});
